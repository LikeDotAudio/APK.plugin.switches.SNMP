// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The MIB reader: text → tokens → [`Mib`].
//!
//! A PRAGMATIC SMI PARSER, NOT A CONFORMANT ONE. It reads what switch MIBs
//! actually contain — the `OBJECT IDENTIFIER`, `OBJECT-TYPE`, `INTEGER` enum,
//! `SEQUENCE {}` row and textual-convention forms — and steps over the rest
//! (IMPORTS, MODULE-IDENTITY prose, macros) rather than failing on it. The
//! tokenizer's one job beyond splitting words is to keep quoted DESCRIPTION
//! strings whole and to drop `--` comments, because a MIB is mostly comment.

use crate::{Access, Mib, Object, Syntax, Table};
use std::collections::BTreeMap;

/// The anchors every enterprise MIB hangs off. Seeded so a name resolved to
/// `enterprises` becomes a real dotted OID without needing the standard MIBs.
fn anchors() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("iso", "1"),
        ("org", "1.3"),
        ("dod", "1.3.6"),
        ("internet", "1.3.6.1"),
        ("directory", "1.3.6.1.1"),
        ("mgmt", "1.3.6.1.2"),
        ("mib-2", "1.3.6.1.2.1"),
        ("mib", "1.3.6.1.2.1"),
        ("transmission", "1.3.6.1.2.1.10"),
        ("experimental", "1.3.6.1.3"),
        ("private", "1.3.6.1.4"),
        ("enterprises", "1.3.6.1.4.1"),
    ])
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Str(String),
    Num(i64),
    LBrace,
    RBrace,
    LParen,
    RParen,
    Comma,
    Assign, // ::=
    Semi,   // ; (ends IMPORTS)
}

