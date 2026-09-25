// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `mib-schema` — read a `.mib` and print the UI schema it implies.
//!
//! ```text
//!   mib-schema <file.mib>            # the UI-schema JSON a front-end renders
//!   mib-schema <file.mib> --outline  # one line per section, for eyeballing
//!   mib-schema <file.mib> --model    # the raw parsed objects/tables
//! ```
//!
//! It names no vendor: the device knowledge is entirely in the file argument.

use apkaudio_mib::{parse, schema};
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else {
        eprintln!("usage: mib-schema <file.mib> [--outline|--model|--json]");
        return ExitCode::from(2);
    };
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("mib-schema: cannot read {path}: {e}");
            return ExitCode::from(1);
        }
    };
    let mib = parse::parse(&src);
    let mode = args.iter().find(|a| a.starts_with("--")).map(|s| s.as_str());
    match mode {
        Some("--model") => {
            println!("module: {}", mib.module);
            println!("objects: {}", mib.all_objects.len());
            println!("tables:  {}", mib.tables.len());
            for t in &mib.tables {
                println!(
                    "  table {} [{}] index={:?} cols={}",
                    t.name,
                    t.oid,
                    t.index,
                    t.columns.len()
                );
            }
        }
        Some("--outline") => {
            print!("{}", schema::build(&mib).outline());
        }
        _ => {
            println!("{}", schema::build(&mib).to_json().to_pretty());
        }
    }
    ExitCode::SUCCESS
}
