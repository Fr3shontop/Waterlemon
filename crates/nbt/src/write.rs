//! Writing data that every vanilla client and server can read.

use crate::{Compound, MAX_DEPTH, Tag, id, string};

/// Why a value cannot be written.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum WriteError {
    #[error("a string takes {0} bytes, the limit is 65535")]
    StringTooLong(usize),
    #[error("a list or an array has too many elements: {0}")]
    TooManyElements(usize),
    #[error("more than {MAX_DEPTH} levels of nesting")]
    TooDeep,
}

impl Tag {
    /// Appends the tag in the form used by packets.
    ///
    /// After an error, the output ends with an incomplete tag.
    pub fn write(&self, output: &mut Vec<u8>) -> Result<(), WriteError> {
        output.push(self.id());
        self.write_value(output, 0)
    }

    fn id(&self) -> u8 {
        match self {
            Self::Byte(_) => id::BYTE,
            Self::Short(_) => id::SHORT,
            Self::Int(_) => id::INT,
            Self::Long(_) => id::LONG,
            Self::Float(_) => id::FLOAT,
            Self::Double(_) => id::DOUBLE,
            Self::ByteArray(_) => id::BYTE_ARRAY,
            Self::String(_) => id::STRING,
            Self::List(_) => id::LIST,
            Self::Compound(_) => id::COMPOUND,
            Self::IntArray(_) => id::INT_ARRAY,
            Self::LongArray(_) => id::LONG_ARRAY,
        }
    }

    /// `depth` is the number of lists and compounds around the tag.
    fn write_value(&self, output: &mut Vec<u8>, depth: usize) -> Result<(), WriteError> {
        match self {
            Self::Byte(value) => output.extend(value.to_be_bytes()),
            Self::Short(value) => output.extend(value.to_be_bytes()),
            Self::Int(value) => output.extend(value.to_be_bytes()),
            Self::Long(value) => output.extend(value.to_be_bytes()),
            Self::Float(value) => output.extend(value.to_be_bytes()),
            Self::Double(value) => output.extend(value.to_be_bytes()),
            Self::ByteArray(bytes) => {
                write_count(bytes.len(), output)?;
                output.extend(bytes);
            }
            Self::String(text) => write_string(text, output)?,
            Self::List(elements) => write_list(elements, output, depth)?,
            Self::Compound(compound) => write_compound(compound, output, depth)?,
            Self::IntArray(values) => {
                write_count(values.len(), output)?;
                output.extend(values.iter().flat_map(|value| value.to_be_bytes()));
            }
            Self::LongArray(values) => {
                write_count(values.len(), output)?;
                output.extend(values.iter().flat_map(|value| value.to_be_bytes()));
            }
        }
        Ok(())
    }
}

/// Appends the root of an uncompressed file. Its name is empty, like in vanilla.
///
/// After an error, the output ends with an incomplete tag.
pub fn write_file(root: &Compound, output: &mut Vec<u8>) -> Result<(), WriteError> {
    output.push(id::COMPOUND);
    write_string("", output)?;
    write_compound(root, output, 0)
}

/// The binary form has one type for all elements. If they differ, the list
/// becomes a list of compounds and every other element is wrapped in a compound
/// under an empty name.
fn write_list(elements: &[Tag], output: &mut Vec<u8>, depth: usize) -> Result<(), WriteError> {
    let depth = enter(depth)?;
    let id = match elements {
        [] => id::END,
        [first, rest @ ..] if rest.iter().all(|tag| tag.id() == first.id()) => first.id(),
        _ => id::COMPOUND,
    };
    output.push(id);
    write_count(elements.len(), output)?;
    for element in elements {
        if id == id::COMPOUND && needs_wrapper(element) {
            write_entry("", element, output, enter(depth)?)?;
            output.push(id::END);
        } else {
            element.write_value(output, depth)?;
        }
    }
    Ok(())
}

/// Compounds that look like wrappers need one too, or reading would unwrap them.
fn needs_wrapper(element: &Tag) -> bool {
    match element {
        Tag::Compound(compound) => compound.len() == 1 && compound.contains_key(""),
        _ => true,
    }
}

fn write_compound(
    compound: &Compound,
    output: &mut Vec<u8>,
    depth: usize,
) -> Result<(), WriteError> {
    let depth = enter(depth)?;
    for (name, value) in compound {
        write_entry(name, value, output, depth)?;
    }
    output.push(id::END);
    Ok(())
}

fn write_entry(
    name: &str,
    value: &Tag,
    output: &mut Vec<u8>,
    depth: usize,
) -> Result<(), WriteError> {
    output.push(value.id());
    write_string(name, output)?;
    value.write_value(output, depth)
}

fn write_string(text: &str, output: &mut Vec<u8>) -> Result<(), WriteError> {
    let bytes = string::encode(text);
    let length = u16::try_from(bytes.len()).map_err(|_| WriteError::StringTooLong(bytes.len()))?;
    output.extend(length.to_be_bytes());
    output.extend(bytes);
    Ok(())
}

fn write_count(count: usize, output: &mut Vec<u8>) -> Result<(), WriteError> {
    let count = i32::try_from(count).map_err(|_| WriteError::TooManyElements(count))?;
    output.extend(count.to_be_bytes());
    Ok(())
}

/// Returns the depth inside of a list or a compound.
fn enter(depth: usize) -> Result<usize, WriteError> {
    if depth < MAX_DEPTH {
        Ok(depth + 1)
    } else {
        Err(WriteError::TooDeep)
    }
}
