# Commands and roles

How to run commands, who may use them, and how to keep players out.

## The first administrator

Nobody has special rights on a new server. Type this into the console, i.e. the window in which the server runs, and press Enter:

```text
op NAME
```

`NAME` is the name of the player, who does not have to be online. If accounts are verified (`network.online_mode = true`), the player must have tried to join at least once since the server was started. Otherwise the server does not know the ID of the account, and you have to type the UUID instead of the name.

## The console

- The console may use every command. A `/` at the beginning is not needed.
- The answers are log messages of the level `info`. With `logging.level = "warn"` or `"error"` you do not see them.
- `stop` disconnects everybody, saves the world and ends the server. Ctrl+C does the same.
- The server also runs without an input, for example as a service. On Linux, a server in the background of a terminal needs `waterlemon < /dev/null &`, because the shell pauses background programs that read from the terminal.

## Commands

The role `admin` may use all of them.

| Command | Meaning | Who else may use it |
| --- | --- | --- |
| `help [<command>]` | shows the commands that you may use | everybody |
| `list [uuids]` | who is online | everybody |
| `msg <players> <message>`, also `tell` and `w` | sends a private message | everybody |
| `kick <players> [<reason>]` | disconnects players | `moderator` |
| `ban <players> [<reason>]` | disconnects players and keeps them out | `moderator` |
| `pardon <players>` | lifts a ban | `moderator` |
| `banlist` | shows all bans | `moderator` |
| `op <players>`, `deop <players>` | gives or takes the role `admin` | |
| `role add <players> <role>`, `role remove <players> <role>` | gives or takes any role | |
| `role list [<players>]` | shows all roles or those of a player | |
| `gamemode <mode> [<players>]` | `survival`, `creative`, `adventure` or `spectator` | |
| `teleport`, also `tp` | `tp <place>`, `tp <player>`, `tp <players> <place> [<rotation>]` or `tp <players> <player>` | |
| `give <players> <item> [<count>]` | gives items, at most 100 stacks at once | |
| `kill [<targets>]` | kills players and removes items | |
| `say <message>` | shows a message to everybody | |
| `time set <time>`, `time set day`, `noon`, `night` or `midnight` | changes the time of the day | |
| `time add <time>`, `time query time`, `time query gametime` | moves the time forward or shows it | |
| `setworldspawn [<block>]` | where new and dead players start | |
| `seed` | shows the seed of the world | |
| `save-all` | saves now and tells when everything is on the disk | |
| `tick query` | shows how fast the server runs | |
| `stop` | stops the server | |

Players can be given as:

- a name such as `Player_1`. Upper and lower case do not matter;
- a UUID;
- `@s` for yourself, `@p` for the nearest player, `@r` for a random one, `@a` for all. `kill` also knows `@e` for everything and `@n` for the nearest. This needs the permission `server.selectors`.

Places are three numbers. `~` means your own position, so `~ ~5 ~` is five blocks above you. `^` follows your view: `^ ^ ^3` is three blocks in front of you. Times are ticks, or have a unit: `30s` are seconds and `2d` are days in the game.

`time set day` goes on to the next morning, so the number of days never gets smaller. `time set 1000` sets exactly this number.

## Roles

A role is a list of permissions in the section `[roles]` of `server.toml`:

```toml
[roles]
default = ["server.join", "command.help", "command.list", "command.msg"]
moderator = ["server.feedback", "command.kick", "command.ban", "command.pardon", "command.banlist"]
builder = ["command.gamemode", "command.teleport", "command.time"]
admin = ["*"]
```

- Everybody has the role `default`. A player can have any number of other roles and may do what one of them allows.
- `command.NAME` allows a command with all its other names, so `command.msg` also allows `/tell` and `/w`. `command.*` allows all commands and `*` everything.
- The roles `default`, `moderator` and `admin` always exist. A line in the file replaces the whole role.
- Restart the server after a change. A warning in the log tells about permissions that do not exist.

| Permission | Meaning |
| --- | --- |
| `command.NAME` | the command `/NAME` |
| `server.join` | to be on the server |
| `server.selectors` | `@a`, `@e` and the others |
| `server.feedback` | to see what others change with commands |
| `server.spam` | no limit for messages and commands |

A command without permission behaves as if it did not exist. The server checks every command itself, no matter what the client shows.

Nobody can give or take a role that contains more than they may do themselves. Nobody can kick or ban a player with such a role either.

### Only some players may join

Remove `server.join` from `default` and give it to another role:

```toml
[roles]
default = ["command.help", "command.list", "command.msg"]
member = ["server.join"]
```

After a restart, `role add NAME member` lets a player in. Bans count for everybody, also for members.

## The file `players.toml`

The server keeps the roles and bans in `players.toml` in the directory in which it was started, and writes it after every change. Include it in your backups. Only edit it while the server is stopped. If the file has a mistake, the server does not start and shows the line, so that no ban gets lost.

A ban belongs to the UUID of the account. It stays when the player changes the name. **Without verified accounts bans and roles do not protect anything**, because everybody can join under any name.

## Differences from vanilla

- There are only the commands above. Command blocks and functions do not exist.
- There is no level from 1 to 4. The files `ops.json`, `whitelist.json` and `banned-players.json` are not read.
- IP addresses cannot be banned, and bans do not end by themselves.
- Selectors have no options, so `@a[distance=..5]` does not work.
- Items cannot be given with components, i.e. with enchantments or names.
- `/tp` only moves players and does not know `facing`.
- `/setworldspawn` does not set the direction in which players look.
- `/time` only knows the clock of the overworld and the four times of the day above.
