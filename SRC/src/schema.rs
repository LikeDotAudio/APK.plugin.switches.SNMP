// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! [`UiSchema`] — the device-agnostic UI description a front-end renders.
//!
//! This is the whole point of the crate: a [`crate::Mib`] in, a [`UiSchema`]
//! out, and the front-end never sees SNMP or ASN.1 — only sections, fields and
//! grids with a `widget` each. The transform is pure and vendor-blind. It also
//! carries a tiny hand-rolled JSON writer ([`Json`]) so the crate stays
//! dependency-free (see the note in Cargo.toml).

use apkaudio_snmp::Oid;
use crate::{Access, Mib, Object, Syntax};

/// What a front-end draws for one object. The name is the contract between
/// this crate and any renderer; add a widget here and both sides learn it.
#[derive(Debug, Clone, PartialEq)]
pub enum Widget {
    /// Editable free text (`DisplayString`, read-write).
    Text,
    /// Read-only text.
    TextRo,
    /// Editable integer.
    Number,
    /// Read-only integer.
    NumberRo,
    /// A choice from an enum, editable (read-write INTEGER enum).
    Select,
    /// An enum shown read-only (its label).
    Badge,
    /// A two-value enum that reads as on/off, editable.
    Toggle,
    /// An IPv4 address field.
    Ip,
    /// A MAC / physical address (read-only by nature here).
    Mac,
    /// A monotonic counter / uptime — always read-only.
    Counter,
    /// The port bitmap — a port-picker.
    PortList,
    /// Anything not otherwise mapped; shown read-only as text.
    Raw,
}

impl Widget {
    pub fn as_str(&self) -> &'static str {
        match self {
            Widget::Text => "text",
            Widget::TextRo => "text-ro",
            Widget::Number => "number",
            Widget::NumberRo => "number-ro",
            Widget::Select => "select",
            Widget::Badge => "badge",
            Widget::Toggle => "toggle",
            Widget::Ip => "ip",
            Widget::Mac => "mac",
            Widget::Counter => "counter",
            Widget::PortList => "portlist",
            Widget::Raw => "raw",
        }
    }
}

/// The widget a `(syntax, access)` pair maps to — the one rule the whole UI
/// hangs on, kept in one place so every switch answers to the same table.
pub fn widget_for(syntax: &Syntax, access: Access) -> Widget {
    let rw = access.writable();
    match syntax {
        Syntax::Enum(opts) => {
            if !rw {
                Widget::Badge
            } else if opts.len() == 2 && looks_boolean(opts) {
                Widget::Toggle
            } else {
                Widget::Select
            }
        }
        Syntax::Integer | Syntax::Unsigned32 | Syntax::Gauge => {
            if rw {
                Widget::Number
            } else {
                Widget::NumberRo
            }
        }
        Syntax::Counter | Syntax::TimeTicks => Widget::Counter,
        Syntax::DisplayString | Syntax::OctetString => {
            if rw {
                Widget::Text
            } else {
                Widget::TextRo
            }
        }
        Syntax::IpAddress => Widget::Ip,
        Syntax::MacAddress => Widget::Mac,
        Syntax::PortList => Widget::PortList,
        _ => Widget::Raw,
    }
}

/// A two-option enum reads as a toggle when its labels are an on/off pair —
/// enabled/disabled, true/false, on/off, up/down — in either order.
fn looks_boolean(opts: &[(String, i64)]) -> bool {
    const PAIRS: [(&str, &str); 4] = [
        ("enabled", "disabled"),
        ("enable", "disable"),
        ("true", "false"),
        ("on", "off"),
    ];
    let a = opts[0].0.to_ascii_lowercase();
    let b = opts[1].0.to_ascii_lowercase();
    PAIRS
        .iter()
        .any(|(x, y)| (a == *x && b == *y) || (a == *y && b == *x))
}

/// One field or column in the schema.
#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub oid: String,
    pub label: String,
    pub widget: Widget,
    pub access: Access,
    /// Enum options as `(label, value)`, when the widget is a select/toggle/badge.
    pub options: Vec<(String, i64)>,
    pub description: String,
    pub defval: Option<String>,
    /// True for a table column that indexes the row (the row key).
    pub is_index: bool,
}

