//! Reads and writes NBT. The official 26.3 `NbtIo` class wrote the constants
//! and counted the sizes.
#![allow(clippy::expect_used)]

use proptest::prelude::*;
use waterlemon_nbt::{Compound, ReadError, Tag, WriteError, read_file, write_file};

/// The vanilla limit for packets.
const LIMIT: usize = 2 * 1024 * 1024;

const EVERY_TYPE: &[u8] = b"\x0A\x00\x00\
    \x01\x00\x01a\xFF\
    \x02\x00\x01b\xFF\xFE\
    \x03\x00\x01c\xFF\xFF\xFF\xFD\
    \x04\x00\x01d\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFC\
    \x05\x00\x01e\x3F\xC0\x00\x00\
    \x06\x00\x01f\xC0\x02\x00\x00\x00\x00\x00\x00\
    \x07\x00\x01g\x00\x00\x00\x02\x01\xFF\
    \x08\x00\x01h\x00\x0Ea\xC0\x80\xC3\xB3\xE2\x82\xAC\xED\xA0\xBD\xED\xB8\x80\
    \x09\x00\x01i\x03\x00\x00\x00\x02\x00\x00\x00\x01\x00\x00\x00\x02\
    \x0A\x00\x01j\x01\x00\x01a\x01\x00\
    \x0B\x00\x01k\x00\x00\x00\x02\x00\x00\x00\x01\xFF\xFF\xFF\xFF\
    \x0C\x00\x01l\x00\x00\x00\x02\x00\x00\x00\x00\x00\x00\x00\x01\xFF\xFF\xFF\xFF\xFF\xFF\xFF\xFF\
    \x00";

fn every_type() -> Compound {
    compound([
        ("a", Tag::Byte(-1)),
        ("b", Tag::Short(-2)),
        ("c", Tag::Int(-3)),
        ("d", Tag::Long(-4)),
        ("e", Tag::Float(1.5)),
        ("f", Tag::Double(-2.25)),
        ("g", Tag::ByteArray(vec![1, 0xFF])),
        ("h", Tag::String("a\0ó€😀".into())),
        ("i", Tag::List(vec![Tag::Int(1), Tag::Int(2)])),
        ("j", Tag::Compound(compound([("a", Tag::Byte(1))]))),
        ("k", Tag::IntArray(vec![1, -1])),
        ("l", Tag::LongArray(vec![1, -1])),
    ])
}

fn compound<const N: usize>(entries: [(&str, Tag); N]) -> Compound {
    entries.map(|(name, tag)| (name.to_owned(), tag)).into()
}

fn read(mut bytes: &[u8]) -> Result<Option<Tag>, ReadError> {
    Tag::read(&mut bytes, LIMIT)
}

fn write(tag: &Tag) -> Vec<u8> {
    let mut bytes = Vec::new();
    tag.write(&mut bytes).expect("a small value");
    bytes
}

/// `count` lists inside each other, in the form used by packets.
fn nested_lists(count: usize) -> Vec<u8> {
    [
        &[9][..],
        &b"\x09\x00\x00\x00\x01".repeat(count - 1),
        &[0; 5],
    ]
    .concat()
}

#[test]
fn every_type_matches_vanilla() {
    let mut input = EVERY_TYPE;
    assert_eq!(read_file(&mut input, LIMIT), Ok(every_type()));
    assert_eq!(input, b"");

    let mut output = Vec::new();
    write_file(&every_type(), &mut output).expect("a small value");
    assert_eq!(output, EVERY_TYPE);
}

