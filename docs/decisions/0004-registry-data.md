# 0004: Registry data as generated Rust code

- Status: accepted
- Date: 2026-12-28, extended on 2026-12-29 by the properties of items and the drops of blocks

## Context

The server needs the names and numeric IDs of the 26.3 registries, blocks, block states and tags, and the physical properties of blocks. The official server can print them, but [ADR 0002](0002-target-version-and-data-sources.md) keeps Mojang files and raw reports out of the repository. These options were considered:

| Option | Drawback |
| --- | --- |
| Run the official generator in every build | every build, also in CI, needs Java 25 and downloads 60 MB from Mojang |
| Download the data when the server starts | the administrator needs Java 25, and the first start needs Mojang |
| Write the tables by hand | mistakes are certain with 35,723 block states |
| Commit generated tables | 3.5 MB of code that somebody could edit by hand |

## Decision

1. `waterlemon-data-generator` runs the data generator of the official server and turns the result into Rust code in `crates/data/src/generated`. This code is committed.
2. The tables contain only names, property values, numeric IDs, the members of tags and the properties of blocks and items: for example how hard a block is, where it can stand, in which direction it is placed, which items it leaves behind and how fast a tool is. The server decides what happens when a player breaks a block, and the official client expects the same numbers. Everything else, e.g. recipes, other loot tables, structures, textures and texts, stays out.
3. The generator accepts only the `server.jar` with the checksum from [Data sources](../protocol/data-sources.md). It stops when a report does not have the expected structure.
4. Handwritten code stays outside of `generated`. The tests of `waterlemon-data` check that names are unique and that IDs have no gaps.

## Consequences

- Building and running Waterlemon needs neither Java nor a connection to Mojang.
- Nobody edits the generated files. After running the generator again, `git diff` must be empty.
- The tables do not say what an entry means, e.g. how high a dimension is. A client of the same version already knows it. A stage that needs more on the server extends the generator.
- A new game version needs a new checksum, a new list of synchronized registries and a review of the differences.
- The EULA does not mention such tables. We treat names and numbers as facts and not as Mojang files, but Mojang has not confirmed this. If it became a problem, the generator could run during the build without changes in other crates.
