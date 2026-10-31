# 🛣 Improvements — PLUGIN.SNMP (from the 2026-10-30 architecture audit)

What this repo should change to meet the standard, most valuable first. Source: [🔍Audits/ARCHITECTURE-AUDIT.md](../%F0%9F%94%8DAudits/ARCHITECTURE-AUDIT.md).
← [Roadmap](INDEX.md)

| # | Improvement | Category | Effort (S/M/L) | Evidence |
|---|---|---|---|---|
| 1 | Import `apkaudio_snmp::Oid` in `schema.rs` (git dependency) — **Needs owner: push LIB.SNMP** (its standalone conversion 6867182 is committed but not pushed; a git dependency cannot resolve until it is). Then, in one change, add `apkaudio-snmp = { git = "https://github.com/LikeDotAudio/APK.plugin.protocol.SNMP", rev = <pushed> }` here and the engine `[patch."https://github.com/LikeDotAudio/APK.plugin.protocol.SNMP"] apkaudio-snmp = { path = "members/LIB.SNMP" }` (W02 reply); the arc rules and vectors are already in place. | Duplication Control | S | `src/schema.rs` `arcs`/`starts_with`/`is_child_of`/`oid_key` |

Everything else from the audit is delivered — see [🌍Publishing/DELIVERY.md](../%F0%9F%8C%8DPublishing/DELIVERY.md).
