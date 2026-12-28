# 0002: Target version and data sources

- Status: accepted
- Date: 2026-12-28

## Context

Packets, registries and data formats change between game versions, so the server must target one precisely defined version. On the day of the decision the latest release was 26.4.1, but the project is based on 26.3.

## Decision

1. The target is release **26.3**: protocol **777**, DataVersion **5023**.
2. The source of truth is the official 26.3 `server.jar` with a verified SHA-1 checksum and the reports of its data generator.
3. minecraft.wiki and mcmeta serve as explanations and for cross-checking. When they disagree, the official source wins.
4. Mojang files, decompiled code and raw reports do not go into the repository. The EULA forbids distributing Mojang files without permission.

## Consequences

- Clients in other versions, including 26.4.1, are not a goal of the project.
- Anyone can reproduce the data locally by following the [procedure](../protocol/data-sources.md). The generator requires Java 25.
- How registry data reaches the Rust code remains open. It must be decided in a separate ADR before the `data` crate is created.
- Changing the target version requires a new ADR and checking the sources again.
