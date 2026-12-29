# The world

How chunks are stored, lit and generated. The code is in `crates/world`, and the game thread in `crates/gameplay` decides which chunks are loaded.

## Files

A world has the format of Minecraft 26.3 (data version 5023), so the official game can open it and the other way round. Waterlemon writes:

| File | Content |
| --- | --- |
| `level.dat` | name, spawn point, time and version of the world |
| `level.dat_old` | the version before the last save |
| `data/minecraft/world_gen_settings.dat` | the seed and the generator of all dimensions |
| `data/minecraft/world_clocks.dat` | the time of day |
| `dimensions/minecraft/overworld/region/r.X.Z.mca` | the chunks |
| `dimensions/minecraft/overworld/region/c.X.Z.mcc` | a single chunk that is larger than 1 MiB |
| `dimensions/minecraft/overworld/entities/r.X.Z.mca` | the items on the ground and the falling blocks |
| `players/data/UUID.dat` | position, items, health and game mode of a player |
| `players/data/UUID.dat_old` | the version before the last save |
| `session.lock` | locked as long as a server uses the world |

Values that Waterlemon does not know, e.g. from mods, structures or entities of vanilla, stay in the files as they are.

### Region files

A region has 32 × 32 chunks in sectors of 4096 bytes. The first sector has a big-endian number for every chunk: the first sector of its data times 256 plus the number of sectors. The second sector has the times of the last changes in seconds. The data of a chunk starts with its length in 4 bytes and the compression in one byte: 1 is gzip, 2 zlib, 3 none, 4 LZ4 and 127 another algorithm with a name. 128 is added if the data is in a file of its own.

Waterlemon writes zlib and reads gzip, zlib and uncompressed chunks.

### Chunks

