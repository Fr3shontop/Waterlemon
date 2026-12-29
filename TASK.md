# TASK.md — Roadmap of the Rust Minecraft server engine

> Goal: an independent Minecraft: Java Edition 26.3 server written in Rust, with its own plugin API.
>
> Rule: a checkbox may be ticked only after the acceptance criteria are met and the tests pass. Do not mark a whole stage as complete while some of its tasks are still open.

## Project status

- **Name:** Waterlemon, binary `waterlemon`
- **License:** GPL-3.0-only
- **Language:** stable Rust
- **Target version:** Minecraft Java Edition 26.3 (protocol 777)
- **First goal:** a Java Edition server that responds to a vanilla client
- **Plugins:** own API, eventually WASM + a Rust SDK
- **Out of the initial scope:** Bedrock, Bukkit/Paper/Spigot/Fabric/Forge compatibility

---

## Stage 0 — Brief, sources and foundations

- [x] Decide on the project name and the binary name.
- [x] Confirm the exact Minecraft Java Edition 26.3 version and its protocol number.
- [x] Gather reliable data sources for 26.3: packet IDs, registries, codec types, data components and data formats.
- [x] Create `README.md` describing the goal, the status and how to run the server.
- [x] Create `docs/architecture/overview.md`.
- [x] Create `docs/decisions/` and record important architecture decisions there (ADR).
- [x] Choose the project license after analyzing the dependencies and the planned plugin model.
- [x] Add `.gitignore`, basic editor settings and CI.

**Acceptance:** the repository has a project description, a confirmed target version and data sources. The protocol number is not guessed.

## Stage 1 — Workspace and startup

- [x] Create the Cargo workspace.
- [x] Add a minimal `server` crate with a binary.
- [x] Add a `config` crate with TOML configuration.
- [x] Add a `common` crate for shared types.
- [x] Support `--help`, `--version` and a configuration file path.
- [x] Add logging through `tracing`.
- [x] Prepare an example `server.toml`.
- [x] Add configuration validation and readable error messages.
- [x] Add CI: formatting, Clippy and tests.

**Acceptance:** `cargo run` starts the server, loads the configuration, writes a startup log and exits with a readable error when the configuration is invalid.

## Stage 2 — Protocol and networking: Status/Ping

- [x] Create the `protocol` crate.
- [x] Create the `networking` crate.
- [x] Implement a safe VarInt reader/writer.
- [x] Implement TCP packet framing.
- [x] Implement the basic protocol types required by handshake/status.
- [x] Implement the Handshake parser.
- [x] Implement the transition to the Status state.
- [x] Implement the Status response with the server JSON.
- [x] Implement Ping/Pong.
- [x] Add packet size limits, timeouts and disconnect handling.
- [x] Add tests for truncated and malformed packets.
- [x] Verify the behavior with a Minecraft client or an independent protocol tester.

**Acceptance:** a client/server list can fetch the status and ping; malformed packets cause neither a panic nor uncontrolled memory use.

## Stage 3 — Login and player sessions

- [x] Complete the protocol state machine according to 26.3.
- [x] Implement the required Login packets.
- [x] Implement encryption and compression, if the 26.3 login path requires them.
- [x] Implement online session verification according to the official flow.
- [x] Define the `PlayerSession` type.
- [x] Add a connection limit per client address and login timeouts. A limit of 256 connections in total exists since Stage 2.
- [x] Handle both clean and faulty disconnects.
- [x] Do not log tokens, the shared secret or credentials.
- [x] Add tests for states and invalid packet sequences.

**Acceptance:** a vanilla client completes the full handshake and login up to the 26.3 entry point of Play/Configuration. No claim of full gameplay while it does not exist yet.

## Stage 4 — Version data and NBT

