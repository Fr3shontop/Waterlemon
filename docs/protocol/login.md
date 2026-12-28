# Login

How a player joins, from the handshake to the start of the Configuration state. After that Waterlemon disconnects the player with a message, because there is no world yet.

Framing, basic types and sources are the same as in [Handshake and Status](handshake-and-status.md).

## Sequence

| Step | Packet | Direction | Condition |
| ---: | --- | --- | --- |
| 1 | `intention` with the intent Login | serverbound | |
| 2 | `hello` | serverbound | |
| 3 | `hello` | clientbound | online mode only |
| 4 | `key`; everything after it is encrypted | serverbound | online mode only |
| 5 | `login_compression`; everything after it is compressed | clientbound | |
| 6 | `login_finished` | clientbound | |
| 7 | `login_acknowledged`; both sides switch to Configuration | serverbound | |

Between steps 4 and 5 the server asks Mojang about the player. A packet other than the expected one ends the connection.

## Packets

| State | Direction | ID | Name | Fields |
| --- | --- | ---: | --- | --- |
| `login` | clientbound | 0 | `login_disconnect` | reason: text component as JSON in a String |
| `login` | clientbound | 1 | `hello` | server ID: String (20), always empty; public key and challenge: byte arrays; should authenticate: boolean |
| `login` | clientbound | 2 | `login_finished` | profile ID: UUID, name: String (16), properties, session ID: UUID |
| `login` | clientbound | 3 | `login_compression` | threshold: VarInt |
| `login` | serverbound | 0 | `hello` | name: String (16), profile ID: UUID |
| `login` | serverbound | 1 | `key` | shared secret and challenge: byte arrays, both encrypted |
| `login` | serverbound | 3 | `login_acknowledged` | none |
| `configuration` | clientbound | 2 | `disconnect` | reason: text component as NBT |

- A byte array is preceded by its length as a VarInt.
- There are at most 16 properties. Each one has a name (64), a value (32767) and an optional signature (1024) preceded by a boolean.
- The session ID is created when the server starts and is the same for every player.
- The server never sends `custom_query` or `cookie_request`, so an answer to them is an error, as in vanilla.

## Encryption

1. The server creates an RSA key with 1024 bits at every start. The size is fixed by the protocol.
2. The client picks a random 16-byte secret and encrypts it and the 4-byte challenge with PKCS#1 v1.5.
3. The whole stream, including frame lengths, is encrypted with AES-128 in CFB8 mode. The secret is both the key and the initialization vector.

We use the `rsa` crate from version 0.10, because older ones leak information about the key through timing ([RUSTSEC-2023-0071](https://rustsec.org/advisories/RUSTSEC-2023-0071.html)). A wrong answer always ends the connection in the same way, without details. The type that holds the secret cannot be printed, so it cannot end up in a log.

## Compression

With compression enabled, a frame contains the uncompressed length as a VarInt and then the packet. The length is 0 for packets shorter than the threshold, which are not compressed. Longer ones use zlib. The threshold is 256 bytes, the vanilla default.

The server checks the declared length before decompression and never decompresses more than that.

## Verification with Mojang

1. The address of the service comes from `https://discovery.minecraftservices.com/minecraft/client`, field `discovery.session.endpoints.verify.uri`. It is remembered until a request fails.
2. The server sends the player name as `username` and the hash as `serverId`.
3. Status 200 contains the real profile. Status 204 means that the player did not confirm joining this server. Anything else is a failure of the service.

The hash is SHA-1 of the secret and the public key, written as a signed hexadecimal number.

With `online_mode = false` nobody is verified and nothing is encrypted. The profile ID is then a hash of the name.

## Limits

| Limit | Waterlemon |
| --- | --- |
| Packet from the client, also after decompression | 1024 bytes |
| Whole connection, including verification | 30 seconds |
| Request to Mojang | 10 seconds and 256 KiB |
| Connections in total | 256 |
| Connections from one IPv4 address or IPv6 /64 network | 16 |

## Differences from vanilla

- An empty player name is refused.
- A login that takes too long is closed without a message.
- A protocol violation closes the connection without a message.
- Joining twice with the same account is not detected yet.
- `prevent-proxy-connections` does not exist.
- Transfers from other servers are refused, which is also the vanilla default.

## Checks

- The byte sequences in the tests were written by the official 26.3 classes.
- The official 26.3 networking code (`Connection` and the login packets) logged in, encrypted and compressed, up to Configuration. A local server played the role of Mojang and compared the hash with the one from the official code.
- The real Mojang service was asked about a name that did not join, and correctly did not confirm it.
- A login with a real account from the game itself **has not been checked yet**.
