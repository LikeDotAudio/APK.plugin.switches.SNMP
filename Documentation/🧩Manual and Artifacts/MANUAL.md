# PLUGIN.SNMP operator manual

← [Manual and Artifacts](INDEX.md) · [Wiki home](../README.md) · [Repo README](../../README.md)

This manual is in ASD-STE100 Simplified Technical English.

## Purpose

This plugin configures a network switch with SNMP. It reads the MIB of the switch and makes the screen schema. The `NETWORK.Switch` softapp is the only screen.

## Before you start

- The broker must run on the node.
- Enable SNMP v2c on the switch.
- Know the base MAC address of the switch.
- Set the read community `SNMP_RO` and the write community `SNMP_RW` (compose: `APK_SNMP_RO`, `APK_SNMP_RW`).

CAUTION: The factory communities are `public` and `private`. Change them on the switch.

## Start the plugin

1. Set `switch_mac` in `config.ini`, or give a new file in `APK_PLUGIN_CONFIG`.
2. Open a terminal in the APK.audio monorepo.
3. Start the container:

```sh
docker compose -f 'PODS/POD.THICK/PLUGINS/PLUGIN.SNMP/Docker/docker-compose.yml' up -d --build
```

4. Open the `NETWORK.Switch` softapp and select the **MIB (SNMP)** tab.

## Screen description

The plugin serves no page. The softapp draws tabs, fields and grids from the schema.

![HTTP routes that the gateway declares](../%F0%9F%93%B8Shots/routes.png)

The picture shows the routes in the source of the gateway.

## Change a setting

WARNING: A write changes a real switch. A wrong VLAN or port setting can cut your own connection.

1. Edit the field in the softapp.
2. Read the difference that the softapp shows.
3. Confirm the change.
4. Read the new value on the screen.
5. Read `GET /plugins/snmp/api/pushlog` to see the record.

## Troubleshooting

| Problem | Cause | Action |
|---|---|---|
| The switch is not found | No discovery record has its MAC, and the hint is old | Run the `ping` plugin, or correct `switch_host` |
| A write is refused with 503 | The push log cannot be opened | Check the `snmp-state` volume |
| A write is refused | The MIB does not make the object writable | Use a writable object |
| A walk is empty | The community is wrong, or SNMP is off | Check the switch settings |
| A port picker is read only | `PortList` has no write widget | Use the web page of the switch |

## Limits

- The plugin uses the `net-snmp` programs and `GETNEXT`, not `GETBULK`.
- The plugin has no authentication of its own. The gateway on the compose network fronts it.
- One MIB file makes one schema at start.

*Part of APK.audio. MIT Licence.*
