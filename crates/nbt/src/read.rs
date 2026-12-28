//! Reading data that may be damaged or malicious.

use crate::{Compound, MAX_DEPTH, Tag, id, string};

/// Why data is not valid NBT.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    #[error("the data ends too early")]
    Truncated,
    #[error("unknown tag type {0}")]
    UnknownType(u8),
    #[error("negative length {0}")]
    NegativeLength(i32),
    #[error("a string is not valid modified UTF-8")]
    InvalidString,
    #[error("more than {MAX_DEPTH} levels of nesting")]
    TooDeep,
    #[error("the data is larger than the limit of {max} bytes")]
    TooLarge { max: usize },
    #[error("the root is not a compound")]
    RootNotCompound,
}

impl Tag {
    /// Reads a tag in the form used by packets and leaves the rest of the input.
    ///
    /// Returns `None` for an absent tag. `max_size` limits the memory that the
    /// tag needs in vanilla, which is several times more than its bytes. Vanilla
    /// allows 2 MiB for most packets.
    pub fn read(input: &mut &[u8], max_size: usize) -> Result<Option<Self>, ReadError> {
        let mut reader = Reader::new(input, max_size);
        match reader.bytes()? {
            [id::END] => Ok(None),
            [id] => reader.tag(id, 0).map(Some),
        }
    }
}

/// Reads the root of an uncompressed file and leaves the rest of the input.
///
/// Ignores the name of the root, like vanilla. For `max_size` see [`Tag::read`].
pub fn read_file(input: &mut &[u8], max_size: usize) -> Result<Compound, ReadError> {
    let mut reader = Reader::new(input, max_size);
    let [id] = reader.bytes()?;
    if id != id::COMPOUND {
        return Err(ReadError::RootNotCompound);
    }
    let name_length = u16::from_be_bytes(reader.bytes()?);
    reader.slice(name_length.into())?;
    reader.compound(0)
}

struct Reader<'a, 'b> {
    input: &'b mut &'a [u8],
    max_size: usize,
    /// The part of `max_size` that is left.
    budget: usize,
}

/// The sizes passed to `spend` are the ones from the vanilla `NbtAccounter`.
/// `depth` is the number of lists and compounds around a tag.
impl<'a, 'b> Reader<'a, 'b> {
    fn new(input: &'b mut &'a [u8], max_size: usize) -> Self {
        Self {
            input,
            max_size,
            budget: max_size,
        }
    }

    fn tag(&mut self, id: u8, depth: usize) -> Result<Tag, ReadError> {
        match id {
            id::LIST => self.list(depth).map(Tag::List),
            id::COMPOUND => self.compound(depth).map(Tag::Compound),
            _ => self.leaf(id),
        }
    }

    /// Reads a tag that contains no other tags. Separate from [`Self::tag`],
    /// because its variables would take stack space on every level of nesting.
    fn leaf(&mut self, id: u8) -> Result<Tag, ReadError> {
        Ok(match id {
            id::BYTE => Tag::Byte(i8::from_be_bytes(self.number(9)?)),
            id::SHORT => Tag::Short(i16::from_be_bytes(self.number(10)?)),
            id::INT => Tag::Int(i32::from_be_bytes(self.number(12)?)),
            id::LONG => Tag::Long(i64::from_be_bytes(self.number(16)?)),
            id::FLOAT => Tag::Float(f32::from_be_bytes(self.number(12)?)),
            id::DOUBLE => Tag::Double(f64::from_be_bytes(self.number(16)?)),
            id::BYTE_ARRAY => Tag::ByteArray(self.array::<1>()?.as_flattened().to_vec()),
            id::STRING => Tag::String(self.string(36)?),
            id::INT_ARRAY => Tag::IntArray(
                self.array()?
                    .iter()
                    .copied()
                    .map(i32::from_be_bytes)
                    .collect(),
            ),
            id::LONG_ARRAY => Tag::LongArray(
                self.array()?
                    .iter()
                    .copied()
                    .map(i64::from_be_bytes)
                    .collect(),
            ),
            _ => return Err(ReadError::UnknownType(id)),
        })
    }

    fn list(&mut self, depth: usize) -> Result<Vec<Tag>, ReadError> {
        let depth = enter(depth)?;
        self.spend(36)?;
        let [id] = self.bytes()?;
        let count = self.count()?;
        self.spend(count.saturating_mul(4))?;
        // Grows while reading, because the count may be a lie.
        let mut elements = Vec::new();
        for _ in 0..count {
            elements.push(without_wrapper(self.tag(id, depth)?));
        }
        Ok(elements)
    }

    fn compound(&mut self, depth: usize) -> Result<Compound, ReadError> {
        let depth = enter(depth)?;
        self.spend(48)?;
        let mut compound = Compound::new();
        loop {
            let [id] = self.bytes()?;
            if id == id::END {
                return Ok(compound);
            }
            let name = self.string(28)?;
            let value = self.tag(id, depth)?;
            if compound.insert(name, value).is_none() {
                self.spend(36)?;
            }
        }
    }

    fn number<const N: usize>(&mut self, size: usize) -> Result<[u8; N], ReadError> {
        self.spend(size)?;
        self.bytes()
    }

    /// Returns the bytes of every element.
    fn array<const N: usize>(&mut self) -> Result<&'a [[u8; N]], ReadError> {
        self.spend(24)?;
        let count = self.count()?;
        let length = count.saturating_mul(N);
        self.spend(length)?;
        Ok(self.slice(length)?.as_chunks().0)
    }

    fn string(&mut self, size: usize) -> Result<String, ReadError> {
        self.spend(size)?;
        let length = u16::from_be_bytes(self.bytes()?);
        let text = string::decode(self.slice(length.into())?).ok_or(ReadError::InvalidString)?;
        self.spend(2 * text.encode_utf16().count())?;
        Ok(text)
    }

    fn count(&mut self) -> Result<usize, ReadError> {
        let count = i32::from_be_bytes(self.bytes()?);
        usize::try_from(count).map_err(|_| ReadError::NegativeLength(count))
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], ReadError> {
        let (bytes, rest) = self.input.split_first_chunk().ok_or(ReadError::Truncated)?;
        *self.input = rest;
        Ok(*bytes)
    }

    fn slice(&mut self, length: usize) -> Result<&'a [u8], ReadError> {
        self.input.split_off(..length).ok_or(ReadError::Truncated)
    }

    fn spend(&mut self, size: usize) -> Result<(), ReadError> {
        self.budget = self
            .budget
            .checked_sub(size)
            .ok_or(ReadError::TooLarge { max: self.max_size })?;
        Ok(())
    }
}

/// Returns the depth inside of a list or a compound.
fn enter(depth: usize) -> Result<usize, ReadError> {
    if depth < MAX_DEPTH {
        Ok(depth + 1)
    } else {
        Err(ReadError::TooDeep)
    }
}

/// Undoes what the writer does with lists of different types.
fn without_wrapper(element: Tag) -> Tag {
    match element {
        Tag::Compound(mut compound) if compound.len() == 1 => match compound.remove("") {
            Some(value) => value,
            None => Tag::Compound(compound),
        },
        _ => element,
    }
}