impl Field {
    fn from_object(o: &Object, is_index: bool) -> Field {
        let widget = if is_index {
            // an index column is the row's key — never editable
            match &o.syntax {
                Syntax::Enum(_) => Widget::Badge,
                Syntax::MacAddress => Widget::Mac,
                _ => Widget::NumberRo,
            }
        } else {
            widget_for(&o.syntax, o.access)
        };
        let options = match &o.syntax {
            Syntax::Enum(v) => v.clone(),
            _ => Vec::new(),
        };
        Field {
            name: o.name.clone(),
            oid: o.oid.clone(),
            label: humanize(&o.name),
            widget,
            access: o.access,
            options,
            description: o.description.clone(),
            defval: o.defval.clone(),
            is_index,
        }
    }
}

/// A table rendered as an editable grid.
#[derive(Debug, Clone)]
pub struct Grid {
    pub name: String,
    pub oid: String,
    pub title: String,
    pub description: String,
    pub columns: Vec<Field>,
}

/// One UI section (a tab), from an OID group under the device root.
#[derive(Debug, Clone)]
pub struct Section {
    pub id: String,
    pub title: String,
    pub oid: String,
    pub fields: Vec<Field>,
    pub grids: Vec<Grid>,
}

/// The whole generated UI.
#[derive(Debug, Clone)]
pub struct UiSchema {
    pub module: String,
    /// The device's product root OID (the deepest single node all groups hang
    /// off), e.g. `1.3.6.1.4.1.28866.2.11`.
    pub root_oid: String,
    pub root_name: String,
    pub sections: Vec<Section>,
}

/// Build a [`UiSchema`] from a parsed [`Mib`].
///
/// Sections are the OID nodes one level below the product root (`companyIgs
/// Group`, `companyConfigGroup`, …). Every scalar and every table is filed
/// under the section whose OID is a prefix of its own; anything that lands
/// under no group goes to a synthetic "General" section so nothing is lost.
pub fn build(mib: &Mib) -> UiSchema {
    let (root_name, root_oid) = product_root(mib);

    // candidate sections: named OID nodes strictly below the root by one level
    // that are not themselves objects (a group has no OBJECT-TYPE).
    let object_names: std::collections::BTreeSet<&str> =
        mib.all_objects.iter().map(|o| o.name.as_str()).collect();
    let mut groups: Vec<(String, String)> = mib
        .oids
        .iter()
        .filter(|(name, oid)| {
            !oid.is_empty()
                && !object_names.contains(name.as_str())
                && is_child_of(oid, &root_oid)
        })
        .map(|(n, o)| (n.clone(), o.clone()))
        .collect();
    groups.sort_by(|a, b| oid_key(&a.1).cmp(&oid_key(&b.1)));

    let mut sections: Vec<Section> = groups
        .iter()
        .map(|(name, oid)| Section {
            id: section_id(name),
            title: humanize_group(name),
            oid: oid.clone(),
            fields: Vec::new(),
            grids: Vec::new(),
        })
        .collect();
    let mut general = Section {
        id: "general".into(),
        title: "General".into(),
        oid: root_oid.clone(),
        fields: Vec::new(),
        grids: Vec::new(),
    };

    // file the tables first, and remember their OIDs so their columns are not
    // also filed as scalars.
    let table_oids: Vec<String> = mib.tables.iter().map(|t| t.oid.clone()).collect();
    for t in &mib.tables {
        let index: std::collections::BTreeSet<&str> =
            t.index.iter().map(|s| s.as_str()).collect();
        let grid = Grid {
            name: t.name.clone(),
            oid: t.oid.clone(),
            title: humanize(&t.name),
            description: t.description.clone(),
            columns: t
                .columns
                .iter()
                .map(|c| Field::from_object(c, index.contains(c.name.as_str())))
                .collect(),
        };
        file_grid(&mut sections, &mut general, grid, &t.oid);
    }

    for obj in mib.scalars() {
        // skip a table's own SEQUENCE-OF marker
        if table_oids.iter().any(|t| t == &obj.oid) {
            continue;
        }
        if matches!(obj.syntax, Syntax::SequenceOf(_) | Syntax::Row(_)) {
            continue;
        }
        let field = Field::from_object(obj, false);
        file_field(&mut sections, &mut general, field, &obj.oid);
    }

    if !general.fields.is_empty() || !general.grids.is_empty() {
        sections.push(general);
    }
    // drop empty sections — a group with no accessible objects is not a tab
    sections.retain(|s| !s.fields.is_empty() || !s.grids.is_empty());

    UiSchema {
        module: mib.module.clone(),
        root_oid,
        root_name,
        sections,
    }
}

