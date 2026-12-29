# Game mechanics

What happens in the game thread, and which parts of vanilla are still missing. The code is in `crates/gameplay`. The packets are in [Configuration and Play](../protocol/configuration-and-play.md).

**The server is not vanilla-compatible as a whole.** Only the mechanics on this page exist.

## A tick

The game thread owns the world and all players, so the order inside a tick is fixed:

1. Let in new players whose data and place are loaded, and give dead players a new life.
2. Handle the packets of every player. Commands run at once.
3. Run the commands from the console and complete those that players type.
4. Take in loaded chunks and unload those that nobody needs.
5. Update blocks and move items and falling blocks.
6. Go on with digging, picking up, the void and health for every player.
7. Send changed blocks, light, health and inventories, then new chunks.
8. Tell everybody how the entities near them have moved.

There are 20 ticks per second. If the server is late, it catches up. After more than 2 seconds it skips the missed ticks and writes a warning. With `logging.level = "debug"`, the log shows the average and the longest duration of a tick and the longest delay once per minute.

## Mechanics

| Area | What works |
| --- | --- |
| Movement | The server checks every step against the blocks, measures falls and moves players back who walk through walls or move too fast. Players who float for more than 4 seconds are disconnected. |
| Digging | Time, tools, reach and drops like in vanilla. Others see the cracks. |
| Placing | Blocks turn to the player, join slabs and candles, need support and stay out of the way of players. Doors, trapdoors and gates open by hand. |
| Block updates | Blocks break without support, sand falls, concrete powder hardens, fences, walls and stairs connect. |
| Items | Lie on the ground, float, join each other and can be picked up. They vanish after 5 minutes. |
| Inventory | All clicks, the hotbar, both hands, armor and the creative inventory. The server decides about the content. |
| Damage | Falls, the void and other players. Strength over time, critical hits, sprinting, armor and wear of the equipment. |
| Death | Players lose their items and start again at the spawn point. Health comes back slowly. |
| Chat | Messages reach everybody. There is a limit against spam. |
| Commands | [Commands and roles](../administration/commands-and-roles.md) lists them. The server checks the permission before it even reads the arguments. |
| Saving | Players, items on the ground and falling blocks are the same after a restart. |

The client is never trusted about its position, its items, the reach or the result of an action.

### Rules of Waterlemon

These differ from vanilla on purpose:

- A single step may be 10 blocks long. Longer ways have a budget of 100 blocks, which grows by 10 per tick.
- The server decides itself whether a player stands on the ground.
- Players regain one point of health every 4 seconds, because there is no hunger yet.

## Not supported yet

- **Living creatures**, i.e. animals, monsters and villagers. Those in worlds of vanilla are kept in the files, but nobody sees them.
- **Hunger, experience, effects, enchantments and difficulty.** Items keep such values, but they do nothing.
- **Containers and crafting**, also the small crafting grid of the player.
- **Item uses** such as buckets, food, bows, shields and spears.
- **Flowing water and lava, fire, growth, decay of leaves and random ticks.**
- **Redstone**, rails and pistons.
- **Damage** by fire, lava, drowning, suffocation, pointed dripstone and explosions.
- In fights: sweeping hits, the knockback resistance of netherite armor and names of weapons in messages about deaths.
- Farmland does not turn into dirt when somebody lands on it.
- Text on signs.
- Most commands of vanilla, see [the differences](../administration/commands-and-roles.md#differences-from-vanilla).
- A setting that forbids fights between players.
- The Nether and the End. Players who were there start at the spawn point.

### Placing blocks

The state of a placed block was compared with 300,000 situations recorded from the official server. 98.8 % are the same. These blocks can differ:

- bamboo, campfires, chorus plants, conduits, corals, end rods, kelp, pointed dripstone, small and big dripleaf, sulfur spikes, potent sulfur;
- bells, double chests, hanging signs, light blocks, mushroom blocks, note blocks, pale moss carpets, rails, redstone wire, repeaters, string;
- glow lichen, resin clumps, sculk veins and vines on several sides;
- rare cases of beds and ladders.

Command blocks, jigsaws, structure blocks, test blocks and lecterns were not compared.

### Reactions to neighbours

These blocks do not react yet when a block next to them changes:

- bamboo, bells, big dripleaf, campfires, chests, chorus plants, fire, mushroom blocks, note blocks, pale hanging moss, pale moss carpets, pointed dripstone, potent sulfur, sulfur spikes, tripwires;
- glow lichen, resin clumps, sculk veins and vines;
- bubble columns, lava, Nether portals and sponges;
- corals, which do not die, and everything with redstone power.

## Checks

- The tests contain rules and values recorded from the official 26.3 server classes.
- Two unmodified official 26.3 clients played on the server at the same time. They saw each other move, wrote messages, broke blocks in the time of vanilla, picked up, placed and threw items, hit each other, fell, died and started again. Splitting, dragging, collecting and swapping stacks in the inventory gave the same result in the client and in the files of the server. After a restart of the server, their positions, items and blocks were the same.
- In creative mode, sand fell, fences connected, slabs joined, doors opened and a torch fell off when its block was broken. A glowstone just outside of the view of a player lit up the blocks inside of it.
- The official game opened this world in single player and showed the player, the items on the ground and the changed blocks.
- On Windows, the world was saved after Ctrl+C, Ctrl+Break and after closing the console. For Linux a test sends SIGINT and SIGTERM.
