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
| 2 | `player_abilities` | 65 | what the game mode allows |
| 3 | `set_held_slot` | 107 | the selected slot |
| 4 | `player_position` | 73 | the first teleport, to the last position or the spawn point |
| 5 | `player_info_update` | 71 | adds the players to the list of the client |
| 6 | `set_time` | 115 | repeated every second |
| 7 | `set_default_spawn_position` | 99 | where compasses point to |
| 8 | `game_event` 13 | 39 | the chunks are coming; without it the loading screen never closes |
| 9 | `set_chunk_cache_center` | 96 | the chunk of the player |
| 10 | `entity_event` 24 or 26 | 34 | whether the client may complete selectors and change the game mode with F3 + F4 |
| 11 | `commands` | 16 | all commands that the player may use |
| 12 | `system_chat` | 124 | who joined |
| 13 | `set_health`, `container_set_content` | 106, 18 | health and items |
| 14 | `chunk_batch_start`, `level_chunk_with_light`, `chunk_batch_finished` | 12, 46, 11 | groups of chunks |

The client answers with `player_loaded` (44) when it shows the world. Until then, but for at most 3 seconds, the player can neither act nor get hurt.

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

Clients calculate light themselves. They cannot know what shines in from chunks that they do not have, so `light_update` (49) contains the light of the chunks at the edge of the view when it changes.

### Movement

The client moves by itself and reports the result. The server checks every report:

| Check | Reaction |
| --- | --- |
| a coordinate or angle is not a finite number | disconnect |
| the way is too long, blocked or leads into a chunk that is not loaded | teleport back |
| a report before the client confirmed the last teleport | ignored |

Positions are limited to ±30,000,000 blocks horizontally and ±20,000,000 vertically, like in vanilla. In 26.3 `accept_teleportation` also contains a position, which goes through the same checks.

### Actions

| Packet of the client | Answer |
| --- | --- |
| digging, `use_item_on` | the changed blocks for everybody, then `block_changed_ack` for the client |
| `container_click`, `set_creative_mode_slot` | the slots in which the client is wrong |
| `attack` | `damage_event`, sounds and `set_entity_motion` |
| `client_command` 0 after a death | `respawn` (84), a teleport, `game_event` 13, then health and items; the client keeps the chunks |
| `chat` | `system_chat` for everybody, so messages are not signed |
| `chat_command` | what the command answers, as `system_chat` |
| `command_suggestion` | `command_suggestions` (15), at most one per tick, for the last request |
| `change_game_mode` | the same as for `/gamemode`; without the permission nothing |

### Commands

The packet `commands` contains a tree of words and arguments without those that the player may not use. The client uses it to color what is typed, to complete words and to refuse commands that cannot be right. It asks the server only for arguments with the property `minecraft:ask_server`: the command after `/help`, roles, and the players after `/op`, `/deop` and `/pardon`. The packets of the steps 10 and 11 are sent again after a respawn and whenever the roles of the player change.

Commands that not everybody may use have the flag "restricted". The client then asks for a confirmation if somebody clicks on a text that would run them.

### Other players and entities

`add_entity` (1) and `remove_entities` (78) follow the view distance and the range of the entity in vanilla. In between, short steps are sent as differences and everything else as `entity_position_sync` (35). Only spectators see other spectators.

### Leaving

| Reason | Message |
| --- | --- |
| no answer to `keep_alive` within 15 seconds, or a wrong one | `disconnect.timeout` |
| the same player joined again | `multiplayer.disconnect.duplicate_login` |
| invalid position | `multiplayer.disconnect.invalid_player_movement` |
| the player floats in the air | `multiplayer.disconnect.flying` |
| an attack on an item or on the own body | `multiplayer.disconnect.invalid_entity_attacked` |
| the saved data of the player cannot be read | `multiplayer.disconnect.invalid_player_data` |
| characters that are not allowed in a message or a command | `multiplayer.disconnect.illegal_characters` |
| too many messages and commands | `disconnect.spam` |
| `/kick`, `/ban` | the reason, or `multiplayer.disconnect.kicked` and `multiplayer.disconnect.banned` |
| a banned player tries to join | `multiplayer.disconnect.banned.reason` |
| the player does not have the permission `server.join` | `multiplayer.disconnect.not_whitelisted` |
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

- [Game mechanics](../architecture/gameplay.md#not-supported-yet) lists what is missing in the game.
- Every other packet that a 26.3 client may send in Play is accepted and ignored.
- The view distance and the visible parts of the skin that the client asks for are ignored.

## Checks

- The expected bytes in the tests were written by the official 26.3 classes. That includes a chunk with every kind of palette, block entities and light.
- The tags are the same as those that the official server sends, including their order.
- The unmodified official 26.3 client joined, walked and sprinted over several chunks, stayed longer than the time limit of `keep_alive`, was moved back after a jump over 300 blocks, and showed the right messages after a second login and a shutdown. [Game mechanics](../architecture/gameplay.md#checks) describes the checks of the game itself.
