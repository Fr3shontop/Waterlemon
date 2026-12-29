<img src="docs/images/logo.png" alt="Waterlemon logo: a square watermelon with a face" width="200">

# Waterlemon

Waterlemon is an independent server engine for Minecraft: Java Edition 26.3, written from scratch in Rust. The goal is to reproduce vanilla mechanics faithfully and to offer its own plugin API, with plugins running in a WebAssembly sandbox.

> NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.

## Status

The project is at an early stage. Players can join with the official client and explore a world with the land, caves and plants of vanilla, but without structures. They see each other, break and place blocks, use their inventory, chat, fight, die and start again. Administrators have commands, roles and bans. The world and the players are saved in the format of vanilla. **Most of vanilla is still missing**, e.g. creatures, crafting, containers, flowing water and redstone. [Game mechanics](docs/architecture/gameplay.md) has the full list. [TASK.md](TASK.md) tracks the progress.

| Item | Value |
| --- | --- |
| Target version | Minecraft: Java Edition 26.3 |
| Protocol number | 777 |
| World data version (DataVersion) | 5023 |
| Supported client versions | 26.3 |

[Data sources](docs/protocol/data-sources.md) explains where these numbers come from. [Configuration and Play](docs/protocol/configuration-and-play.md) and [The world](docs/architecture/world.md) describe what works and how it was verified.

Bedrock Edition and compatibility with Bukkit, Spigot, Paper, Fabric and Forge are out of scope for the first stages.

## Running

You need a current stable [Rust](https://rustup.rs/) and a C compiler, e.g. `build-essential` on Debian. In the repository directory, run:

```text
cargo run
```

The server listens on port 25565 until you type `stop` or press Ctrl+C. Then it saves the world and stops. Type `op NAME` to make a player an administrator, see [Commands and roles](docs/administration/commands-and-roles.md). To see it in the game, start Minecraft 26.3 on the same computer and add a server with the address `localhost`.

### Configuration

The first start creates `server.toml` in the current directory. The file is the same on Windows and Linux and describes every setting:

| Setting | Default | Meaning |
| --- | --- | --- |
| `network.address` | `"0.0.0.0:25565"` | where players connect to |
| `network.online_mode` | `true` | whether Mojang must confirm the account of every player |
| `players.max` | `100` | how many players can play at the same time |
| `players.view_distance` | `10` | how far players see, in chunks |
| `players.game_mode` | `"survival"` | what new players can do: `"survival"`, `"creative"`, `"adventure"` or `"spectator"` |
| `roles` | `default`, `moderator` and `admin` | what players may do, see [Commands and roles](docs/administration/commands-and-roles.md#roles) |
| `world.directory` | `"world"` | where the world is saved |
| `world.generator` | `"terrain"` | how a new world looks: `"terrain"` or `"flat"` |
| `world.seed` | `""` | a number or text for the terrain of a new world, empty for a random one |
| `status.motd` | `"A Waterlemon server"` | the text in the server list |
| `logging.level` | `"info"` | how much to log |

Restart the server after a change. An invalid file stops the start: the message gives the line and the reason, and the exit code is 1.

`--config` selects another file, which must exist, and `--help` lists all options:

```text
cargo run -- --config other.toml
cargo run -- --help
```

## Documentation

- [Commands and roles for administrators](docs/administration/commands-and-roles.md)
- [Architecture](docs/architecture/overview.md)
- [The world: files, light and terrain](docs/architecture/world.md)
- [Game mechanics and what is missing](docs/architecture/gameplay.md)
- [Data sources for 26.3](docs/protocol/data-sources.md)
- [Handshake and Status](docs/protocol/handshake-and-status.md)
- [Login](docs/protocol/login.md)
- [Configuration and Play](docs/protocol/configuration-and-play.md)
- [NBT](docs/protocol/nbt.md)
- [Architecture decisions](docs/decisions/README.md)
- [Roadmap](TASK.md)
- [Working rules for this repository](CLAUDE.md)

## License

The code is available under the [GNU GPL version 3](LICENSE) (`GPL-3.0-only`). [ADR 0003](docs/decisions/0003-license.md) gives the reasons and the consequences for plugins.

The license does not cover Mojang files. The repository contains none of them. The tables in `crates/data` hold only names and numbers generated from the official server, see [ADR 0004](docs/decisions/0004-registry-data.md).