/// The product node — the OID all the device's objects hang off.
///
/// Computed as the longest common OID prefix of the OBJECTS (not of every OID
/// node: the ancestor nodes `enterprises`, `products` … are themselves in the
/// tree and would drag the prefix up to `enterprises`). The named node sitting
/// at that prefix — or the deepest named node that is a prefix of it — is the
/// root; a switch MIB names it (`teg-240wsc1`).
fn product_root(mib: &Mib) -> (String, String) {
    let mut oids: Vec<&str> = mib
        .all_objects
        .iter()
        .filter(|o| !o.oid.is_empty())
        .map(|o| o.oid.as_str())
        .collect();
    oids.extend(mib.tables.iter().filter(|t| !t.oid.is_empty()).map(|t| t.oid.as_str()));
    if oids.is_empty() {
        return (String::new(), String::new());
    }
    let mut prefix: Vec<&str> = oids[0].split('.').collect();
    for o in &oids[1..] {
        let parts: Vec<&str> = o.split('.').collect();
        let mut k = 0;
        while k < prefix.len() && k < parts.len() && prefix[k] == parts[k] {
            k += 1;
        }
        prefix.truncate(k);
    }
    let lcp = prefix.join(".");
    // the deepest NAMED node whose OID is a prefix of (or equal to) the LCP
    let mut best: Option<(String, String)> = None;
    for (name, oid) in &mib.oids {
        if oid.is_empty() {
            continue;
        }
        if starts_with(&lcp, oid) {
            let depth = |o: &str| arcs(o).map_or(0, |a| a.len());
            if best.as_ref().map(|(_, bo)| depth(oid) > depth(bo)).unwrap_or(true) {
                best = Some((name.clone(), oid.clone()));
            }
        }
    }
    best.unwrap_or((String::new(), lcp))
}

// ── the front-panel ports ──────────────────────────────────────────────────
//
// ROAD-3518. The bridge walks only the MIB's own subtree, so MIB-II ifNumber is
// never on the bus (and would count VLAN and CPU interfaces too). The port
// count is the number of rows of the MIB's PORT TABLE: the table indexed by
// one column the MIB documents as the interface (ifIndex, or 1..ifNumber).
// Those two words are MIB-II's own names, the wire's vocabulary, not a device
// list; a MIB that documents its ports otherwise is named by `port_table` in
// config.ini.

/// How strongly a table's one index column says it is the port: 0 = it
/// "correlates to ifIndex", 1 = it ranges over "ifNumber"; `None` = not a port
/// table (no index, or more than one).
fn port_rank(grid: &Grid) -> Option<u8> {
    let mut index = grid.columns.iter().filter(|c| c.is_index);
    let (Some(only), None) = (index.next(), index.next()) else { return None };
    let says = only.description.to_ascii_lowercase();
    if says.contains("ifindex") {
        Some(0)
    } else if says.contains("ifnumber") {
        Some(1)
    } else {
        None
    }
}

