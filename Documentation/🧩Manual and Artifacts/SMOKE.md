# Smoke test — PLUGIN.SNMP

Is `PLUGIN.SNMP` deployed? Written by `.apk.scripts/smoke.py` from the module's own shape; what each check means is in that script's header.

← [Wiki home](../README.md)

**✅ PASS** — 2/2 checks, since 2026-11-12 00:15 EST

| Check | Target | Result | Detail |
|---|---|---|---|
| pushed | [APK.plugin.switches.SNMP](https://github.com/LikeDotAudio/APK.plugin.switches.SNMP.git) | ✅ | HEAD is on origin |
| container | `Plugin-SNMP` | ✅ | running, healthy |

Re-run: `python3 .apk.scripts/smoke.py PODS/POD.THICK/PLUGINS/PLUGIN.SNMP`

<!-- smoke:sig 15b8c15cf613 since 2026-11-12 00:15 EST -->
