# CLAUDE.md — Rust Minecraft Server Engine

## 1. Project goal

We are building an independent **Minecraft: Java Edition 26.3** server engine from scratch in Rust. The project may draw inspiration from the architecture and feature scope of [Pumpkin](https://github.com/Pumpkin-MC/Pumpkin), but it is neither a fork nor a copy of its code.

The finished server should:
- support Minecraft Java Edition clients in the declared version 26.3;
- implement vanilla mechanics as faithfully as possible;
- be fast, stable, secure and modular;
- provide a public API and an SDK for building plugins;
- support plugins sandboxed through WebAssembly;
- have clear documentation for administrators and plugin developers.

**Do not claim compatibility that tests do not confirm.** Only Java Edition is supported at first. Bedrock, Bukkit, Spigot, Paper, Fabric and Forge are out of scope for the first stages.

## 2. Working rules for the agent

1. Before changing code, check the current repository structure, `TASK.md`, `Cargo.toml`, the existing tests and the documentation.
2. Do not assume the repository is empty. Preserve existing solutions that work.
3. Carry out the tasks in `TASK.md` in small, logical steps. Do not try to implement all of Minecraft in one pass.
4. Establish a task's acceptance criteria before starting it. When it is done, run the relevant formatting, lint and tests.
5. Mark a task as complete in `TASK.md` only when its acceptance criteria are met and the tests pass.
6. If information about the 26.3 protocol is missing, do not guess packet IDs, fields, registries or formats. Obtain reliable data for that version and record the source in the documentation.
7. If a requirement is unclear or contradicts the protocol, describe the problem and propose a safe solution instead of inventing behavior.
8. Do not remove tests or weaken their assertions just to make the build pass.
9. Do not leave stubs, `todo!()`, `unimplemented!()` or seemingly working implementations in paths marked as complete. Unfinished features must be clearly marked and must not lead to false claims of compatibility.
10. After every larger change, summarize what changed, which tests were run, the result and the known limitations.
11. Write everything in the repository in English: code, comments, messages, documentation and commits.
12. Do not rely on memory for Rust, crates, tools and CI actions. Before using them, read the official documentation of the version in use (doc.rust-lang.org, docs.rs, the changelog) and check that it is the latest stable one, e.g. with `cargo info`. Do not use deprecated APIs or outdated patterns.

## 3. Technical rules

- Use stable Rust unless a specific dependency requires otherwise.
- Use a Cargo workspace and split the code into crates by responsibility.
- Prefer safe Rust. `unsafe` is allowed only when it is necessary, confined to a small module, documented and tested.
- Do not block Tokio threads with CPU-heavy operations or synchronous I/O.
- Do not use `unwrap()`/`expect()` in code that handles network data or user data. Return errors explicitly through `Result` and dedicated error types.
- Validate all data from the client: lengths, ranges, UTF-8, enums, indices, buffer sizes and resource limits.
- Avoid unbounded queues, allocations and tasks. Set limits and apply backpressure.
- Do not create global mutable state without justification.
- The public API should be minimal, typed, documented and as stable as possible.
- Use `cargo fmt`, `cargo clippy --workspace --all-targets --all-features` (if features are available) and `cargo test --workspace`.
- Add unit, integration and regression tests, and fuzzing where it makes sense.

## 4. Proposed stack

The choice of dependencies should be confirmed during implementation and recorded in `Cargo.toml`. Do not add crates without a need.

- Async runtime and TCP: `tokio`
- Configuration serialization: `serde`, `toml`
- Logging/diagnostics: `tracing`, `tracing-subscriber`
- Errors: `thiserror` (libraries), `anyhow` (application layer, if justified)
- WASM plugins: `wasmtime`
- WASM component interface: WIT / `wit-bindgen`, matching the chosen Wasmtime version
- Property tests: `proptest`
- Fuzzing: `cargo-fuzz` in a separate stage

Do not tie the project to a specific dependency version without checking compatibility and MSRV.

## 5. Target architecture

An example Cargo workspace layout (it may evolve, but the boundaries of responsibility must stay clear):

```text
/
├── Cargo.toml
├── Cargo.lock
├── CLAUDE.md
├── TASK.md
├── README.md
├── crates/
│   ├── server/          # binary, startup and module composition
│   ├── config/          # configuration and validation
│   ├── common/          # shared types, UUIDs, positions, vectors
│   ├── protocol/        # framing, codec, packet types, protocol states
│   ├── networking/      # connections, sessions and packet routing
│   ├── auth/            # login and session verification
│   ├── data/            # registries and data of a specific Minecraft version
│   ├── nbt/             # NBT parser and serializer
│   ├── world/           # chunks, regions, world generation and storage
│   ├── gameplay/        # players, entities, tick, mechanics
│   ├── commands/        # command dispatcher and arguments
│   ├── permissions/     # permissions and roles
│   ├── plugin-api/      # public types/API for plugins
│   ├── plugin-runtime/  # lifecycle, sandbox and host functions
│   └── events/          # events and event bus
├── plugins/
│   └── examples/
├── docs/
│   ├── architecture/
│   ├── protocol/
│   ├── plugin-development/
│   └── decisions/
└── tests/
```

Do not create all crates as empty skeletons at the very beginning. Add them when a real responsibility appears.

### Dependency rules

- `common` must not depend on `server`.
- `protocol` must not contain gameplay logic.
- `world` should not depend on the TCP layer.
- `plugin-api` must not require access to private server structures.
- `server` is the composition layer and may combine the other modules.
- Avoid dependency cycles between crates.
- Enforce module boundaries through types and interfaces, not only through the folder structure.

## 6. Concurrency model

The target split of responsibilities:

- Tokio: sockets, sessions, timeouts, channels, asynchronous I/O.
- World thread/task: a controlled tick and deterministic world state changes.
- Rayon or a dedicated pool: expensive CPU work, e.g. chunk generation and lighting, only once it is needed and measured.
- Bounded channels: communication between the network, the tick, the world and workers.
- World saving: outside the critical tick path, with consistency control and error handling.

Do not assume that `Arc<Mutex<...>>` is a good solution everywhere. Choose the ownership and synchronization model for the specific data flow. Do not let a single slow plugin block the tick or the whole network.

## 7. Minecraft 26.3 protocol

- Supported target version: **Minecraft: Java Edition 26.3**.
- Before implementing packet IDs and formats, establish the exact protocol number and the data sources for that version.
- Treat the protocol as a state machine. Separate at least Handshake, Status, Login, Configuration and Play, following the actual 26.3 specification.
- Separate TCP framing, compression, encryption, the type codec and packet definitions.
- Packet IDs depend on state and direction; do not use a single global mapping without confirmation.
- Support VarInt/VarLong, UUIDs, strings with limits, NBT and the remaining types according to the specification.
- Packet parsing must withstand truncated, malformed and malicious data.
- Add codec round-trip tests and compatibility tests with real clients.
- Keep data generated from official or legally available sources separate from logic. Record the source version and how it was generated.
- The source code of Minecraft can be read at <https://mcsrc.dev/>. The site downloads the official JAR from Mojang into the browser and decompiles it there. Use it to see how the game really behaves, for example how it generates the world, instead of guessing. Write our own code: nothing decompiled goes into the repository (ADR 0002).
- Do not copy code from Pumpkin or other projects without checking the license and the obligations it brings.

## 8. Plugin system requirements

Plugins are an important part of the project, but their runtime should be introduced after the basic server API has stabilized.

### First target runtime: WebAssembly

Prefer WASM as the primary plugin format:
- a sandbox and explicit permissions;
- controlled access to the host API;
- limits on memory, execution time and the number of resources;
- interface versioning;
- a controlled lifecycle: discover, load, enable, disable, unload;
- isolation of plugin errors;
- logging, diagnostics and error reporting;
- the ability to reject a plugin with an incompatible API version.

Define the public API through WIT or an equivalent, versioned contract. Do not expose internal server structures directly.

### Plugin API

Eventually a plugin can:
- register commands;
- subscribe to events;
- cancel events for which cancelling is allowed;
- read and modify player data within the limits of the API;
- send messages;
- manage permissions and configuration;
- register tasks/timers;
- use a limited world API.

Every API function must describe its permissions, threading, cost, errors and stability.

### Native plugins

Dynamic native libraries are not the default plugin mechanism. They may be considered later as a deliberately enabled option for trusted administrators. They require a stable ABI, risk isolation and a clear warning that native code can perform any operation of the process.

### Compatibility

Do not claim support for Bukkit/Paper/Spigot. An own plugin API means an own ecosystem, unless a separate compatibility layer is designed and tested.

## 9. Quality, security and performance

- Every network parser must have size limits and tests with malformed data.
- Never trust the client about position, inventory, permissions or the results of actions.
- Use timeouts, connection limits, packet limits and protection against resource exhaustion.
- Secrets and tokens must not end up in logs.
- Offline mode must be configured explicitly and described as unsuitable for public servers without additional protection.
- Do not save the world in a way that can lose data on an error or process shutdown.
- Measure performance with benchmarks; do not optimize by intuition.
- Add metrics for tick time, player count, network traffic, chunk generation time and task delays.
- Use regression tests for bugs that were found.

## 10. Definition of done

A task may be marked as complete only when:
1. the implementation provides the described behavior;
2. tests cover both valid and invalid cases;
3. `cargo fmt --all -- --check` passes;
4. the relevant `cargo test` passes;
5. Clippy reports no new, unexplained problems;
6. the documentation has been updated;
7. limitations and missing elements are described explicitly.

In the work summary, provide:
- the changes made;
- the most important files/crates;
- the test commands and their results;
- the remaining problems;
- the next task from `TASK.md`.

## 11. Priority

The most important thing is to build a small, working and testable server step by step. First a correct connection and Status/Ping, then Login, then a minimal world, and only later extended mechanics and plugins. Do not sacrifice protocol correctness, security or architecture quality for seemingly fast progress.

## Git, GitHub and mandatory commits

Git is an integral part of the work. Do not postpone committing until the end of the project.

### Working with the repository
- At the start, check `git status`, the current branch, recent commits and the remote configuration (`git remote -v`).
- Work in the existing repository and respect its current rules. Do not overwrite other people's uncommitted changes.
- If the repository has no GitHub remote, do not invent an address. Ask the user for the repository URL or the permissions/information needed to configure it.
- Do not run `git reset --hard`, `git clean -fd`, a force push or other destructive operations without the user's explicit consent.
- Do not commit secrets, tokens, passwords, `.env` files, private keys, user data or local build artifacts. Check `.gitignore`.
- Do not change the history of published commits. Do not use `--force` / `--force-with-lease` unless the user explicitly asks for it and confirms the risk.

### When and how to commit
- Create a commit after every logically closed, tested piece of work.
- Do not make one huge commit covering many independent stages.
- Before committing, run the relevant tests, formatting and quality checks, at least `cargo fmt --all -- --check` and the tests of the affected crates; for changes covering the whole workspace use `cargo test --workspace`, if the project is ready for it.
- Check `git diff` and `git diff --staged`; add only files related to the given task to the commit.
- Use short, specific commit messages, preferably in the Conventional Commits style, e.g.:
  - `chore: initialize Rust workspace`
  - `feat(protocol): implement status ping`
  - `test(world): add chunk serialization tests`
  - `docs: document plugin API lifecycle`
  - `fix(networking): handle malformed handshake`
- After committing, check `git status` and give the user the hash and a short summary of the commit.

### Pushing to GitHub
- After every logical stage that is ready to publish, push the commit to the configured GitHub branch, if the remote and permissions are available.
- Before `git push`, check the branch name and upstream. Do not push to `main`/`master` if the repository has a different established workflow.
- If a Pull Request is required, create it only when the right tools and permissions are available; otherwise give the user the command/instructions.
- If the push fails (no remote, no authorization, a conflict or branch protection), do not pretend that the changes were published. Leave the local commit, describe the cause and give the next step.
- Never put tokens or credentials in the remote URL, logs, commits or replies.

### Report after a task
At the end of every session, provide:
1. What was changed.
2. Which tests and checks were run and their results.
3. The commit hash and message (if created).
4. Whether the push to GitHub succeeded; if so, give the branch, and if not, the specific reason.
5. What the next task from `TASK.md` is.

If the user explicitly asks for work without committing or without pushing, follow that request for the given task.
