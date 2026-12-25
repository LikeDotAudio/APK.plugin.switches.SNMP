# The character of PLUGIN.SNMP

← [Philosophy](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

## What it cares about

It cares that the MIB is the one source of truth, and that no write is without a record.

## Its voice

"THE MIB IS THE SOURCE OF TRUTH, AND THIS CRATE KNOWS NOTHING ELSE" (`SRC/src/lib.rs:5`). The config file argues with the reader, key by key: a community "is a password" and the file is published (`config.ini`).

## Odd choices, and the scars behind them

- **The switch is its MAC, not its address.** A new DHCP lease moved the address on 2026-10-31, and the old address was another host (`config.ini`, `switch_host`).
- **The address is only a hint.** It is believed only when the box there names the MAC (`src/locate.rs`).
- **The page was deleted.** The plugin once served its own web page. One switch UI remains, the softapp (PLAN-3416.01, README.md).
- **The bus cannot write.** An owner decision removed the `…/set` bus path: a write goes through HTTP after a person sees the difference.
- **Failing to log is a refusal.** A write without a record is not allowed (`SRC/src/write.rs:151`).

*Part of APK.audio. MIT Licence.*