- [x] Decide in an ADR how registry data reaches the code without committing Mojang files (ADR 0002).
- [x] Create the `data` crate.
- [x] Create the `nbt` crate.
- [x] Implement a parser and serializer for NBT types.
- [x] Add limits for the depth, string length, lists and size of NBT data.
- [x] Add round-trip tests for NBT.
- [x] Prepare a registry generation pipeline for 26.3.
- [x] Separate generated data from handwritten code.
- [x] Document the origin and version of the data.
- [x] Validate the uniqueness and consistency of the registries.

**Acceptance:** NBT passes tests with valid and invalid data; the registries match the confirmed version 26.3.

## Stage 5 — Minimal world and player join

- [x] Complete the Configuration state: known packs, registries and tags.
- [x] Create the `world` crate.
- [x] Design the `BlockPos`, `ChunkPos`, `Chunk`, `BlockState` and `Dimension` types.
- [x] Implement a minimal test world.
- [x] Implement sending the world and chunk packets required by 26.3.
- [x] Implement player spawning.
- [x] Implement position synchronization and basic movement.
- [x] Implement basic world time handling.
- [x] Add safe player disconnection.
- [x] Disconnect the older session when the same player logs in again.
- [x] Verify joining with a vanilla client.

**Acceptance:** a player can join the server and see a minimal world without protocol errors. Do not claim terrain generation if the world is only a test world.

## Stage 6 — World saving and chunk generation

- [x] Implement the Anvil region format as required by the version.
- [x] Implement reading and writing chunks.
- [x] Add safe atomic writes or an equivalent data protection mechanism.
- [x] Implement a basic terrain generator.
- [x] Implement chunk loading and unloading.
- [x] Add bounded queues for generation and saving.
- [x] Move expensive computation out of the critical Tokio path.
- [x] Add tests for restarts and data durability.
- [x] Add tests for corrupted region files.

**Acceptance:** the world saves and loads after a restart; corrupted data is handled without a panic and without silently overwriting the whole world.

## Stage 7 — Tick loop and game mechanics

- [x] Design a controlled tick loop.
- [x] Add tick time and delay metrics.
- [x] Implement basic block updates.
- [x] Implement player interactions with blocks.
- [x] Implement basic entities.
- [x] Implement basic movement and collision mechanics.
- [x] Implement the inventory and slot synchronization.
- [x] Implement chat.
- [x] Implement basic damage and death.
- [x] Add regression tests for the mechanics.

**Acceptance:** every completed mechanic has tests and is verified in the client. Do not call the whole game vanilla-compatible while mechanics are missing.

## Stage 8 — Commands and permissions

- [x] Create the `commands` crate.
- [x] Create the `permissions` crate.
- [x] Implement a command dispatcher.
- [x] Implement arguments and validation.
- [x] Add basic administration commands.
- [x] Add a permission system.
- [x] Add tab completion according to the protocol.
- [x] Prepare tests for commands and access control.

**Acceptance:** commands work from the console and/or the client within their scope, and missing permissions are enforced on the server side.

## Stage 8a — World generation like vanilla

- [x] Decide in an ADR where the parameters of the generator come from and what may be in the repository (ADR 0002).
- [x] Implement the random number generators and the noises of 26.3.
- [x] Generate the shape of the terrain with its water and lava.
- [x] Generate the biomes and send them to clients.
- [x] Generate the surface: grass, sand, snow and the other top layers.
- [x] Generate caves and canyons.
- [x] Generate ores, trees, plants and the other decorations.
- [x] Decide what is possible for structures such as villages, whose templates belong to Mojang.
- [x] Compare generated chunks with those of the official generator in tests.
- [x] Measure the time that a chunk takes and keep it out of the tick.

**Acceptance:** with the same seed, the recorded chunks have the same blocks and biomes as those of the official 26.3 generator. Every difference, for example a missing structure, is documented.

## Stage 9 — Event bus and plugin API

- [ ] Decide in an ADR on the license of the SDK and the WIT contract, and on a possible GPL exception for plugins (ADR 0003).
- [ ] Create the `events` crate.
- [ ] Define typed server events.
- [ ] Specify which events can be cancelled.
- [ ] Define stable boundaries of the plugin API.
- [ ] Create the `plugin-api` crate.
- [ ] Design API versioning and a compatibility policy.
- [ ] Define plugin permissions.
- [ ] Add API documentation.
- [ ] Add an example plugin that shows an event and a command.

