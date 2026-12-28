//! Splitting a byte stream into packets.
#![allow(clippy::expect_used)]

use waterlemon_protocol::frame::{self, Frame, FrameError, MAX_LENGTH};

#[test]
fn returns_the_first_frame_and_the_remaining_bytes() {
    let received = [2, 10, 11, 1, 20];

    assert_eq!(
        frame::split(&received, 8),
        Ok(Some(Frame {
            payload: &[10, 11],
            rest: &[1, 20]
        }))
    );
}

#[test]
fn waits_for_the_rest_of_an_incomplete_frame() {
    for received in [&[][..], &[0x80], &[2], &[2, 10]] {
        assert_eq!(frame::split(received, 300), Ok(None), "{received:x?}");
    }
}

#[test]
fn rejects_a_long_frame_before_its_content_arrives() {
    assert_eq!(frame::split(&[8], 8), Ok(None));
    assert_eq!(
        frame::split(&[9], 8),
        Err(FrameError::TooLong { length: 9, max: 8 })
    );
}

#[test]
fn rejects_an_empty_frame_and_an_overlong_prefix() {
    assert_eq!(frame::split(&[0], 8), Err(FrameError::Empty));
    assert_eq!(
        frame::split(&[0x80, 0x80, 0x80], 8),
        Err(FrameError::PrefixTooLong)
    );
}

#[test]
fn encoded_payload_is_preceded_by_its_length() {
    let payload = [7; 300];

    let encoded = frame::encode(&payload).expect("a short payload");

    assert_eq!(encoded[..2], [0xAC, 0x02]);
    assert_eq!(encoded[2..], payload);
}

#[test]
fn payload_that_does_not_fit_in_the_prefix_cannot_be_encoded() {
    assert!(frame::encode(&vec![0; MAX_LENGTH]).is_ok());
    assert_eq!(
        frame::encode(&vec![0; MAX_LENGTH + 1]),
        Err(FrameError::TooLong {
            length: MAX_LENGTH + 1,
            max: MAX_LENGTH
        })
    );
}
