# Part of the APK.audio project — http://APK.audio — made by Anthony Kuzub
# MIT Licence. Free, for everyone, for ever. Full text in LICENSE at the root.

# switch-gui — the MIB-driven switch engine (schema + live SNMP gateway + API),
# in one container. It serves no page: the UI is the NETWORK.Switch softapp,
# which reaches this API at /plugins/snmp/ through the Traffic-Router.
#
# TWO STAGES. The build stage compiles the zero-dependency `apkaudio-mib` crate
# (so no registry fetch, no network) into the `switch-gui` binary; the runtime carries
# no web assets. The runtime stage is debian-slim plus net-snmp — the one
# thing the binary shells out to for live GET/WALK/SET — and a MIB to build the
# UI from. Swap that MIB (or override MIB_FILE) and the same image fronts a
# different switch: nothing here is TRENDnet-specific.

# ---- build ----------------------------------------------------------------
FROM rust:1.94-bookworm AS build
WORKDIR /src
# COPY the real crate directory (SRC/), a real path — see the repo's note on
# Docker build paths vs symlinks.
COPY SRC/ ./
RUN cargo build --release --bin switch-gui

# ---- runtime --------------------------------------------------------------
FROM debian:bookworm-slim
# net-snmp gives snmpget / snmpwalk / snmpset, which snmp.rs drives.
RUN apt-get update \
 && apt-get install -y --no-install-recommends snmp \
 && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/switch-gui /usr/local/bin/switch-gui
# A MIB to build the UI from. This one is the TEG-240WS C1/C2 fixture; override
# MIB_FILE (and mount another .mib) to front a different switch.
COPY SRC/tests/fixtures/TEG-240WS-MIB-v1.00.mib /app/mib/TEG-240WS-MIB-v1.00.mib
ENV MIB_FILE=/app/mib/TEG-240WS-MIB-v1.00.mib \
    PUSHLOG_FILE=/var/lib/apkaudio/snmp/pushlog.jsonl \
    BIND=0.0.0.0:8140 \
    SNMP_RO=public \
    SNMP_RW=private
EXPOSE 8140
ENTRYPOINT ["switch-gui"]
