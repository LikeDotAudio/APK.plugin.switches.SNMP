// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apkaudio-mib` — turn a device's SNMP MIB into the UI that configures it.
//!
//! THE MIB IS THE SOURCE OF TRUTH, AND THIS CRATE KNOWS NOTHING ELSE. Feed it a
//! `.mib` file and it produces two things: a [`Mib`] model (every object, its
//! OID, its SYNTAX, its ACCESS, its enum, its table) and — from that — a
//! [`schema::UiSchema`], the device-agnostic description a front-end renders as
//! tabs, fields and grids. Point it at another switch's MIB and you get that
//! switch's UI; nothing here is specific to any vendor. The goal it serves:
//! one flexible, MIB-driven switch-configuration UI for every switch.
//!
//! THE MAPPING IS MECHANICAL, WHICH IS WHY IT GENERALISES:
//!
//! ```text
//!   OID group (companyIgsGroup)        → a UI section / tab
//!   scalar,      read-only             → a display field
//!   scalar,      read-write            → an editable field
//!   INTEGER { enabled(1),disabled(2) } → a select / toggle
//!   SEQUENCE OF … (a table)            → an editable grid
//!   a PortList column                  → a port-picker
//!   DESCRIPTION text                   → the field's help
//! ```
//!
//! The parser [`parse`] is a pragmatic SMIv1/v2 reader: it covers the
//! constructs real switch MIBs use (OID nodes, `OBJECT-TYPE`, `INTEGER` enums,
//! `SEQUENCE {}` rows, textual conventions) and skips the module boilerplate it
//! does not need. It is tolerant: an object whose OID cannot be resolved is
//! kept with an empty OID rather than dropped, so a partial MIB still yields a
//! partial UI instead of nothing.

//!
//! AND IT IS THE `snmp` PLUGIN (`src/bin/apk-snmp.rs`): two agents on
//! apk-plugin-runner — [`run_bridge_agent`] walks the switch and publishes what
//! it says under the switch's identity, [`run_http_agent`] serves the live
//! gateway the NETWORK.Switch softapp calls. Both read `[snmp]` in config.ini
//! ([`settings`]).

pub mod bridge;
pub mod gateway;
pub mod http;
pub mod identity;
pub mod locate;
pub mod parse;
pub mod schema;
pub mod self_test;
pub mod settings;
pub mod snmp;
pub mod write;

pub use bridge::run_bridge_agent;
pub use gateway::run_http_agent;

use std::collections::BTreeMap;

/// One parsed MIB module: its name, its OID tree, its objects and its tables.
#[derive(Debug, Clone, Default)]
pub struct Mib {
    /// The module name, e.g. `TEG-240WS-C1-MIB`.
    pub module: String,
    /// Every named OID node (groups AND objects), name → resolved dotted OID
    /// (empty when it could not be resolved from a known anchor).
    pub oids: BTreeMap<String, String>,
    /// Every `OBJECT-TYPE`, in file order. Includes table and row markers
    /// (`access = NotAccessible`); [`objects`](Mib::objects) filters those out.
    pub all_objects: Vec<Object>,
    /// The tables (`SYNTAX SEQUENCE OF …`), each with its resolved columns.
    pub tables: Vec<Table>,
    /// Textual conventions and type aliases, name → the base type they reduce
    /// to (e.g. `OwnerString → DisplayString`, `PortList → PortList`).
    pub type_aliases: BTreeMap<String, Syntax>,
}

impl Mib {
    /// The accessible scalars — what becomes a plain field. Table rows and the
    /// not-accessible structural markers are excluded; columns live on their
    /// [`Table`]. A scalar is an object whose OID is not inside any table.
    pub fn scalars(&self) -> Vec<&Object> {
        let table_oids: Vec<&str> = self.tables.iter().map(|t| t.oid.as_str()).collect();
        self.all_objects
            .iter()
            .filter(|o| o.access != Access::NotAccessible)
            .filter(|o| {
                // Exclude columns: their OID sits under a table's entry OID.
                !table_oids
                    .iter()
                    .any(|t| !t.is_empty() && o.oid.starts_with(&format!("{t}.")))
            })
            .collect()
    }
}

/// One `OBJECT-TYPE` definition.
#[derive(Debug, Clone)]
pub struct Object {
    pub name: String,
    /// Resolved dotted OID, or empty if it could not be resolved.
    pub oid: String,
    /// The name of the parent OID node and this object's sub-identifier —
    /// what the MIB literally wrote (`::= { igsSystem 2 }`).
    pub parent: String,
    pub sub: u32,
    pub syntax: Syntax,
    pub access: Access,
    pub status: String,
    pub description: String,
    /// For a row entry: the columns that index it. Empty otherwise.
    pub index: Vec<String>,
    /// A default, verbatim as written (`DEFVAL { 2 }` → "2").
    pub defval: Option<String>,
}

/// A conceptual table: the `SEQUENCE OF` object, plus the columns of its row,
/// resolved from the row's `SEQUENCE {}` and each column's own `OBJECT-TYPE`.
#[derive(Debug, Clone)]
pub struct Table {
    /// The table object's name (`configPortTable`).
    pub name: String,
    /// The table object's resolved OID.
    pub oid: String,
    pub description: String,
    /// The columns of one row, in declaration order.
    pub columns: Vec<Object>,
    /// The index column names (from the entry's `INDEX { … }`).
    pub index: Vec<String>,
}

/// SNMP MAX-ACCESS / ACCESS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    ReadWrite,
    WriteOnly,
    NotAccessible,
    /// `accessible-for-notify` and anything unrecognised.
    Other,
}

impl Access {
    pub fn parse(s: &str) -> Access {
        match s {
            "read-only" => Access::ReadOnly,
            "read-write" => Access::ReadWrite,
            "write-only" => Access::WriteOnly,
            "not-accessible" => Access::NotAccessible,
            _ => Access::Other,
        }
    }
    pub fn writable(self) -> bool {
        matches!(self, Access::ReadWrite | Access::WriteOnly)
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Access::ReadOnly => "read-only",
            Access::ReadWrite => "read-write",
            Access::WriteOnly => "write-only",
            Access::NotAccessible => "not-accessible",
            Access::Other => "other",
        }
    }
}

/// The SYNTAX of an object — the half of the MIB that decides the widget.
#[derive(Debug, Clone, PartialEq)]
pub enum Syntax {
    /// A bare integer.
    Integer,
    /// A named enumeration: `(label, value)` pairs, in declaration order.
    Enum(Vec<(String, i64)>),
    DisplayString,
    OctetString,
    IpAddress,
    /// `PhysAddress` / `MacAddress` — six octets, shown as a MAC.
    MacAddress,
    Counter,
    Gauge,
    TimeTicks,
    Unsigned32,
    /// The port-bitmap textual convention — becomes a port-picker.
    PortList,
    /// A table object: `SEQUENCE OF <entry-type>`.
    SequenceOf(String),
    /// A row object: `SYNTAX <EntryType>` (same name as the SEQUENCE).
    Row(String),
    /// A type this parser did not special-case (kept by name so a reader can
    /// still see what the MIB said).
    Named(String),
}