/// The table whose rows are the front-panel ports: the one `named`
/// (config.ini `port_table`) when given, else the best-documented port table
/// ([`port_rank`]), the first in OID order on a tie. `Err` when `named` names
/// no table of this MIB; `Ok(None)` when the MIB documents none.
pub fn port_table<'a>(schema: &'a UiSchema, named: Option<&str>) -> Result<Option<&'a Grid>, String> {
    let grids = schema.sections.iter().flat_map(|s| s.grids.iter());
    if let Some(name) = named {
        return grids
            .clone()
            .find(|g| g.name == name)
            .map(Some)
            .ok_or_else(|| format!("port_table = {name} names no table of {}", schema.module));
    }
    Ok(grids
        .filter_map(|g| port_rank(g).map(|r| (r, oid_key(&g.oid), g)))
        .min_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)))
        .map(|(_, _, g)| g))
}

/// How many rows of `grid` a walk answered: the distinct row indices under
/// any of its columns (`<column>.<index…>`), so a MIB whose index column is
/// not-accessible still counts its rows from the others.
pub fn port_rows<'a>(grid: &Grid, walked: impl IntoIterator<Item = &'a str>) -> usize {
    let columns: Vec<Oid> = grid.columns.iter().filter_map(|c| oid(&c.oid)).collect();
    let mut rows: std::collections::BTreeSet<Vec<u32>> = std::collections::BTreeSet::new();
    for text in walked {
        let Some(o) = oid(text) else { continue };
        for c in &columns {
            match o.strip_prefix(c) {
                Some(index) if !index.is_empty() => {
                    rows.insert(index.to_vec());
                    break;
                }
                _ => {}
            }
        }
    }
    rows.len()
}

// ── OID grammar ────────────────────────────────────────────────────────────
//
// ARC BY ARC, NEVER BY TEXT, through LIB.SNMP's `Oid` (the house grammar):
// a text prefix test reads `1.3.6.1.40` as a child of `1.3.6.1.4`; arcs do not.
// The MIB hands this module dotted strings, so these are the thin seams.

/// A dotted OID as LIB.SNMP's `Oid`, or `None` when it is not one (or is
/// empty — no MIB node is the root).
fn oid(text: &str) -> Option<Oid> {
    Oid::parse(text).ok().filter(|o| !o.is_empty())
}

/// The arcs of a dotted OID, or `None`.
fn arcs(text: &str) -> Option<Vec<u32>> {
    oid(text).map(Oid::into_arcs)
}

/// `text` is `prefix` or below it, arc by arc.
fn starts_with(text: &str, prefix: &str) -> bool {
    matches!((oid(text), oid(prefix)), (Some(o), Some(p)) if o.starts_with(&p))
}

/// Is `text` exactly one level below `parent`?
fn is_child_of(text: &str, parent: &str) -> bool {
    matches!((oid(text), oid(parent)), (Some(o), Some(p)) if o.is_child_of(&p))
}

/// Put a field in the section whose OID is the longest prefix of the field's.
fn file_field(sections: &mut [Section], general: &mut Section, field: Field, oid: &str) {
    match best_section(sections, oid) {
        Some(idx) => sections[idx].fields.push(field),
        None => general.fields.push(field),
    }
}
fn file_grid(sections: &mut [Section], general: &mut Section, grid: Grid, oid: &str) {
    match best_section(sections, oid) {
        Some(idx) => sections[idx].grids.push(grid),
        None => general.grids.push(grid),
    }
}
/// Index of the section whose OID is the longest prefix of `oid`.
fn best_section(sections: &[Section], oid: &str) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None; // (idx, prefix len)
    for (i, s) in sections.iter().enumerate() {
        if s.oid.is_empty() {
            continue;
        }
        if starts_with(oid, &s.oid) {
            let l = arcs(&s.oid).map_or(0, |a| a.len());
            if best.map(|(_, bl)| l > bl).unwrap_or(true) {
                best = Some((i, l));
            }
        }
    }
    best.map(|(i, _)| i)
}

/// SNMP arc order (LIB.SNMP's `Oid: Ord`) so `.2.11.3` sorts before
/// `.2.11.22`; an unreadable OID sorts first rather than among the readable.
fn oid_key(text: &str) -> Oid {
    oid(text).unwrap_or_default()
}