A chunk is an NBT compound. Its blocks and biomes are palettes like in the [protocol](../protocol/configuration-and-play.md#chunks), but with names in place of numbers. In 26.3 a block in its default state is only a string, every other one is a compound with `id` and `properties`.

Waterlemon does not save the light, because calculating it again is faster than reading it. Vanilla does the same for chunks without `isLightOn`.

## Protection of the data

New data never replaces the old data in its place:

1. The chunks are written to free sectors of the region file, then the server waits for the disk.
2. The first sector is changed to point to the new data, and the server waits for the disk again.
3. Only after that the old sectors are free.

An interruption at any moment leaves the old or the new version of every chunk. `level.dat` and the other small files are written under a new name and then renamed.

| Event | What can get lost |
| --- | --- |
| normal stop, also after an internal error, SIGTERM or closing the console | nothing |
| crash of the process or the computer | changes since the last save, which happens every 60 seconds |
| full or broken disk | nothing as long as the server runs: it keeps everything in memory and tries again |

### Damaged and foreign files

| Finding | Reaction |
| --- | --- |
| damaged chunk | an error in the log and a new chunk in its place; before the first change of the region file, the server copies it to `r.X.Z.mca.damaged-TIME` |
| lost list of chunks in a region file | the same |
| unknown blocks or biomes | a warning, they become air and plains; the region file is copied as well |
| chunk of another game version, LZ4, read error | an error in the log; the place stays empty for players and the chunk is never replaced |
| damaged entities of a chunk | like a damaged chunk, but only the entities are lost |
| damaged file of a player | an error in the log; the server copies the file and uses `UUID.dat_old`, without that it is a new player |
| player of another game version, read error | the player cannot join and the file is not changed |
| damaged `level.dat` | the server uses `level.dat_new` or `level.dat_old` |
| no usable `level.dat`, but a world | the server does not start and changes nothing |
| the world is used by another program | the server does not start |

## Threads

```text
game thread ── requests (bounded) ──→ world-0 … world-3 ──→ region files
     ↑                                  │          ↑
     ├────────── chunks (bounded) ──────┤          │ new chunks and drafts
     │                                  ↓          │
     └────────── chunks (bounded) ─── maker-0 … maker-7
```

- One to four threads `world-N` read, light, compress and write chunks. Every region belongs to one of them, so a chunk is never read before an earlier change of it is saved.
- Up to eight threads `maker-N`, half as many as the processor has, create the chunks that are not on the disk. They share the drafts, at most 768 of about 200 kB. The threads `world-N` never wait for them.
- The game thread never waits for the disk. When a queue is full, it tries again in the next tick.
- Loaded chunks are shared and never change while somebody reads them. The game copies a chunk before the first change if it is just being saved or sent.
- A tick takes in at most 64 new chunks. Mixing the light at their borders takes about 0.2 milliseconds for each.
- A chunk that no player needs is unloaded after 10 seconds.

## Light

Light has levels from 0 to 15 and loses at least one with every block. Only the full light of the sky goes down through transparent blocks without a loss. A block can stop light completely, e.g. stone, or only on some sides, e.g. slabs and stairs. Two blocks next to each other can also close the opening between them together.

Chunks get their light in two steps: without neighbours on the threads of the world, then at the borders in the game thread. A chunk is only sent when all eight neighbours are loaded, because their light can reach it.

## Terrain

`generator = "terrain"` creates the Overworld of vanilla 26.3: the same seed gives the same land, biomes, caves, ores, trees and plants. The code is in `crates/world/src/worldgen`, its parameters are explained in [ADR 0005](../decisions/0005-world-generation.md).

A chunk goes through these steps:

1. **Biomes** for places of 4 × 4 × 4 blocks, from six slowly changing noises.
2. **Ground:** the density decides between stone and air, the aquifer adds water and lava. The surface gets grass, sand, snow and so on. Then caves and canyons are carved.
3. **Features:** ores, trees, plants, lakes, dungeons and others. They can reach into the chunks around them, so all eight neighbours need their ground first. A chunk is finished when its neighbours have their features, too.
4. **Light.**

Until then a chunk is a draft. Drafts are saved with the status that vanilla uses (`minecraft:terrain` or `minecraft:features`), so the server and the official game can both continue them.

The time for one chunk is about 25 milliseconds of one thread on a processor from 2011 (Xeon X5675). With six threads, a new chunk is ready every 8 to 10 milliseconds. The game thread does none of this work.

New players start where vanilla lets them start. It looks for a place with a suitable climate near the origin and then for dry ground.

### Differences from vanilla

- There are no structures, e.g. villages, mineshafts and strongholds, and no decorations made from templates: fossils, desert wells and rooted sulfur springs.
- When vanilla starts to tick a new chunk, it updates some places in it: water and lava flow out of springs, bubble columns appear. Here nothing flows yet.
- Mushrooms only grow on ground on which they can stand in bright light. In vanilla this depends on whether its light threads have finished at that moment.
- Features of neighbouring chunks can overlap, and the first one wins. The result depends on the order in which the chunks are created, in vanilla as well: two worlds that the official client created with seed 42 had the same blocks in only 138 of 1295 chunks. Mostly trees differ.
- For the same reason, the height of the first spawn can differ by some blocks. Players appear at the nearest dry place of the chunk, in vanilla at a random place within 10 blocks.
- Creatures are missing, also those that vanilla creates together with a chunk.
- Worlds of earlier versions of Waterlemon keep their chunks. New ones next to them do not fit.

`generator = "flat"` has one layer of bedrock, two of dirt and one of grass, like the classic flat world of vanilla.

## Checks

- The official client showed the terrain. The official game opened a world of Waterlemon without a warning, and blocks, light and biomes of 7 chunks were the same as on the server.
- Waterlemon opened a world that the official game had generated, with all its chunks, and the client could join. Reading alone changed no region file.
- The light of this world was compared with the light that the official game had calculated: 656 chunks with 16,125,952 levels, no difference.
- **World generation:** the official client created four worlds with the seeds 1 (twice), 42 and -7213467891234567. A test replayed the order in which it decorated the chunks. Blocks, biomes, height maps and block entities were the same in 5089 of 5106 chunks. The other 17 contain a fossil. For this check, everything that changes chunks later was switched off in the client, e.g. flowing water.
- The tests in the repository compare the ground, the biomes and the features with recorded values of the official generator, among them 45 areas of 9 chunks.
- The threads of the server created 1024 chunks. One thread that repeated their order got the same blocks.
- The official game opened such a world. 625 finished chunks kept their blocks, and the light that it calculated for them was the same. It continued the drafts.
- Tests cut off and damage region files at random places. No case ends the server or changes other chunks.

## Limits

- There is only the Overworld. The other dimensions exist in the settings, but not in the game.
- Worlds of other game versions are not converted. Open them in Minecraft 26.3 once, with a copy.
- Creatures, scheduled ticks and structures in worlds of vanilla are kept, but nothing happens with them.
- Players and chunks are not saved at exactly the same moment. After a crash of the computer, an item can exist twice or be lost.