**Acceptance:** an example plugin can register a command and handle an event through the public API, without access to private server structures.

## Stage 10 — WASM Plugin Runtime

- [ ] Create the `plugin-runtime` crate.
- [ ] Choose and pin a compatible Wasmtime version.
- [ ] Define the WIT interface.
- [ ] Implement plugin discovery and the manifest.
- [ ] Implement load/enable/disable/unload.
- [ ] Implement the sandbox and explicit host functions.
- [ ] Add memory and execution time limits.
- [ ] Add error handling and plugin failure isolation.
- [ ] Add API version checks.
- [ ] Add an example WASM plugin.
- [ ] Add tests for malicious, faulty and incompatible plugins.

**Acceptance:** a WASM plugin can work through the documented API; it can neither access host functions it was not granted nor block the server without a limit.

## Stage 11 — SDK and developer experience

- [ ] Prepare an SDK crate for Rust plugins.
- [ ] Prepare a template for a new plugin.
- [ ] Prepare examples: a command, an event, configuration, a player message.
- [ ] Prepare documentation on building a plugin.
- [ ] Prepare documentation of the plugin manifest.
- [ ] Prepare an example administration plugin.
- [ ] Provide readable error messages for developers.

**Acceptance:** someone outside the core team can create, build, install and run an example plugin by following the documentation.

## Stage 12 — Stabilization and performance

- [ ] Add benchmarks for the protocol and NBT parsers.
- [ ] Add a load test with many connections.
- [ ] Add long-running server tests.
- [ ] Measure tick time, memory use and network traffic.
- [ ] Add fuzzing of the network and NBT parsers.
- [ ] Audit the plugin security boundaries.
- [ ] Test failures while saving the world.
- [ ] Complete the configuration and administration documentation.
- [ ] Prepare a procedure for backups and safe shutdown.
- [ ] Publish a list of supported and unsupported features.

**Acceptance:** known limitations are documented, regression and load tests give repeatable results, and the release does not promise features that are not implemented.

## Stage 13 — Linux release

- [ ] Settle in an ADR the supported distributions (at least Debian stable and Ubuntu LTS), the architectures, glibc or static musl, and the package format.
- [ ] Build a release binary for Linux in CI.
- [ ] Run the tests and a startup test of the release binary in CI on every supported distribution.
- [ ] Prepare a package or archive with the binary, the license and an example configuration.
- [ ] Prepare a systemd service that runs as an unprivileged user.
- [ ] Shut down safely on SIGTERM.
- [ ] Verify on a clean Debian installation that a 26.3 client can join and that the world survives a restart.
- [ ] Document installing, updating and removing the server on Linux.

**Acceptance:** on a clean Debian installation, the server can be installed by following the documentation, runs as a service, accepts a 26.3 client and stops without losing data. Only distributions checked in CI are listed as supported.

---

## Rules for updating the roadmap

- Tasks may be split into smaller checkboxes when the work requires it.
- Do not remove tasks just because they are hard.
- If the architecture changes, add a short ADR in `docs/decisions/`.
- Every task should have a measurable result.
- If blocked, add the problem and the decisions needed to the `## Blockers` section.

## Blockers

- [x] Confirm the exact protocol number and data sources for Minecraft Java Edition 26.3: `docs/protocol/data-sources.md`.
- [x] Choose the final project name: ADR 0001.
- [x] Choose the project license: ADR 0003.

## GitHub rules for every stage

- [ ] `git status`, the branch and the remote were checked before starting the stage.
- [ ] Changes are split into small, logical commits.
- [ ] The diff was checked and the relevant tests and `cargo fmt` were run before committing.
- [ ] The commit has a readable message (preferably Conventional Commits).
- [ ] The commit was pushed to the right GitHub branch, if the remote and permissions are available.
- [ ] The stage report gives the commit hash, the test results and the push status.
