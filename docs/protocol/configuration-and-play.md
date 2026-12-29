# Configuration and Play

How a player gets from the end of the [login](login.md) into the world, and what happens there. The names are those of the official classes, the IDs come from `packets.json`, see [Data sources](data-sources.md).

## Configuration

Both sides switch to this state after `login_acknowledged`.

| Step | Packet | Direction | ID | Content |
| ---: | --- | --- | ---: | --- |
| 1 | `custom_payload` | clientbound | 1 | channel `minecraft:brand` with the text `Waterlemon` |
| 2 | `update_enabled_features` | clientbound | 13 | `minecraft:vanilla` |
| 3 | `select_known_packs` | clientbound | 15 | `minecraft:core` 26.3 |
| 4 | `select_known_packs` | serverbound | 7 | the packs that the client has as well |
| 5 | `registry_data`, 32 times | clientbound | 7 | the names of all entries, without their data |
| 6 | `update_tags` | clientbound | 14 | all tags of the registries that the client knows |
| 7 | `finish_configuration` | clientbound | 3 | |
| 8 | `finish_configuration` | serverbound | 3 | the client switches to Play |

Without the data, the client takes the entries from its own copy of the pack `minecraft:core`. A client that does not have the pack in version 26.3 is disconnected with a message.

Other packets of the client in this state, e.g. its settings and brand, are ignored. The IDs above 9 do not exist and end the connection.

## Entering the world

| Step | Packet | ID | Meaning |
| ---: | --- | ---: | --- |
| 1 | `login` | 50 | the dimension, the game mode and the distances |
| 2 | `player_position` | 73 | the first teleport to the spawn point |
| 3 | `player_info_update` | 71 | adds the player to the player list of the client |
| 4 | `game_event` 13 | 39 | the chunks are coming; without it the loading screen never closes |
| 5 | `set_chunk_cache_center` | 96 | the chunk of the player |
| 6 | `set_time` | 115 | repeated every second |
| 7 | `chunk_batch_start`, `level_chunk_with_light`, `chunk_batch_finished` | 12, 46, 11 | groups of chunks |

### Chunks

- The view is a square. Its radius is `view_distance` plus 1, because the client only draws a chunk that has all its neighbours.
- The nearest chunks come first.
- The first group has 9 chunks. In `chunk_batch_received` the client tells how many it can handle per tick. After that a group has 1 to 64 chunks and at most 10 groups are on the way, like in `PlayerChunkSender`.
- When the player enters another chunk, the client gets the new center, `forget_level_chunk` for the chunks outside of the view and then the new ones.

`level_chunk_with_light` contains, after the position:

1. The height maps 1, 4 and 5: the first Y above the highest block, relative to the lowest Y, with 9 bits per column.
2. The sections from the bottom to the top, preceded by their total length in bytes:
   - the number of blocks that are not air and the number of fluid blocks, both 16 bits;
   - 4096 blocks as a palette: one value without data, up to 256 values as indices with 4 to 8 bits, or the state IDs themselves with 16 bits;
   - 64 biomes in the same way.
3. The block entities: X and Z in one byte, Y, the type and the visible part of the data, e.g. the text of a sign. The server never tells what is in a chest.
4. The light: four bit masks (sky, block, empty sky, empty block) as byte arrays and then 2048 bytes for every bit in the first two. Bit 0 is the section below the world.

The packed values fill whole 64-bit numbers. A value never crosses the border between two numbers, and the length of the array is not sent, because the client can calculate it.

### Movement

The client moves by itself and reports the result. The server checks every report:

| Check | Reaction |
| --- | --- |
| a coordinate or angle is not a finite number | disconnect |
| more than 10 blocks since the last accepted position | teleport back |
| a report before the client confirmed the last teleport | ignored |

Positions are limited to ±30,000,000 blocks horizontally and ±20,000,000 vertically, like in vanilla. In 26.3 `accept_teleportation` also contains a position, which goes through the same checks.

The limit of 10 blocks is a rule of Waterlemon. The server does not know yet whether there are blocks in the way.

### Leaving

| Reason | Message |
| --- | --- |
| no answer to `keep_alive` within 15 seconds, or a wrong one | `disconnect.timeout` |
| the same player joined again | `multiplayer.disconnect.duplicate_login` |
| invalid position | `multiplayer.disconnect.invalid_player_movement` |
| the server stops | `multiplayer.disconnect.server_shutdown` |
| the server is full, already during the login | `multiplayer.disconnect.server_full` |

The client gets 3 seconds to read the message before the connection is closed. A packet that cannot be decoded closes the connection without a message.

## Limits

| Limit | Value |
| --- | --- |
| From the connection to the end of Configuration | 30 seconds |
| Packet from the client, also after decompression | 64 KiB; the largest valid one is a mod message with 32,767 bytes |
| Sending one packet | 30 seconds, then the client is disconnected |

## Not supported yet

- The players do not see each other and nobody can change a block. The game mode is Adventure, in which the client does not try to.
- Every other packet that a 26.3 client may send in Play is accepted and ignored.
- The view distance that the client asks for is ignored.

## Checks

- The expected bytes in the tests were written by the official 26.3 classes. That includes a chunk with every kind of palette, block entities and light.
- The tags are the same as those that the official server sends, including their order.
- The unmodified official 26.3 client joined, walked and sprinted over several chunks, stayed longer than the time limit of `keep_alive`, was moved back after a jump over 300 blocks, and showed the right messages after a second login and a shutdown.
