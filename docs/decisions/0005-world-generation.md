# 0005: World generation like vanilla

- Status: accepted
- Date: 2026-12-29

## Context

A world of Waterlemon should look like a world of the official game with the same seed. That needs two things from Mojang: how the generator works, and its parameters, for example the strength of every noise, the climate of every biome and the places where ores appear. [ADR 0002](0002-target-version-and-data-sources.md) keeps decompiled code and Mojang files out of the repository.

Three kinds of data are involved:

| Data | What it is |
| --- | --- |
| Parameters | numbers and names in the JSON files that the official data generator prints |
| Structure templates | buildings and other shapes, block by block, that somebody at Mojang designed |
| Generated chunks | the result of the official generator |

## Decision

1. We write the generator ourselves. Reading the official classes shows what it does. None of their code goes into the repository.
2. `waterlemon-data-generator` collects the parameters that the overworld needs and writes them to `crates/data/src/generated/worldgen.json` in our own layout. Like the tables of [ADR 0004](0004-registry-data.md), this file is committed and nobody edits it.
3. Structure templates stay out of the repository. The generator therefore has no structures such as villages, and none of the decorations that are built from templates: desert wells, fossils and sulfur springs.
4. If structures follow in a later stage, the server reads the templates from a `server.jar` that the administrator supplies.
5. The tests compare our chunks with those of the official generator. The repository contains only a hash and the number of blocks of every official chunk, not the chunk itself.

## Consequences

- The server needs neither Java nor files from Mojang to create a world.
- With the same seed, the land is that of vanilla. [The world](../architecture/world.md) lists every known difference.
- We treat the parameters as facts, but they describe the design of a world more closely than the names and numbers of ADR 0004, and Mojang has not confirmed this view. If it became a problem, the server could collect them from a supplied `server.jar`. Only the crate `data` and the start of the server would change.
- A new game version can change the generator itself, not only its parameters. The recorded chunks show whether it did.
