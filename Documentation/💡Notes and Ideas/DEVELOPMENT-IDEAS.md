# Development ideas in PLUGIN.SNMP

← [Notes and Ideas](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

These are directions that the code and its history show. This page holds no to-do list. Roadmap items live only in the monorepo `roadmap.htm`.

## Any switch from its MIB

The mapping is mechanical: group to tab, table to grid, enum to select. No code names a vendor. The TEG-240WS is only the first fixture.

## The API before the client

The gateway is separate from the UI, so another tool can drive the same schema. ROAD-3518 added the port table and the port count.

## One OID grammar

OIDs come from LIB.SNMP, so this plugin and the other SNMP code parse them in one way.

*Part of APK.audio. MIT Licence.*
