# Architecture

This document describes the target architecture. **So far `events`, `plugin-api` and `plugin-runtime` do not exist.** Every further crate is created in the stage that needs it, as planned in [TASK.md](../../TASK.md).

## Crates

The `config` crate lives in `crates/config` and its package is called `waterlemon-config`. The others are named the same way.

| Crate | Responsibility |
| --- | --- |
| `server` | the `waterlemon` binary, startup and module composition |
| `config` | loading and validating the configuration |
| `common` | shared types: the target game version, player profiles, positions and vectors |
| `protocol` | framing, codec, packet types, protocol states |
| `networking` | connections, sessions, packet routing |
| `auth` | login and session verification |
| `data` | registries and data of a specific Minecraft version |
| `data-generator` | development tool that writes the tables in `data` |
| `nbt` | NBT parser and serializer |
| `world` | chunks, regions, world generation and storage |
| `gameplay` | players, entities, tick, mechanics |
| `commands` | command dispatcher and arguments |
| `permissions` | roles, permissions and bans, and the file that keeps them |
| `events` | events and event bus |
| `plugin-api` | public types for plugins |
| `plugin-runtime` | plugin lifecycle, sandbox, host functions |

## Dependency rules

- `server` is the composition layer: it may depend on everything, and nothing depends on it.
- `common` does not depend on any other crate of the project.
- `protocol` contains no game logic, and `world` knows nothing about the TCP layer.
- `plugin-api` does not expose private server structures.
- Cycles between crates are not allowed.

## The path of a packet

```text
TCP → decryption → framing → decompression → codec → session → bounded channel → game tick
```

Every arrow is a boundary where data can be rejected. An error ends the connection of that client, not the server process. Responses travel the same path in reverse.

Encryption and compression start during the [login](../protocol/login.md).

### Protocol states

The official report for 26.3 lists five states: `handshake`, `status`, `login`, `configuration` and `play`. A packet ID only has a meaning together with a state and a direction, so the types in `protocol` must account for all three.

## Concurrency

| Work | Where it runs |
| --- | --- |
| Sockets, sessions, timeouts | Tokio |
| Everything that happens in the world | the game thread, which owns the world and the players |
| Reading, lighting and saving chunks | up to four threads of the [world](world.md#threads) |
| Creating new chunks | up to eight threads of the [world](world.md#threads), half as many as the processor has |
| Encoding and compressing chunks for clients | the pool for blocking work of Tokio |
| Reading the console | a thread that only passes the lines on |

The game thread runs 20 ticks per second. It never waits for the network or the disk. Modules communicate through bounded channels:

| Channel | When it is full |
| --- | --- |
| packets of a player → game, 256 | the server stops reading from this player |
| ticks of the game → player, 600 | the player reads too slowly and is disconnected |
| lines of the console → game, 16 | the console is read later |
| game → threads of the world, 1024 each | the game tries again in the next tick |
| threads of the world → threads that create chunks, 1024 | the game asks for the chunk again later |
| loaded chunks → game, 256 | the threads of the world wait |

Commands run in the game thread, so they never see a half finished tick. `/stop` closes the channel through which players join. The server notices that and stops like after Ctrl+C.

When the server stops, the players are disconnected first, then the game saves the world, then the process ends. The world is also saved if a tick panics.

## Trust boundaries

- **The client** is untrusted. Lengths, ranges, UTF-8, enums and indices are checked before allocation and use. The server decides about position, inventory and permissions.
- **A plugin** is untrusted. It only gets the host functions it was granted, with memory and time limits.
- **The configuration and world files** may be corrupted. Errors must be readable and must never lead to silently overwriting data.

## Version data

`common` holds the name and protocol number of the target version, because many crates need them. Registries and blocks are in `data`. Its tables are generated from the official server and separate from handwritten code, see [ADR 0004](../decisions/0004-registry-data.md) and [Data sources](../protocol/data-sources.md).
