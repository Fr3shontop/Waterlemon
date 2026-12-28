# Handshake and Status

How a client asks a server for its entry in the server list. This is the only part of the protocol that Waterlemon supports so far.

Packet IDs come from `packets.json`. Field layouts, limits and behavior were read from the official 26.3 classes. [Data sources](data-sources.md) describes how to obtain both.

## Framing and types

Every packet is a frame: the length of the payload as a VarInt, then the payload. The payload starts with the packet ID, also a VarInt, followed by the fields. The length takes at most 3 bytes and must not be 0 (`Varint21FrameDecoder`). Bytes left after the last field are an error (`PacketDecoder`).

| Type | Format | Class |
| --- | --- | --- |
| VarInt | 1 to 5 bytes with 7 bits each, least significant first; bits over 32 are dropped | `VarInt` |
| String (n) | length in bytes as a VarInt, then UTF-8; at most n UTF-16 units and 3n bytes | `Utf8String` |
| Unsigned short, long | 2 and 8 bytes, big-endian | `FriendlyByteBuf` |

## Packets

| State | Direction | ID | Name | Fields | Class |
| --- | --- | ---: | --- | --- | --- |
| `handshake` | serverbound | 0 | `intention` | protocol version: VarInt, host name: String (255), port: unsigned short, intent: VarInt | `ClientIntentionPacket` |
| `status` | serverbound | 0 | `status_request` | none | `ServerboundStatusRequestPacket` |
| `status` | serverbound | 1 | `ping_request` | time: long | `ServerboundPingRequestPacket` |
| `status` | clientbound | 0 | `status_response` | JSON: String (32767) | `ClientboundStatusResponsePacket` |
| `status` | clientbound | 1 | `pong_response` | time: long | `ClientboundPongResponsePacket` |

The intent is 1 for Status, 2 for Login and 3 for Transfer (`ClientIntent`).

### Status JSON

The class `ServerStatus` defines these fields:

| Field | Meaning | Waterlemon |
| --- | --- | --- |
| `version.name`, `version.protocol` | version of the server; the client compares the protocol number with its own | 26.3 and 777 |
| `players.max`, `players.online` | player counts | 0 and 0, because nobody can join yet |
| `players.sample` | optional list of players | not sent |
| `description` | a text component; a plain string is enough | `status.motd` from the configuration |
| `favicon` | optional icon | not sent |
| `enforcesSecureChat` | optional, `false` by default | not sent |

## Flow

1. The client sends `intention` with intent 1 and both sides switch to the Status state.
2. The server answers the first `status_request`. A second one ends the connection.
3. The server answers `ping_request` with the same time and disconnects. This also works without a status request.

This follows `ServerHandshakePacketListenerImpl` and `ServerStatusPacketListenerImpl`.

## Limits

Waterlemon is stricter than vanilla where a real client cannot notice it.

| Limit | Vanilla | Waterlemon |
| --- | --- | --- |
| Packet length in these states | 2097151 bytes | 1024 bytes; the largest valid packet has 787 |
| Time | 30 seconds without receiving data | 30 seconds for the whole connection |
| Invalid UTF-8 | replaced with U+FFFD | the connection ends |

At most 256 clients are served at the same time. Further ones wait in the queue of the operating system. There is no limit per address yet, so a single computer can occupy all slots.

## Not supported yet

- Login and Transfer: the server closes the connection without a message. This is planned for Stage 3.
- The older query format handled in vanilla by `LegacyQueryHandler`.

## Verification

On 2026-12-28 the server was queried by the official 26.3 networking code, started with `Connection.initiateServerboundStatusConnection`. It decoded the status, found the protocol number equal to its own and received a pong with the right time. The packets used in the tests were captured from the same code.

The complete game has not been used for a test yet. To try it, start the server, open Minecraft 26.3 on the same computer and add a server with the address `localhost`.