/// Split MIB source into tokens, dropping comments. `--` starts a comment that
/// runs to the next `--` or to end of line (the SMI rule); a `"…"` string is
/// kept whole, comment markers inside it and all.
fn tokenize(src: &str) -> Vec<Tok> {
    let b = src.as_bytes();
    let mut i = 0;
    let n = b.len();
    let mut out = Vec::new();
    while i < n {
        let c = b[i];
        // whitespace
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // comment: -- … to end of line.
        //
        // SMI's letter says `--` toggles: a second `--` on the line CLOSES the
        // comment. But that rule turns every `-- ----------- Revision` banner
        // line — which real MIBs are full of — into live tokens (the pair of
        // dashes closes an empty comment and "Revision" leaks out). Every
        // practical MIB compiler treats `--` as a line comment instead, and so
        // do we: from `--` to the newline, whatever dashes are in between.
        if c == b'-' && i + 1 < n && b[i + 1] == b'-' {
            i += 2;
            while i < n && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // quoted string
        if c == b'"' {
            i += 1;
            let start = i;
            while i < n && b[i] != b'"' {
                i += 1;
            }
            let s = String::from_utf8_lossy(&b[start..i.min(n)]).to_string();
            out.push(Tok::Str(collapse_ws(&s)));
            i += 1; // closing quote
            continue;
        }
        match c {
            b'{' => {
                out.push(Tok::LBrace);
                i += 1;
            }
            b'}' => {
                out.push(Tok::RBrace);
                i += 1;
            }
            b'(' => {
                out.push(Tok::LParen);
                i += 1;
            }
            b')' => {
                out.push(Tok::RParen);
                i += 1;
            }
            b',' => {
                out.push(Tok::Comma);
                i += 1;
            }
            b';' => {
                out.push(Tok::Semi);
                i += 1;
            }
            b':' if i + 2 < n && b[i + 1] == b':' && b[i + 2] == b'=' => {
                out.push(Tok::Assign);
                i += 3;
            }
            _ => {
                // a bareword: letters, digits, '-', '_'
                let start = i;
                while i < n {
                    let d = b[i];
                    if d.is_ascii_alphanumeric() || d == b'-' || d == b'_' || d == b'.' {
                        i += 1;
                    } else {
                        break;
                    }
                }
                if i == start {
                    // an unrecognised byte; skip it
                    i += 1;
                    continue;
                }
                let w = &src[start..i];
                if let Ok(num) = w.parse::<i64>() {
                    out.push(Tok::Num(num));
                } else {
                    out.push(Tok::Word(w.to_string()));
                }
            }
        }
    }
    out
}

/// DESCRIPTION strings arrive wrapped and indented; collapse runs of
/// whitespace to single spaces and trim, so a field's help is one clean line.
fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Map a `SYNTAX` type word to a [`Syntax`], resolving known textual
/// conventions. `PhysAddress`/`MacAddress` → MAC; unknown names are kept.
fn base_syntax(name: &str, aliases: &BTreeMap<String, Syntax>) -> Syntax {
    if let Some(a) = aliases.get(name) {
        return a.clone();
    }
    match name {
        "INTEGER" | "Integer32" => Syntax::Integer,
        "DisplayString" | "OwnerString" | "SnmpAdminString" => Syntax::DisplayString,
        "IpAddress" => Syntax::IpAddress,
        "PhysAddress" | "MacAddress" => Syntax::MacAddress,
        "Counter" | "Counter32" | "Counter64" => Syntax::Counter,
        "Gauge" | "Gauge32" => Syntax::Gauge,
        "TimeTicks" => Syntax::TimeTicks,
        "Unsigned32" => Syntax::Unsigned32,
        "PortList" => Syntax::PortList,
        other => Syntax::Named(other.to_string()),
    }
}

struct Parser {
    t: Vec<Tok>,
    i: usize,
    mib: Mib,
    /// name → (parent-name, sub) for every OID node, resolved in a second pass.
    edges: Vec<(String, String, u32)>,
    /// row-entry-type name → (column names, index names), from `SEQUENCE {}`.
    rows: BTreeMap<String, (Vec<String>, Vec<String>)>,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn at(&self, k: usize) -> Option<&Tok> {
        self.t.get(self.i + k)
    }
    fn bump(&mut self) -> Option<Tok> {
        let t = self.t.get(self.i).cloned();
        self.i += 1;
        t
    }
    fn is_word(&self, k: usize, w: &str) -> bool {
        matches!(self.at(k), Some(Tok::Word(x)) if x == w)
    }

    fn run(&mut self) {
        // skip to BEGIN, capturing the module name (the Word before DEFINITIONS)
        while let Some(tok) = self.peek() {
            if let Tok::Word(w) = tok {
                if w == "DEFINITIONS" {
                    // the module name is the previous Word we saw
                    break;
                }
                if self.mib.module.is_empty() {
                    self.mib.module = w.clone();
                }
            }
            self.i += 1;
        }
        // advance past DEFINITIONS … BEGIN
        while let Some(tok) = self.bump() {
            if matches!(tok, Tok::Word(ref w) if w == "BEGIN") {
                break;
            }
        }

        loop {
            let Some(tok) = self.peek().cloned() else { break };
            match tok {
                Tok::Word(ref w) if w == "END" => break,
                Tok::Word(ref w) if w == "IMPORTS" => self.skip_to_semi(),
                Tok::Word(name) => self.definition(name),
                _ => {
                    self.i += 1;
                }
            }
        }
        self.resolve_oids();
        self.build_tables();
    }

    fn skip_to_semi(&mut self) {
        while let Some(t) = self.bump() {
            if t == Tok::Semi {
                break;
            }
        }
    }

    /// A top-level definition beginning with a name Word already at the cursor.
    fn definition(&mut self, name: String) {
        // NAME OBJECT-TYPE …
        if self.is_word(1, "OBJECT-TYPE") {
            self.i += 2;
            self.object_type(name);
            return;
        }
        // NAME OBJECT IDENTIFIER ::= { parent sub }
        if self.is_word(1, "OBJECT") && self.is_word(2, "IDENTIFIER") {
            self.i += 3;
            if let Some((p, s)) = self.oid_tail() {
                self.edges.push((name, p, s));
            }
            return;
        }
        // NAME ::= <type assignment>
        if matches!(self.at(1), Some(Tok::Assign)) {
            self.i += 2;
            self.type_assignment(name);
            return;
        }
        // something else (a stray keyword / macro head) — step over it
        self.i += 1;
    }

    /// Parse `::= { parentName sub }` sitting at the cursor. Also accepts a
    /// numeric-only path but switch MIBs always name the parent.
    fn oid_tail(&mut self) -> Option<(String, u32)> {
        if !matches!(self.peek(), Some(Tok::Assign)) {
            return None;
        }
        self.i += 1;
        if !matches!(self.peek(), Some(Tok::LBrace)) {
            return None;
        }
        self.i += 1;
        let mut parent = String::new();
        let mut sub: Option<u32> = None;
        while let Some(tok) = self.bump() {
            match tok {
                Tok::RBrace => break,
                Tok::Word(w) => parent = w,
                Tok::Num(nnum) => sub = Some(nnum as u32),
                Tok::LParen => {
                    // e.g. iso(1) org(3) — anchor spelled inline; skip the (n)
                    while let Some(t) = self.bump() {
                        if t == Tok::RParen {
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        sub.map(|s| (parent, s))
    }

    /// The body of an `OBJECT-TYPE`, cursor just after the `OBJECT-TYPE` word,
    /// through to and including its `::= { parent sub }`.
    fn object_type(&mut self, name: String) {
        let mut syntax = Syntax::Named("unknown".into());
        let mut access = Access::Other;
        let mut status = String::new();
        let mut description = String::new();
        let mut index = Vec::new();
        let mut defval = None;

        loop {
            match self.peek().cloned() {
                Some(Tok::Assign) => {
                    if let Some((p, s)) = self.oid_tail() {
                        let obj = Object {
                            name: name.clone(),
                            oid: String::new(),
                            parent: p.clone(),
                            sub: s,
                            syntax,
                            access,
                            status,
                            description,
                            index,
                            defval,
                        };
                        self.edges.push((name, p, s));
                        self.mib.all_objects.push(obj);
                    }
                    return;
                }
                Some(Tok::Word(w)) => match w.as_str() {
                    "SYNTAX" => {
                        self.i += 1;
                        syntax = self.syntax();
                    }
                    "ACCESS" | "MAX-ACCESS" => {
                        self.i += 1;
                        if let Some(Tok::Word(a)) = self.bump() {
                            access = Access::parse(&a);
                        }
                    }
                    "STATUS" => {
                        self.i += 1;
                        if let Some(Tok::Word(s)) = self.bump() {
                            status = s;
                        }
                    }
                    "DESCRIPTION" | "REFERENCE" => {
                        let is_desc = w == "DESCRIPTION";
                        self.i += 1;
                        if let Some(Tok::Str(s)) = self.peek().cloned() {
                            self.i += 1;
                            if is_desc {
                                description = s;
                            }
                        }
                    }
                    "INDEX" => {
                        self.i += 1;
                        index = self.brace_word_list();
                    }
                    "DEFVAL" => {
                        self.i += 1;
                        defval = self.brace_value();
                    }
                    _ => {
                        self.i += 1;
                    }
                },
                Some(_) => {
                    self.i += 1;
                }
                None => return,
            }
        }
    }

    /// Parse a `SYNTAX` clause value at the cursor.
    fn syntax(&mut self) -> Syntax {
        match self.peek().cloned() {
            Some(Tok::Word(w)) => {
                match w.as_str() {
                    "INTEGER" | "Integer32" => {
                        self.i += 1;
                        if matches!(self.peek(), Some(Tok::LBrace)) {
                            Syntax::Enum(self.enum_body())
                        } else {
                            self.skip_range();
                            Syntax::Integer
                        }
                    }
                    "OCTET" => {
                        // OCTET STRING [ (SIZE (…)) ]
                        self.i += 1;
                        if self.is_word(0, "STRING") {
                            self.i += 1;
                        }
                        self.skip_range();
                        Syntax::OctetString
                    }
                    "SEQUENCE" => {
                        self.i += 1;
                        if self.is_word(0, "OF") {
                            self.i += 1;
                            if let Some(Tok::Word(entry)) = self.bump() {
                                return Syntax::SequenceOf(entry);
                            }
                        }
                        Syntax::Named("SEQUENCE".into())
                    }
                    other => {
                        self.i += 1;
                        self.skip_range();
                        // A row object's SYNTAX is the entry type itself
                        // (same name a SEQUENCE OF referenced). We tag it Row;
                        // build_tables decides which are real rows.
                        let base = base_syntax(other, &self.mib.type_aliases);
                        if let Syntax::Named(nm) = &base {
                            if nm.chars().next().map(|c| c.is_uppercase()).unwrap_or(false) {
                                return Syntax::Row(nm.clone());
                            }
                        }
                        base
                    }
                }
            }
            _ => Syntax::Named("unknown".into()),
        }
    }

    /// `{ label(n), label(n), … }` → the pairs. Cursor at the `{`.
    fn enum_body(&mut self) -> Vec<(String, i64)> {
        let mut out = Vec::new();
        if !matches!(self.peek(), Some(Tok::LBrace)) {
            return out;
        }
        self.i += 1;
        let mut label = String::new();
        while let Some(tok) = self.bump() {
            match tok {
                Tok::RBrace => break,
                Tok::Word(w) => label = w,
                Tok::LParen => {
                    if let Some(Tok::Num(v)) = self.peek().cloned() {
                        self.i += 1;
                        out.push((std::mem::take(&mut label), v));
                    }
                    // consume through ')'
                    while let Some(t) = self.bump() {
                        if t == Tok::RParen {
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Skip a `( … )` size/range constraint if one sits at the cursor.
    fn skip_range(&mut self) {
        if matches!(self.peek(), Some(Tok::LParen)) {
            let mut depth = 0;
            while let Some(t) = self.bump() {
                match t {
                    Tok::LParen => depth += 1,
                    Tok::RParen => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// `{ a, b, c }` of Words → the list. Cursor at the `{`.
    fn brace_word_list(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        if !matches!(self.peek(), Some(Tok::LBrace)) {
            return out;
        }
        self.i += 1;
        while let Some(tok) = self.bump() {
            match tok {
                Tok::RBrace => break,
                Tok::Word(w) => out.push(w),
                _ => {}
            }
        }
        out
    }

    /// `{ value }` → the value as text. Cursor at the `{`.
    fn brace_value(&mut self) -> Option<String> {
        if !matches!(self.peek(), Some(Tok::LBrace)) {
            return None;
        }
        self.i += 1;
        let mut v = None;
        while let Some(tok) = self.bump() {
            match tok {
                Tok::RBrace => break,
                Tok::Word(w) => v = Some(w),
                Tok::Num(nnum) => v = Some(nnum.to_string()),
                _ => {}
            }
        }
        v
    }

    /// `NAME ::= <type>` — a `SEQUENCE {}` row, a `TEXTUAL-CONVENTION`, or a
    /// plain alias. Cursor just after the `::=`.
    fn type_assignment(&mut self, name: String) {
        match self.peek().cloned() {
            Some(Tok::Word(w)) if w == "SEQUENCE" => {
                self.i += 1;
                if matches!(self.peek(), Some(Tok::LBrace)) {
                    let (cols, _idx) = self.sequence_body();
                    self.rows.insert(name, (cols, Vec::new()));
                }
            }
            Some(Tok::Word(w)) if w == "TEXTUAL-CONVENTION" => {
                // scan forward to its SYNTAX and reduce to a base type
                self.i += 1;
                let mut base = Syntax::Named(name.clone());
                while let Some(tok) = self.peek().cloned() {
                    match tok {
                        Tok::Word(ref k) if k == "SYNTAX" => {
                            self.i += 1;
                            base = self.syntax();
                            break;
                        }
                        // stop if we run into the next definition boundary
                        Tok::Word(ref k)
                            if k == "OBJECT-TYPE" || k == "OBJECT" =>
                        {
                            break
                        }
                        _ => self.i += 1,
                    }
                }
                self.mib.type_aliases.insert(name, base);
            }
            Some(Tok::Word(_)) => {
                // plain alias: NAME ::= DisplayString  (etc.)
                let base = self.syntax();
                self.mib.type_aliases.insert(name, base);
            }
            _ => {
                self.i += 1;
            }
        }
    }

    /// `{ col Type, col Type, … }` → column names (types skipped). Cursor at `{`.
    fn sequence_body(&mut self) -> (Vec<String>, Vec<String>) {
        let mut cols = Vec::new();
        if !matches!(self.peek(), Some(Tok::LBrace)) {
            return (cols, Vec::new());
        }
        self.i += 1;
        // each field: <colName> <type…> [,]  — the column is the first Word
        // after a comma or the opening brace.
        let mut expect_name = true;
        let mut depth = 1;
        while let Some(tok) = self.bump() {
            match tok {
                Tok::LBrace | Tok::LParen => depth += 1,
                Tok::RParen => depth -= 1,
                Tok::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                Tok::Comma if depth == 1 => expect_name = true,
                Tok::Word(w) if expect_name && depth == 1 => {
                    cols.push(w);
                    expect_name = false;
                }
                _ => {}
            }
        }
        (cols, Vec::new())
    }

    /// Second pass: resolve every named OID node to a dotted string.
    fn resolve_oids(&mut self) {
        let anchors = anchors();
        // name → (parent, sub)
        let mut parent_of: BTreeMap<String, (String, u32)> = BTreeMap::new();
        for (name, parent, sub) in &self.edges {
            parent_of.insert(name.clone(), (parent.clone(), *sub));
        }
        let mut memo: BTreeMap<String, String> = BTreeMap::new();
        // resolve with a visited-guard against cycles
        fn resolve(
            name: &str,
            parent_of: &BTreeMap<String, (String, u32)>,
            anchors: &BTreeMap<&'static str, &'static str>,
            memo: &mut BTreeMap<String, String>,
            depth: usize,
        ) -> String {
            if depth > 64 {
                return String::new();
            }
            if let Some(v) = memo.get(name) {
                return v.clone();
            }
            if let Some(a) = anchors.get(name) {
                return a.to_string();
            }
            let Some((parent, sub)) = parent_of.get(name) else {
                return String::new();
            };
            let base = resolve(parent, parent_of, anchors, memo, depth + 1);
            let full = if base.is_empty() {
                String::new()
            } else {
                format!("{base}.{sub}")
            };
            memo.insert(name.to_string(), full.clone());
            full
        }
        let names: Vec<String> = parent_of.keys().cloned().collect();
        for name in names {
            let oid = resolve(&name, &parent_of, &anchors, &mut memo, 0);
            if !oid.is_empty() {
                self.mib.oids.insert(name.clone(), oid);
            } else {
                self.mib.oids.entry(name.clone()).or_default();
            }
        }
        // stamp resolved OIDs onto the objects
        for obj in &mut self.mib.all_objects {
            if let Some(oid) = self.mib.oids.get(&obj.name) {
                obj.oid = oid.clone();
            }
        }
    }

    /// Turn every `SEQUENCE OF` object into a [`Table`] with resolved columns.
    fn build_tables(&mut self) {
        let objs = self.mib.all_objects.clone();
        for tobj in &objs {
            let Syntax::SequenceOf(entry_type) = &tobj.syntax else {
                continue;
            };
            // the row-entry object references the same entry_type via INDEX;
            // find its INDEX and the SEQUENCE column order.
            let index = objs
                .iter()
                .find(|o| matches!(&o.syntax, Syntax::Row(rt) if rt == entry_type))
                .map(|o| o.index.clone())
                .unwrap_or_default();
            let col_order = self
                .rows
                .get(entry_type)
                .map(|(c, _)| c.clone())
                .unwrap_or_default();
            let mut columns = Vec::new();
            for col_name in &col_order {
                if let Some(col) = objs.iter().find(|o| &o.name == col_name) {
                    columns.push(col.clone());
                }
            }
            self.mib.tables.push(Table {
                name: tobj.name.clone(),
                oid: tobj.oid.clone(),
                description: tobj.description.clone(),
                columns,
                index,
            });
        }
    }
}

/// Parse MIB source into a [`Mib`] model.
pub fn parse(src: &str) -> Mib {
    let mut p = Parser {
        t: tokenize(src),
        i: 0,
        mib: Mib::default(),
        edges: Vec::new(),
        rows: BTreeMap::new(),
    };
    p.run();
    p.mib
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINI: &str = r#"
        TEST-MIB DEFINITIONS ::= BEGIN
        IMPORTS enterprises FROM RFC1155-SMI;
        trendnet     OBJECT IDENTIFIER ::= { enterprises 28866 }
        products     OBJECT IDENTIFIER ::= { trendnet 2 }
        teg          OBJECT IDENTIFIER ::= { products 11 }
        igs          OBJECT IDENTIFIER ::= { teg 22 }
        igsSystem    OBJECT IDENTIFIER ::= { igs 1 }

        igsStatus OBJECT-TYPE
            SYNTAX INTEGER { enabled(1), disabled(2) }
            ACCESS read-write
            STATUS mandatory
            DESCRIPTION "Enables or disables IGMP snooping."
            DEFVAL { 2 }
            ::= { igsSystem 2 }

        portTable OBJECT-TYPE
            SYNTAX SEQUENCE OF PortEntry
            ACCESS not-accessible
            STATUS mandatory
            DESCRIPTION "the ports"
            ::= { teg 6 }
        portEntry OBJECT-TYPE
            SYNTAX PortEntry
            ACCESS not-accessible
            STATUS mandatory
            INDEX { portIndex }
            ::= { portTable 1 }
        PortEntry ::= SEQUENCE { portIndex INTEGER, portSpeed INTEGER }
        portIndex OBJECT-TYPE
            SYNTAX INTEGER
            ACCESS read-only
            STATUS mandatory
            DESCRIPTION "index"
            ::= { portEntry 1 }
        portSpeed OBJECT-TYPE
            SYNTAX INTEGER { auto(2), rate1000M-Full(7) }
            ACCESS read-write
            STATUS mandatory
            DESCRIPTION "speed"
            ::= { portEntry 2 }
        END
    "#;

    #[test]
    fn module_name_is_read() {
        assert_eq!(parse(MINI).module, "TEST-MIB");
    }

    #[test]
    fn oids_resolve_through_the_enterprise_anchor() {
        let m = parse(MINI);
        assert_eq!(m.oids.get("trendnet").unwrap(), "1.3.6.1.4.1.28866");
        assert_eq!(m.oids.get("igsSystem").unwrap(), "1.3.6.1.4.1.28866.2.11.22.1");
        assert_eq!(m.oids.get("igsStatus").unwrap(), "1.3.6.1.4.1.28866.2.11.22.1.2");
    }

    #[test]
    fn a_scalar_enum_is_captured_with_access_and_default() {
        let m = parse(MINI);
        let s = m.all_objects.iter().find(|o| o.name == "igsStatus").unwrap();
        assert_eq!(s.access, Access::ReadWrite);
        assert_eq!(s.defval.as_deref(), Some("2"));
        match &s.syntax {
            Syntax::Enum(v) => {
                assert_eq!(v, &vec![("enabled".into(), 1), ("disabled".into(), 2)])
            }
            other => panic!("expected enum, got {other:?}"),
        }
    }

    #[test]
    fn a_table_resolves_its_columns_and_index() {
        let m = parse(MINI);
        assert_eq!(m.tables.len(), 1);
        let t = &m.tables[0];
        assert_eq!(t.name, "portTable");
        assert_eq!(t.index, vec!["portIndex".to_string()]);
        let cols: Vec<&str> = t.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(cols, vec!["portIndex", "portSpeed"]);
    }

    #[test]
    fn scalars_excludes_table_columns() {
        let m = parse(MINI);
        let names: Vec<&str> = m.scalars().iter().map(|o| o.name.as_str()).collect();
        assert!(names.contains(&"igsStatus"));
        assert!(!names.contains(&"portSpeed"), "columns are not scalars");
    }
}
