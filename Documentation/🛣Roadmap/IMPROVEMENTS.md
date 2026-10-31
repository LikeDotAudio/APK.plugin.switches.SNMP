# 🛣 Improvements — PLUGIN.SNMP (from the 2026-10-30 architecture audit)

What this repo should change to meet the standard, most valuable first. Source: [🔍Audits/ARCHITECTURE-AUDIT.md](../%F0%9F%94%8DAudits/ARCHITECTURE-AUDIT.md).
← [Roadmap](INDEX.md)

| # | Improvement | Category | Effort (S/M/L) | Evidence |
|---|---|---|---|---|
| 1 | Import `apkaudio_snmp::Oid` in `schema.rs` (git dependency) — **Waiting on foundation W03 LIB.SNMP push**; the arc rules and vectors are already in place. | Duplication Control | S | `src/schema.rs` `arcs`/`starts_with`/`is_child_of`/`oid_key` |
| 2 | Engine membership (`members/PLUGIN.SNMP`, Dockerfile net-snmp + MIB) — **Waiting on DISCOVERY.Engine (W02, landing now)**. | Coupling & Cohesion | S | `DISCOVERY.Engine/SRC/Cargo.toml` |

Everything else from the audit is delivered — see [🌍Publishing/DELIVERY.md](../%F0%9F%8C%8DPublishing/DELIVERY.md).