/// `companyIgsGroup` → `igs`; `igsSystem` → `igs-system`. A stable id for the
/// tab, lowercased and stripped of the `company…Group` wrapper.
fn section_id(name: &str) -> String {
    let n = name
        .strip_prefix("company")
        .unwrap_or(name)
        .strip_suffix("Group")
        .unwrap_or(name.strip_prefix("company").unwrap_or(name));
    kebab(n)
}

/// `companyIgsGroup` → `Igs`, then a friendlier expansion of common acronyms.
fn humanize_group(name: &str) -> String {
    let core = name
        .strip_prefix("company")
        .unwrap_or(name)
        .strip_suffix("Group")
        .unwrap_or_else(|| name.strip_prefix("company").unwrap_or(name));
    let pretty = humanize(core);
    // expand the acronyms this class of MIB uses
    match pretty.to_ascii_lowercase().as_str() {
        "igs" => "IGMP Snooping".into(),
        "t vlan" | "tvlan" => "Tagged VLAN".into(),
        "qo s" | "qos" => "QoS".into(),
        "dot1x" => "802.1X".into(),
        "port trunk" => "Port Trunk (LAG)".into(),
        "span" => "Spanning Tree".into(),
        "traffic mgmt" => "Traffic Management".into(),
        _ => pretty,
    }
}

/// `configPortSpeed` → `Config Port Speed`; split camelCase and separators.
fn humanize(name: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for ch in name.chars() {
        if ch == '-' || ch == '_' {
            out.push(' ');
            prev_lower = false;
            continue;
        }
        if ch.is_uppercase() && prev_lower {
            out.push(' ');
        }
        out.push(ch);
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
    }
    // capitalise the first letter
    let mut c = out.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => out,
    }
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
}

fn kebab(name: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for ch in name.chars() {
        if ch == '-' || ch == '_' || ch == ' ' {
            out.push('-');
            prev_lower = false;
            continue;
        }
        if ch.is_uppercase() && prev_lower {
            out.push('-');
        }
        out.extend(ch.to_lowercase());
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
    }
    out.trim_matches('-').to_string()
}

// ─── a tiny JSON writer, so the crate needs no serde ────────────────────────