#[test]
fn tags_in_packets_match_vanilla() {
    let one = || Tag::Int(1);
    let wrapper = || Tag::Compound(compound([("", one())]));
    for (bytes, tag) in [
        (&b"\x08\x00\x02hi"[..], Tag::String("hi".into())),
        (b"\x09\x00\x00\x00\x00\x00", Tag::List(vec![])),
        (
            b"\x09\x09\x00\x00\x00\x02\x00\x00\x00\x00\x00\x03\x00\x00\x00\x01\x00\x00\x00\x01",
            Tag::List(vec![Tag::List(vec![]), Tag::List(vec![one()])]),
        ),
        // Elements with different types are wrapped in compounds.
        (
            b"\x09\x0A\x00\x00\x00\x04\
            \x03\x00\x00\x00\x00\x00\x01\x00\
            \x08\x00\x00\x00\x01x\x00\
            \x00\
            \x0A\x00\x00\x03\x00\x00\x00\x00\x00\x01\x00\x00",
            Tag::List(vec![
                one(),
                Tag::String("x".into()),
                Tag::Compound(Compound::new()),
                wrapper(),
            ]),
        ),
        // A compound that looks like a wrapper is wrapped as well.
        (
            b"\x09\x0A\x00\x00\x00\x02\
            \x03\x00\x01a\x00\x00\x00\x01\x00\
            \x0A\x00\x00\x03\x00\x00\x00\x00\x00\x01\x00\x00",
            Tag::List(vec![Tag::Compound(compound([("a", one())])), wrapper()]),
        ),
    ] {
        assert_eq!(read(bytes), Ok(Some(tag.clone())));
        assert_eq!(write(&tag), bytes);
    }
}

#[test]
fn absent_tag_is_a_single_zero() {
    let mut input = &[0, 1, 2][..];

    assert_eq!(Tag::read(&mut input, LIMIT), Ok(None));

    assert_eq!(input, [1, 2], "the rest of the packet stays");
}

#[test]
fn last_of_equal_names_wins_like_in_vanilla() {
    let tag = read(b"\x0A\x01\x00\x01a\x01\x01\x00\x01a\x02\x00");

    assert_eq!(
        tag,
        Ok(Some(Tag::Compound(compound([("a", Tag::Byte(2))]))))
    );
}

#[test]
fn incomplete_data_is_rejected() {
    for length in 0..EVERY_TYPE.len() {
        let result = read_file(&mut &EVERY_TYPE[..length], LIMIT);
        assert_eq!(result, Err(ReadError::Truncated), "{length} bytes");
    }
}

#[test]
fn invalid_data_is_rejected() {
    for (name, bytes, error) in [
        ("unknown type", &[13][..], ReadError::UnknownType(13)),
        (
            "list without a type",
            &[9, 0, 0, 0, 0, 1],
            ReadError::UnknownType(0),
        ),
        (
            "negative list",
            &[9, 1, 0xFF, 0xFF, 0xFF, 0xFF],
            ReadError::NegativeLength(-1),
        ),
        (
            "negative array",
            &[7, 0x80, 0, 0, 0],
            ReadError::NegativeLength(i32::MIN),
        ),
        (
            "4-byte UTF-8",
            &[8, 0, 4, 0xF0, 0x9F, 0x98, 0x80],
            ReadError::InvalidString,
        ),
        (
            "lone continuation",
            &[8, 0, 1, 0x80],
            ReadError::InvalidString,
        ),
        (
            "missing continuation",
            &[8, 0, 2, 0xC3, b'a'],
            ReadError::InvalidString,
        ),
        (
            "cut character",
            &[8, 0, 2, 0xE2, 0x82],
            ReadError::InvalidString,
        ),
        (
            "half of a surrogate pair",
            &[8, 0, 3, 0xED, 0xA0, 0xBD],
            ReadError::InvalidString,
        ),
    ] {
        assert_eq!(read(bytes), Err(error), "{name}");
    }

    let string_root = read_file(&mut &b"\x08\x00\x00\x00\x00"[..], LIMIT);
    assert_eq!(string_root, Err(ReadError::RootNotCompound));
}

#[test]
fn size_limit_counts_like_vanilla() {
    for (bytes, size) in [(EVERY_TYPE, 1252), (&b"\x0A\x00\x00\x00"[..], 48)] {
        assert_eq!(read_file(&mut &*bytes, size).err(), None);
        assert_eq!(
            read_file(&mut &*bytes, size - 1),
            Err(ReadError::TooLarge { max: size - 1 })
        );
    }
}

#[test]
fn declared_length_does_not_reserve_memory() {
    // Lists of bytes, and arrays of bytes, ints and longs with 2^31 - 1 elements.
    for start in [&[9, 1][..], &[7], &[11], &[12]] {
        let bytes = [start, &[0x7F, 0xFF, 0xFF, 0xFF]].concat();
        assert_eq!(read(&bytes), Err(ReadError::TooLarge { max: LIMIT }));
        assert_eq!(
            Tag::read(&mut &*bytes, usize::MAX),
            Err(ReadError::Truncated)
        );
    }
}

