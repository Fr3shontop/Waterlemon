# NBT

NBT is the binary format of world files and of some packet fields, e.g. texts. The `waterlemon-nbt` crate reads and writes it. The facts below come from the official 26.3 classes in `net.minecraft.nbt`. [Data sources](data-sources.md) describes how to obtain them.

## Format

All numbers are big-endian. A tag in a packet is its type, followed by its value:

| Type | Name | Value |
| ---: | --- | --- |
| 0 | End | nothing; instead of a tag it means that there is none |
| 1 | Byte | 1 byte, signed |
| 2 | Short | 2 bytes |
| 3 | Int | 4 bytes |
| 4 | Long | 8 bytes |
| 5 | Float | 4 bytes |
| 6 | Double | 8 bytes |
| 7 | Byte array | length: int, bytes |
| 8 | String | length in bytes: unsigned short, modified UTF-8 |
| 9 | List | type of the elements: byte, count: int, values without their types |
| 10 | Compound | for every entry its type, name (string) and value; then a zero byte |
| 11 | Int array | length: int, ints |
| 12 | Long array | length: int, longs |

The root of a file is a compound with a name between its type and its value. Vanilla writes an empty name and ignores the name when it reads (`NbtIo`).

**Lists with different types.** The format has one type for all elements. If they differ, vanilla writes a list of compounds and wraps every other element in a compound with a single entry under an empty name. Compounds that already look like that are wrapped too. Reading removes the wrappers (`ListTag`).

**Modified UTF-8** encodes every UTF-16 unit separately. Characters above U+FFFF take 6 bytes instead of 4, and the null character takes 2.

## Limits

| Limit | Value |
| --- | --- |
| Nesting of lists and compounds | 512 levels, for reading and writing |
| String | 65,535 bytes |
| Size of the whole tag | chosen by the caller; vanilla allows 2 MiB for most packets |

The size is not the number of bytes. Vanilla estimates the memory that the tags need (`NbtAccounter`), e.g. 36 bytes for a list and 4 more for each element, and Waterlemon counts exactly the same. The count of a list or an array is checked before any memory is reserved for it.

The memory that Waterlemon really uses is higher. In the worst cases that we measured, a packet of 100 to 160 KB that just fits into the limit of 2 MiB needed 12 MiB for a moment.

Reading or writing the deepest nesting needs about 350 KiB of stack in a release build and 650 KiB in a debug build. A test makes sure that it fits into 1 MiB, the size of the main thread on Windows. Cloning such a tag needs almost 1 MiB in a debug build.

## Differences from vanilla

- A string with half of a surrogate pair is rejected. Java strings can contain it, Rust strings cannot.
- Writing a string that is too long is an error. In files, vanilla replaces it with an empty string.
- The entries of a compound are written in the order of their names. In vanilla the order is not defined.

Compressed files belong to the stage that saves the world. The text form of NBT (SNBT) is not supported.

## Checks

- The official `NbtIo` class wrote the bytes in the tests and `NbtAccounter` counted their size.
- Vanilla and Waterlemon read 40,000 randomly damaged tags, half of them with a random size limit. Both accepted 14,385 with the same value and both rejected 25,594. The other 21 contain half of a surrogate pair.
- Both read the same values from all 1511 structures of the official server, 45 MB in total.
- Vanilla read everything that Waterlemon wrote in these two checks and got the same values.