/// A minimal JSON value, enough to serialise a [`UiSchema`].
pub enum Json {
    Null,
    Bool(bool),
    Num(i64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn to_pretty(&self) -> String {
        let mut s = String::new();
        self.write(&mut s, 0);
        s
    }
    /// One line, no padding — for a JSON-Lines file (the push log), where a
    /// record must never span two lines.
    pub fn to_line(&self) -> String {
        match self {
            Json::Arr(items) => {
                let inner: Vec<String> = items.iter().map(Json::to_line).collect();
                format!("[{}]", inner.join(","))
            }
            Json::Obj(kv) => {
                let inner: Vec<String> = kv
                    .iter()
                    .map(|(k, v)| format!("{}:{}", Json::Str(k.clone()).to_line(), v.to_line()))
                    .collect();
                format!("{{{}}}", inner.join(","))
            }
            scalar => scalar.to_pretty(),
        }
    }
    fn write(&self, out: &mut String, indent: usize) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Num(n) => out.push_str(&n.to_string()),
            Json::Str(s) => {
                out.push('"');
                for c in s.chars() {
                    match c {
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        c if (c as u32) < 0x20 => {
                            out.push_str(&format!("\\u{:04x}", c as u32))
                        }
                        c => out.push(c),
                    }
                }
                out.push('"');
            }
            Json::Arr(items) => {
                if items.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push_str("[\n");
                for (i, it) in items.iter().enumerate() {
                    pad(out, indent + 1);
                    it.write(out, indent + 1);
                    if i + 1 < items.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                pad(out, indent);
                out.push(']');
            }
            Json::Obj(kv) => {
                if kv.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push_str("{\n");
                for (i, (k, v)) in kv.iter().enumerate() {
                    pad(out, indent + 1);
                    Json::Str(k.clone()).write(out, indent + 1);
                    out.push_str(": ");
                    v.write(out, indent + 1);
                    if i + 1 < kv.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                pad(out, indent);
                out.push('}');
            }
        }
    }
}

fn pad(out: &mut String, indent: usize) {
    for _ in 0..indent {
        out.push_str("  ");
    }
}

/// The UI schema's shape version, the first key of [`UiSchema::to_json`].
/// The NETWORK.Switch softapp renders this document from another repo, so a
/// renamed or removed key (or one that changes meaning) bumps it; an added
/// key does not.
pub const UI_SCHEMA_VERSION: u32 = 1;

impl UiSchema {
    /// Serialise to the JSON a front-end consumes.
    pub fn to_json(&self) -> Json {
        let opts = |o: &[(String, i64)]| {
            Json::Arr(
                o.iter()
                    .map(|(l, v)| {
                        Json::Obj(vec![
                            ("label".into(), Json::Str(l.clone())),
                            ("value".into(), Json::Num(*v)),
                        ])
                    })
                    .collect(),
            )
        };
        let field = |f: &Field| {
            let mut kv = vec![
                ("name".into(), Json::Str(f.name.clone())),
                ("oid".into(), Json::Str(f.oid.clone())),
                ("label".into(), Json::Str(f.label.clone())),
                ("widget".into(), Json::Str(f.widget.as_str().into())),
                ("access".into(), Json::Str(f.access.as_str().into())),
                ("writable".into(), Json::Bool(f.access.writable())),
            ];
            if !f.options.is_empty() {
                kv.push(("options".into(), opts(&f.options)));
            }
            if f.is_index {
                kv.push(("index".into(), Json::Bool(true)));
            }
            if let Some(d) = &f.defval {
                kv.push(("default".into(), Json::Str(d.clone())));
            }
            if !f.description.is_empty() {
                kv.push(("help".into(), Json::Str(f.description.clone())));
            }
            Json::Obj(kv)
        };
        let section = |s: &Section| {
            Json::Obj(vec![
                ("id".into(), Json::Str(s.id.clone())),
                ("title".into(), Json::Str(s.title.clone())),
                ("oid".into(), Json::Str(s.oid.clone())),
                (
                    "fields".into(),
                    Json::Arr(s.fields.iter().map(&field).collect()),
                ),
                (
                    "grids".into(),
                    Json::Arr(
                        s.grids
                            .iter()
                            .map(|g| {
                                Json::Obj(vec![
                                    ("name".into(), Json::Str(g.name.clone())),
                                    ("oid".into(), Json::Str(g.oid.clone())),
                                    ("title".into(), Json::Str(g.title.clone())),
                                    ("help".into(), Json::Str(g.description.clone())),
                                    (
                                        "columns".into(),
                                        Json::Arr(g.columns.iter().map(&field).collect()),
                                    ),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ])
        };
        Json::Obj(vec![
            ("schemaVersion".into(), Json::Num(UI_SCHEMA_VERSION as i64)),
            ("module".into(), Json::Str(self.module.clone())),
            ("rootName".into(), Json::Str(self.root_name.clone())),
            ("rootOid".into(), Json::Str(self.root_oid.clone())),
            (
                "sections".into(),
                Json::Arr(self.sections.iter().map(&section).collect()),
            ),
        ])
    }

    /// A one-line-per-section summary, for a human eyeballing a new MIB.
    pub fn outline(&self) -> String {
        let mut s = format!(
            "{} — root {} ({})\n",
            self.module, self.root_name, self.root_oid
        );
        for sec in &self.sections {
            s.push_str(&format!(
                "  {:22} {} field(s), {} grid(s)\n",
                sec.title,
                sec.fields.len(),
                sec.grids.len()
            ));
        }
        s
    }
}

/// Convenience: MIB source → schema JSON string.
pub fn schema_json(src: &str) -> String {
    build(&crate::parse::parse(src)).to_json().to_pretty()
}

#[cfg(test)]
mod tests {

    /// The rendered schema says its shape version first.
    #[test]
    fn the_ui_schema_carries_its_version() {
        let schema = UiSchema { module: "m".into(), root_name: String::new(), root_oid: String::new(), sections: vec![] };
        let text = schema.to_json().to_pretty();
        assert!(text.contains("\"schemaVersion\": 1") || text.contains("\"schemaVersion\":1"), "{text}");
    }


    /// LIB.SNMP's `Oid` vectors through the seams this module uses.
    #[test]
    fn oids_follow_lib_snmp_s_grammar() {
        assert_eq!(arcs("1.3.6.1.2.1.1.1.0"), Some(vec![1, 3, 6, 1, 2, 1, 1, 1, 0]));
        assert_eq!(arcs(".1.3.6."), Some(vec![1, 3, 6]), "leading/trailing dot optional");
        assert_eq!(arcs("1..3"), None);
        assert_eq!(arcs("1.x.3"), None);
        assert_eq!(arcs("1.4294967296"), None, "an arc above u32");
        assert_eq!(arcs(""), None);
        assert!(is_child_of("1.3.6.1.4.1", "1.3.6.1.4"));
        assert!(!is_child_of("1.3.6.1.40", "1.3.6.1.4"), "a text prefix is not an arc prefix");
        assert!(!is_child_of("1.3.6.1.4.1.2", "1.3.6.1.4"), "two levels down");
        assert!(!is_child_of("1.3.6.1.4", "1.3.6.1.4"));
        assert!(starts_with("1.3.6.1.4", "1.3.6.1.4"));
        assert!(!starts_with("1.3.6.1.40.2", "1.3.6.1.4"));
        let mut v = vec!["1.3.6.1.2.11.22", "1.3.6.1.2.11.3", "1.3.6.1.2.2"];
        v.sort_by(|a, b| oid_key(a).cmp(&oid_key(b)));
        assert_eq!(v, ["1.3.6.1.2.2", "1.3.6.1.2.11.3", "1.3.6.1.2.11.22"]);
    }

    use super::*;
    use crate::parse::parse;

    const MINI: &str = r#"
        T DEFINITIONS ::= BEGIN
        enterprises OBJECT IDENTIFIER ::= { iso 0 }
        trendnet OBJECT IDENTIFIER ::= { enterprises 28866 }
        products OBJECT IDENTIFIER ::= { trendnet 2 }
        teg OBJECT IDENTIFIER ::= { products 11 }
        igs OBJECT IDENTIFIER ::= { teg 22 }
        cfg OBJECT IDENTIFIER ::= { teg 11 }
        igsStatus OBJECT-TYPE SYNTAX INTEGER { enabled(1), disabled(2) }
            ACCESS read-write STATUS mandatory DESCRIPTION "onoff" ::= { igs 2 }
        sysName OBJECT-TYPE SYNTAX DisplayString ACCESS read-write STATUS mandatory
            DESCRIPTION "name" ::= { cfg 1 }
        END
    "#;

    #[test]
    fn enum_rw_toggle_and_string_field() {
        let sch = build(&parse(MINI));
        let igs = sch.sections.iter().find(|s| s.title.contains("IGMP")).unwrap();
        let f = &igs.fields[0];
        assert_eq!(f.widget, Widget::Toggle, "enabled/disabled rw is a toggle");
        assert_eq!(f.options.len(), 2);
    }

    #[test]
    fn sections_come_from_groups_and_drop_empties() {
        let sch = build(&parse(MINI));
        // igs and cfg both have a field; no empty tabs
        assert!(sch.sections.iter().all(|s| !s.fields.is_empty() || !s.grids.is_empty()));
        assert!(sch.sections.iter().any(|s| s.title.contains("IGMP")));
    }

    #[test]
    fn widget_table_is_stable() {
        assert_eq!(widget_for(&Syntax::IpAddress, Access::ReadWrite), Widget::Ip);
        assert_eq!(widget_for(&Syntax::Counter, Access::ReadOnly), Widget::Counter);
        assert_eq!(widget_for(&Syntax::PortList, Access::ReadWrite), Widget::PortList);
        assert_eq!(widget_for(&Syntax::Integer, Access::ReadOnly), Widget::NumberRo);
    }
}
