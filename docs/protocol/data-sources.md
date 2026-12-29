# Data sources for Minecraft: Java Edition 26.3

As of 2026-12-28. The rule: if something is not in the sources below, we do not guess.

## Confirmed version

The values come from `version.json` in the official `server.jar`:

| Field | Value |
| --- | --- |
| Version | 26.3, stable release of 2026-09-15 |
| Protocol number | 777 |
| DataVersion (`world_version`) | 5023 |
| Data pack version | 121.0 |
| Resource pack version | 97.1 |
| Required Java | 25 |

mcmeta gives the same values, except for the Java version. minecraft.wiki also confirms protocol number 777.

## Primary source: Mojang

| File | SHA-1 |
| --- | --- |
| [26.3 metadata](https://piston-meta.mojang.com/v1/packages/bf32ea63c2916b974ab4eaa7af9b7b5a333b6448/26.3.json) | `bf32ea63c2916b974ab4eaa7af9b7b5a333b6448` |
| [server.jar](https://piston-data.mojang.com/v1/objects/33680f5f2ac32864d6d7cf5e56a705fdb3e05f4c/server.jar) | `33680f5f2ac32864d6d7cf5e56a705fdb3e05f4c` |

The metadata address comes from the [version manifest](https://piston-meta.mojang.com/mc/game/version_manifest_v2.json).

### Where to look

| Data | Source |
| --- | --- |
| Packet IDs | `reports/packets.json` |
| Registries and their IDs | `reports/registries.json` |
| Registries that a server sends to clients | the list `RegistryDataLoader.SYNCHRONIZED_REGISTRIES` in `server-26.3.jar`; the entries are the files in `data/minecraft/<registry>`, sorted by name |
| Blocks and block states | `reports/blocks.json` |
| Tags | `data/minecraft/tags/<registry>` in the output of the generator |
| Shapes, light and hardness of blocks, what they need or cannot have next to them and what fences connect to | the official classes, asked by our `Facts.java` |
| Which block state an item places | the same program: it places every item in 384 situations, next to the clicked block and instead of it, for all sides of that block and all directions in which a player can look |
| Drops of blocks | `data/minecraft/loot_table/blocks/` in the output of the generator |
| List of data component types | `reports/registries.json`, registry `minecraft:data_component_type` |
| Default item components, e.g. the stack size, tools and armor | `reports/minecraft/components/item/` |
| Biome parameters | `reports/biome_parameters/` |
| Parameters of the world generator | `data/minecraft/worldgen/` in the output of the generator |
| How the world generator works | `net.minecraft.world.level.levelgen` classes in `server-26.3.jar`, see [ADR 0005](../decisions/0005-world-generation.md) |
| Commands | `reports/commands.json` |
| Packet field layouts and codec types | `net.minecraft.network` classes in `server-26.3.jar` |
| NBT | `net.minecraft.nbt` classes in `server-26.3.jar`, described in [NBT](nbt.md) |
| World formats | game classes in `server-26.3.jar`, explanations on the wiki |

The reports **do not contain** packet field layouts. `server-26.3.jar` is inside `server.jar` and its classes are not obfuscated, so field names and types can be read with `javap` from a JDK. We use them only to establish facts: field order, types and limits. We do not copy code.

### Regenerating the registry data

[ADR 0004](../decisions/0004-registry-data.md) explains why `crates/data/src/generated` is committed. Regenerate it only after a change of the generator or of the target version:

1. Install Java 25. `java -version` must show it.
2. Download `server.jar` from the table above to `mojang-data/26.3/`. Git ignores this directory.
3. Run `cargo run -p waterlemon-data-generator -- mojang-data/26.3/server.jar`. It takes about a minute.

The command verifies the checksum, runs the official data generator next to the JAR and writes the tables. It also runs `crates/data-generator/java/Facts.java` with the official classes, because the reports do not contain the physical properties of blocks. That needs a JDK, not only a Java runtime. The reports stay in `mojang-data/26.3/generated/reports`. Every run produces the same files:

| Report | Size (B) | SHA-256 |
| --- | ---: | --- |
| `blocks.json` | 7330564 | `7a0de8aaf7b04d00c40b8ffdc4cfe75184cff2e821d336a020573201867105a4` |
| `commands.json` | 583592 | `776c67b0209b88fabc20cd609d9e9967e147194f1f6dc165daaf2972fa1eae6e` |
| `datapack.json` | 17505 | `21f23da5827efdcf318e6e9a3b88f842635875758b3f03e6f359a3b1f99d9247` |
| `json-rpc-api-schema.json` | 36577 | `b19efd5a84dc8709c3b067e63567350f6f129c2c1f7c0c335469d40c28cd1f6e` |
| `packets.json` | 19023 | `2f0486311f18b7d3ec232028f3bff82c657d2f0240d2d65a3df40408db926886` |
| `registries.json` | 536272 | `51f62d56f8bd0e9134ee88dd9226b64e9e56cf6a32377540d44291bf47ecdac6` |

### Number of packets

| State | Clientbound | Serverbound |
| --- | ---: | ---: |
| `handshake` | 0 | 1 |
| `status` | 2 | 2 |
| `login` | 6 | 5 |
| `configuration` | 21 | 10 |
| `play` | 144 | 69 |

260 packets in total. The reports also contain 95 registries, 1286 blocks, 35723 block states, 1658 items, 161 entity types and 122 data component types.

## Secondary sources

The links point to specific revisions, because the wiki changes with new game versions.

| Topic | Revision |
| --- | --- |
| Packets | [3944637](https://minecraft.wiki/w/Java_Edition_protocol/Packets?oldid=3944637) |
| Protocol data types | [3961035](https://minecraft.wiki/w/Java_Edition_protocol/Data_types?oldid=3961035) |
| Registries in the protocol | [3953811](https://minecraft.wiki/w/Java_Edition_protocol/Registries?oldid=3953811) |
| Slot and item components | [3763756](https://minecraft.wiki/w/Java_Edition_protocol/Slot_data?oldid=3763756) |
| Encryption | [3932431](https://minecraft.wiki/w/Java_Edition_protocol/Encryption?oldid=3932431) |
| Chunk in the protocol | [3939300](https://minecraft.wiki/w/Java_Edition_protocol/Chunk_format?oldid=3939300) |
| Data components | [3963055](https://minecraft.wiki/w/Data_component_format?oldid=3963055) |
| NBT | [3918287](https://minecraft.wiki/w/NBT_format?oldid=3918287) |
| Region files | [3928243](https://minecraft.wiki/w/Region_file_format?oldid=3928243) |
| Chunk on disk | [3951224](https://minecraft.wiki/w/Chunk_format?oldid=3951224) |
| World save structure | [3935321](https://minecraft.wiki/w/Java_Edition_level_format?oldid=3935321) |

[mcmeta 26.3](https://github.com/misode/mcmeta/tree/26.3-summary) is data processed from the official files, used to cross-check the version.

### Cross-check result

The packet order on the wiki (revision 3944637) was compared with `packets.json`: **260 of 260** IDs match, in all states and directions.

The packet page explicitly covers 26.3. The other pages were not compared with the game classes, and some were edited after the release of 26.4, so they may describe a newer version. Before implementing any format, check it in the 26.3 classes.

### Check of the generated tables

A separate program compared `crates/data` with the official data, entry by entry:

- All 7053 entries of the 95 built-in registries have the IDs from `registries.json`.
- All 35,723 block states have the IDs, properties and defaults from `blocks.json`.
- The 432 entries of the 32 synchronized registries have the same order as in the data that the official `RegistrySynchronization` class prepares for clients.
- The 773 tags of 15 registries have the same entries in the same order as in the data that the official `TagNetworkSerialization` class prepares for clients.

## Legal rules

- The [EULA](https://www.minecraft.net/en-us/eula) forbids distributing Mojang files without permission. We do not commit JAR files, decompiled code or raw reports.
- The content of minecraft.wiki is licensed under CC BY-NC-SA 3.0. We link to it and do not copy its text or tables.
