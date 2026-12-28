<img src="docs/images/logo.png" alt="Waterlemon logo: a square watermelon with a face" width="200">

# Waterlemon

Waterlemon is an independent server engine for Minecraft: Java Edition 26.3, written from scratch in Rust. The goal is to reproduce vanilla mechanics faithfully and to offer its own plugin API, with plugins running in a WebAssembly sandbox.

> NOT AN OFFICIAL MINECRAFT PRODUCT. NOT APPROVED BY OR ASSOCIATED WITH MOJANG OR MICROSOFT.

## Status

The project is at an early stage. The server appears in the client's server list with its description and ping. Players can log in with a verified account, but **there is no world yet**, so they are disconnected with a message right after the login. [TASK.md](TASK.md) tracks the progress.

| Item | Value |
| --- | --- |
| Target version | Minecraft: Java Edition 26.3 |
| Protocol number | 777 |
| World data version (DataVersion) | 5023 |
| Supported client versions | 26.3, server list and login only |

[Data sources](docs/protocol/data-sources.md) explains where these numbers come from. [Handshake and Status](docs/protocol/handshake-and-status.md) describes what works and how it was verified.

Bedrock Edition and compatibility with Bukkit, Spigot, Paper, Fabric and Forge are out of scope for the first stages.

## Running

You need a current stable [Rust](https://rustup.rs/) and a C compiler, e.g. `build-essential` on Debian. In the repository directory, run:

```text
cargo run
```

The server loads `server.toml` from the current directory and listens on port 25565 until you press Ctrl+C. To see it in the game, start Minecraft 26.3 on the same computer and add a server with the address `localhost`.

`--config` selects another file and `--help` lists all options:

```text
cargo run -- --config other.toml
cargo run -- --help
```

The example [server.toml](server.toml) describes the settings and their defaults. An invalid configuration stops the startup: the message gives the line and the reason, and the exit code is 1.

## Documentation

- [Architecture](docs/architecture/overview.md)
- [Data sources for 26.3](docs/protocol/data-sources.md)
- [Handshake and Status](docs/protocol/handshake-and-status.md)
- [Login](docs/protocol/login.md)
- [NBT](docs/protocol/nbt.md)
- [Architecture decisions](docs/decisions/README.md)
- [Roadmap](TASK.md)
- [Working rules for this repository](CLAUDE.md)

## License

The code is available under the [GNU GPL version 3](LICENSE) (`GPL-3.0-only`). [ADR 0003](docs/decisions/0003-license.md) gives the reasons and the consequences for plugins.

The license does not cover Mojang files. The repository contains none of them. The tables in `crates/data` hold only names and numbers generated from the official server, see [ADR 0004](docs/decisions/0004-registry-data.md).
