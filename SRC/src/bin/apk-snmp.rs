// Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
// MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.
//! `apk-snmp` — the MIB-driven switch engine as its own container.
//!
//! Two agents on the runner's watchdog: the bridge (walks the switch, publishes
//! every parameter retained under the switch's identity, reports presence) and
//! the gateway (the JSON API Portal-Gateway fronts at /plugins/snmp/api/).
//! Either returning or panicking restarts the container. The runner connects
//! with a last will, publishes config.ini and `incoming/api` retained, answers
//! `outgoing/selftest_run` through `self_test::self_test_json`, keeps the
//! health file and stops cleanly on SIGTERM.

apk_plugin_runner::main!(token = "snmp", lib = apkaudio_mib, run = [run_bridge_agent, run_http_agent]);
