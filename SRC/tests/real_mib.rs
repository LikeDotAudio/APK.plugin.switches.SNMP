// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! The crate proven against a REAL switch MIB, not a hand-built miniature.
//!
//! The fixture is the TEG-240WS C1/C2 vendor MIB (enterprise 28866, product
//! `.2.11`), the first device the MIB-driven UI targets. These assertions are
//! the contract a UI renderer depends on: the tabs it will draw, and that a
//! read-write speed enum becomes a `select` carrying every rate the switch
//! offers. Nothing here is TRENDnet-specific in the CODE — only the fixture is.

use apkaudio_mib::schema::{build, Widget};
use apkaudio_mib::{parse, Access, Syntax};

const MIB: &str = include_str!("fixtures/TEG-240WS-MIB-v1.00.mib");

#[test]
fn parses_the_whole_module() {
    let m = parse::parse(MIB);
    assert_eq!(m.module, "TEG-240WS-C1-MIB");
    // 122 accessible+structural objects, 13 conceptual tables.
    assert!(m.all_objects.len() >= 120, "objects: {}", m.all_objects.len());
    assert_eq!(m.tables.len(), 13);
}

#[test]
fn the_product_root_is_teg_240wsc1() {
    let sch = build(&parse::parse(MIB));
    assert_eq!(sch.root_oid, "1.3.6.1.4.1.28866.2.11");
    assert_eq!(sch.root_name, "teg-240wsc1");
}

#[test]
fn the_tabs_match_the_switch_web_ui() {
    let sch = build(&parse::parse(MIB));
    let titles: Vec<&str> = sch.sections.iter().map(|s| s.title.as_str()).collect();
    for expected in [
        "Config",
        "Tagged VLAN",
        "IGMP Snooping",
        "802.1X",
        "QoS",
        "Spanning Tree",
    ] {
        assert!(titles.contains(&expected), "missing tab {expected}: {titles:?}");
    }
}

#[test]
fn igmp_status_is_a_writable_toggle() {
    let m = parse::parse(MIB);
    let o = m.all_objects.iter().find(|o| o.name == "igsStatus").unwrap();
    assert_eq!(o.access, Access::ReadWrite);
    assert_eq!(o.oid, "1.3.6.1.4.1.28866.2.11.22.1.2");
    assert_eq!(
        apkaudio_mib::schema::widget_for(&o.syntax, o.access),
        Widget::Toggle
    );
}

#[test]
fn port_speed_is_a_select_with_every_rate() {
    let m = parse::parse(MIB);
    let o = m.all_objects.iter().find(|o| o.name == "configPortSpeed").unwrap();
    assert_eq!(o.access, Access::ReadWrite);
    match &o.syntax {
        Syntax::Enum(v) => {
            let labels: Vec<&str> = v.iter().map(|(l, _)| l.as_str()).collect();
            assert!(labels.contains(&"auto"));
            assert!(labels.contains(&"rate1000M-Full"));
            assert_eq!(v.len(), 7);
        }
        other => panic!("expected enum, got {other:?}"),
    }
    assert_eq!(
        apkaudio_mib::schema::widget_for(&o.syntax, o.access),
        Widget::Select
    );
}

#[test]
fn the_config_port_table_is_a_grid_keyed_by_port() {
    let m = parse::parse(MIB);
    let t = m.tables.iter().find(|t| t.name == "configPortTable").unwrap();
    assert_eq!(t.index, vec!["configPort".to_string()]);
    let cols: Vec<&str> = t.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        cols,
        vec![
            "configPort",
            "configPortSpeed",
            "configPortOperStatus",
            "configPortFlowControl",
            "configPortFlowControlOper",
        ]
    );
}

#[test]
fn every_section_has_content_and_every_field_has_a_widget() {
    let sch = build(&parse::parse(MIB));
    assert!(!sch.sections.is_empty());
    for s in &sch.sections {
        assert!(
            !s.fields.is_empty() || !s.grids.is_empty(),
            "empty tab {}",
            s.title
        );
    }
    // the JSON serialises without panicking and is non-trivial
    let json = sch.to_json().to_pretty();
    assert!(json.len() > 2000);
    assert!(json.contains("\"widget\""));
}

/// ROAD-3518: the port count comes from the table the MIB itself documents as
/// the ports (its one index "correlates to ifIndex"), not from a column named
/// in some softapp's config, and counts rows, not leaves.
#[test]
fn the_port_table_is_the_one_indexed_by_ifindex_and_counts_rows() {
    use apkaudio_mib::schema::{port_rows, port_table};
    let sch = build(&parse::parse(MIB));
    let grid = port_table(&sch, None).unwrap().expect("the TEG-240WS MIB documents a port table");
    assert_eq!(grid.name, "configPortTable");
    assert_eq!(grid.oid, "1.3.6.1.4.1.28866.2.11.11.6");

    // A walk as the bench answered it (2026-11-04): five columns × 24 rows of
    // configPortEntry, plus rows of other tables that are not ports.
    let mut walked: Vec<String> = Vec::new();
    for col in 1..=5 {
        for port in 1..=24 {
            walked.push(format!("1.3.6.1.4.1.28866.2.11.11.6.1.{col}.{port}"));
        }
    }
    walked.push("1.3.6.1.4.1.28866.2.11.14.1.1.1.6".into()); // a trunk row
    walked.push("1.3.6.1.4.1.28866.2.11.11.13.0".into()); // a scalar
    walked.push("1.3.6.1.4.1.28866.2.11.11.60.1.1.1".into()); // text prefix, not arc prefix
    assert_eq!(port_rows(grid, walked.iter().map(String::as_str)), 24);

    // The index column not walked (not-accessible in an SMIv2 MIB): the other
    // columns still count the rows.
    let no_index: Vec<&str> = walked.iter().map(String::as_str).filter(|o| !o.starts_with("1.3.6.1.4.1.28866.2.11.11.6.1.1.")).collect();
    assert_eq!(port_rows(grid, no_index), 24);
    assert_eq!(port_rows(grid, std::iter::empty()), 0);
}

/// config.ini `port_table` names the table for a MIB that does not say; a
/// name the MIB lacks is refused, not guessed.
#[test]
fn a_named_port_table_wins_and_an_unknown_one_is_refused() {
    use apkaudio_mib::schema::port_table;
    let sch = build(&parse::parse(MIB));
    let named = port_table(&sch, Some("dot1pPortTable")).unwrap().unwrap();
    assert_eq!(named.name, "dot1pPortTable");
    let err = port_table(&sch, Some("ifTable")).unwrap_err();
    assert!(err.contains("ifTable"), "{err}");
}