#[test]
fn nesting_is_limited_to_512_levels() {
    let deepest = nested_lists(512);
    let tag = read(&deepest)
        .expect("the limit is not exceeded")
        .expect("a list");
    assert_eq!(write(&tag), deepest);
    assert_eq!(read(&nested_lists(513)), Err(ReadError::TooDeep));

    let too_deep = Tag::List(vec![tag]);
    assert_eq!(too_deep.write(&mut Vec::new()), Err(WriteError::TooDeep));
}

#[test]
fn deepest_nesting_fits_on_the_stack() {
    let compounds = [&[10][..], &b"\x0A\x00\x01a".repeat(511), &[0; 512]].concat();
    for bytes in [nested_lists(512), compounds] {
        // The size of the main thread on Windows. Other threads have more.
        let thread = std::thread::Builder::new().stack_size(1024 * 1024);
        let handle = thread.spawn(move || {
            let tag = read(&bytes)
                .expect("the limit is not exceeded")
                .expect("a tag");
            assert_eq!(write(&tag), bytes);
        });
        handle.expect("a thread").join().expect("no overflow");
    }
}

#[test]
fn hidden_wrappers_count_as_levels() {
    // 509 lists, the mixed one, a wrapper and the inner list: 512 levels.
    let mixed = |inner| Tag::List(vec![Tag::Byte(1), inner]);
    let mut tag = mixed(Tag::List(vec![]));
    for _ in 0..509 {
        tag = Tag::List(vec![tag]);
    }

    let bytes = write(&tag);
    assert_eq!(read(&bytes), Ok(Some(tag.clone())));

    let too_deep = Tag::List(vec![tag]);
    assert_eq!(too_deep.write(&mut Vec::new()), Err(WriteError::TooDeep));
}

#[test]
fn string_that_does_not_fit_is_an_error() {
    let longest = Tag::String("€".repeat(21_845));
    assert_eq!(read(&write(&longest)), Ok(Some(longest)));

    let too_long = Tag::String("€".repeat(21_846));
    assert_eq!(
        too_long.write(&mut Vec::new()),
        Err(WriteError::StringTooLong(65_538))
    );
}

fn any_tag() -> impl Strategy<Value = Tag> {
    let name = prop_oneof![Just(String::new()), any::<String>()];
    let value = prop_oneof![
        any::<i8>().prop_map(Tag::Byte),
        any::<i16>().prop_map(Tag::Short),
        any::<i32>().prop_map(Tag::Int),
        any::<i64>().prop_map(Tag::Long),
        any::<i16>().prop_map(|number| Tag::Float(number.into())),
        any::<i32>().prop_map(|number| Tag::Double(number.into())),
        any::<Vec<u8>>().prop_map(Tag::ByteArray),
        any::<String>().prop_map(Tag::String),
        any::<Vec<i32>>().prop_map(Tag::IntArray),
        any::<Vec<i64>>().prop_map(Tag::LongArray),
    ];
    value.prop_recursive(4, 64, 8, move |tag| {
        prop_oneof![
            prop::collection::vec(tag.clone(), 0..8).prop_map(Tag::List),
            prop::collection::btree_map(name.clone(), tag, 0..4).prop_map(Tag::Compound),
        ]
    })
}

proptest! {
    #[test]
    fn written_tags_are_read_back(tag in any_tag()) {
        let bytes = write(&tag);
        let mut input = &*bytes;

        prop_assert_eq!(Tag::read(&mut input, usize::MAX), Ok(Some(tag)));
        prop_assert_eq!(input, b"");
    }

    #[test]
    fn arbitrary_bytes_never_cause_a_panic(
        bytes in prop::collection::vec(prop_oneof![0..13_u8, any::<u8>()], 0..128),
    ) {
        if let Ok(Some(tag)) = read(&bytes) {
            prop_assert_eq!(read(&write(&tag)), Ok(Some(tag)));
        }
    }
}
