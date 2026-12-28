# 0003: License

- Status: accepted
- Date: 2026-12-28

## Context

The repository is public. MIT OR Apache-2.0, MPL-2.0 and GPL-3.0 were considered. The licenses of the planned dependencies were checked with `cargo info`:

| Dependency | License |
| --- | --- |
| `tokio`, `tracing`, `tracing-subscriber` | MIT |
| `serde`, `toml`, `thiserror`, `anyhow`, `proptest` | MIT OR Apache-2.0 |
| `wasmtime` | Apache-2.0 WITH LLVM-exception |
| `wit-bindgen` | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT |

All of them can be used in a GPL-3.0 program. Transitive dependencies were not checked, because there was no `Cargo.lock` yet.

## Decision

The server code is licensed under **GPL-3.0-only**. The "only" suffix means exactly version 3, without automatic consent to future GPL versions.

## Consequences

- Whoever distributes a modified server must provide its code under the same license. Merely running the server, even publicly, does not require that.
- Dependencies incompatible with GPL-3.0 cannot be added.
- Pumpkin has the same license, but the rule from [CLAUDE.md](../../CLAUDE.md) stands: we do not copy its code.
- The content of minecraft.wiki is licensed under CC BY-NC-SA 3.0, so we link to it instead of copying it.

## To be settled before the plugin API is published

The GPL may raise the question whether a plugin must use the same license. Before `plugin-api` is created, a separate ADR has to settle the license of the SDK and the WIT contract, and a possible exception for plugins. Until then we do not promise plugin authors a free choice of license.
