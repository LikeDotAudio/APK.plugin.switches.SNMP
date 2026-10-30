# PLUGIN.SNMP delivery

← [Publishing](INDEX.md) · [Repo README](../../README.md)

## Built

Its own image, not the shared plugin image: `Docker/Dockerfile` → `switch-gui:local` (build context
is the repo root, `COPY SRC/`). Own workspace and own `Cargo.lock`, zero dependencies:

```sh
docker compose -f PODS/POD.THICK/PLUGINS/PLUGIN.SNMP/Docker/docker-compose.yml build
```

The repo is `LikeDotAudio/APK.plugin.switches.SNMP` (private), a submodule of APK.audio at
`PODS/POD.THICK/PLUGINS/PLUGIN.SNMP`. Its history was carried over from the superproject under
every name the folder has had: `PODS/POD:THICK/LIBRARY/lib:MIB` (2026-09-25),
`PODS/POD:THICK/plugin/plugin:SNMP`, `PODS/POD:THICK/plugin/PLUGIN:SNMP`, and today's path.

## Tested

`cd SRC && cargo test` — 29 tests, offline. CI: `.github/workflows/ci.yml` calls the SDK's
reusable `plugin-ci.yml` (cargo test, clippy report, `incoming/api` shape, `docker compose config`)
on every push and pull request. Outside the monorepo `the_document_keeps_the_runners_keys` skips its
comparison (the runner's `api.rs` is not there) and says so.

## Shipped

`x-apk-plugin: true`: `DISCOVERY.Engine/Docker/docker-compose.yml` includes it, and `Plugin-SNMP`
starts on nodes whose roles include `switches`. DockTor's
`PODS/POD.manager/MANAGER.Docktor/K8/up-stack.sh` rebuilds it. Live at
`https://apk.local/plugins/snmp/api/` through Portal-Gateway; documents land on the broker.

## Not automated

* No registry: the image is built on each node.
* No live-switch test; GET/WALK/SET against a real TEG-240WS was proven by hand.
