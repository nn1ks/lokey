//! # Feature flags
//!
#![doc = document_features::document_features!(feature_label = r#"<span class="stab portability"><code>{feature}</code></span>"#)]
//!

#![no_std]
#![cfg_attr(docsrs, feature(doc_cfg))]

#[cfg(feature = "component")]
mod component;
pub mod protocol;
#[cfg(feature = "usb")]
pub mod usb;
mod util;

use arrayvec::ArrayVec;
use capnp::message::{Builder, ReaderOptions, SingleSegmentAllocator, TypedReader};
use capnp::serialize::{NoAllocSliceSegments, read_message_no_alloc};
#[cfg(feature = "component")]
pub use component::OdynCore;
use util::declare_const_for_feature_group;

declare_const_for_feature_group!(
    MAX_PAYLOAD_SIZE,
    default = 32,
    [
        ("max-payload-size-64", 64),
        ("max-payload-size-128", 128),
        ("max-payload-size-256", 256),
        ("max-payload-size-512", 512),
        ("max-payload-size-1024", 1024),
    ]
);

pub const MAX_MESSAGE_SIZE: usize = MAX_PAYLOAD_SIZE + 16;

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    any(feature = "component", feature = "usb"),
    derive(lokey::external::ExternalMessage)
)]
pub struct Message {
    pub sequence_number: u32,
    pub id: u32,
    pub payload: ArrayVec<u8, MAX_PAYLOAD_SIZE>,
}

impl Message {
    pub fn encode(&self) -> capnp::Result<ArrayVec<u8, MAX_MESSAGE_SIZE>> {
        encode::<protocol::message::Owned, MAX_MESSAGE_SIZE>(|builder| {
            builder.set_sequence_number(self.sequence_number);
            builder.set_id(self.id);
            builder.set_payload(&self.payload);
            Ok(())
        })
    }

    pub fn decode(data: &[u8]) -> capnp::Result<Self> {
        let mut buf = [0u8; MAX_MESSAGE_SIZE];
        let reader = decode::<protocol::message::Owned>(data, &mut buf)?;
        let root = reader.get()?;
        let payload = root.get_payload()?;
        Ok(Self {
            sequence_number: root.get_sequence_number(),
            id: root.get_id(),
            payload: ArrayVec::try_from(payload)
                .map_err(|_| capnp::Error::from_kind(capnp::ErrorKind::BufferNotLargeEnough))?,
        })
    }

    pub fn error_response(sequence_number: u32, error_code: u32) -> capnp::Result<Self> {
        let response = encode::<protocol::error_response::Owned, MAX_PAYLOAD_SIZE>(|builder| {
            builder.set_code(error_code);
            Ok(())
        })?;
        Ok(Self {
            sequence_number,
            id: protocol::message_id::ERROR_RESPONSE,
            payload: response,
        })
    }
}

/// Returns the total encoded size in bytes of the Cap'n Proto message at the start of `data`.
///
/// The size is read from the message's segment table, so this works on a partial message as long
/// as the segment table itself has been received. Returns `None` if `data` does not yet contain
/// enough bytes to read the segment table.
pub fn message_size(data: &[u8]) -> Option<usize> {
    // The first word contains the segment count minus one and the size of the first segment.
    let first_word = data.get(..8)?;
    let segment_count =
        (u32::from_le_bytes(first_word[..4].try_into().ok()?) as usize).checked_add(1)?;
    // The segment table is one u32 per segment plus the segment count, padded to a word.
    let segment_table_size = (segment_count.checked_add(2)? / 2).checked_mul(8)?;
    let segment_table = data.get(..segment_table_size)?;
    let mut total_words = 0usize;
    for i in 0..segment_count {
        let offset = (i + 1) * 4;
        let words = u32::from_le_bytes(segment_table[offset..offset + 4].try_into().ok()?) as usize;
        total_words = total_words.checked_add(words)?;
    }
    segment_table_size.checked_add(total_words.checked_mul(8)?)
}

struct ArrayVecWriter<const N: usize>(ArrayVec<u8, N>);

impl<const N: usize> capnp::io::Write for ArrayVecWriter<N> {
    fn write_all(&mut self, buf: &[u8]) -> capnp::Result<()> {
        self.0
            .try_extend_from_slice(buf)
            .map_err(|_| capnp::Error::from_kind(capnp::ErrorKind::BufferNotLargeEnough))
    }
}

pub fn encode<T, const N: usize>(
    build: impl for<'a> FnOnce(&mut T::Builder<'a>) -> capnp::Result<()>,
) -> capnp::Result<ArrayVec<u8, N>>
where
    T: capnp::traits::Owned,
{
    let mut segment = [0u8; N];
    let allocator = SingleSegmentAllocator::new(&mut segment);
    let mut capnp_message = Builder::new(allocator);
    {
        let mut root = capnp_message.init_root::<T::Builder<'_>>();
        build(&mut root)?;
    }

    let mut writer = ArrayVecWriter(ArrayVec::<u8, N>::new());
    capnp::serialize::write_message(&mut writer, &capnp_message)?;
    Ok(writer.0)
}

pub fn decode<'a, T>(
    data: &'a [u8],
    buf: &'a mut [u8],
) -> capnp::Result<TypedReader<NoAllocSliceSegments<'a>, T>>
where
    T: capnp::traits::Owned,
{
    let reader = read_message_no_alloc(data, buf, ReaderOptions::new())?;
    Ok(reader.into_typed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_size_matches_encoded_length() {
        let message = Message {
            sequence_number: 42,
            id: 7,
            payload: ArrayVec::try_from(&[1u8, 2, 3][..]).unwrap(),
        };
        let encoded = message.encode().unwrap();
        assert_eq!(message_size(&encoded), Some(encoded.len()));
    }

    #[test]
    fn message_size_returns_none_for_partial_header() {
        assert_eq!(message_size(&[]), None);
        assert_eq!(message_size(&[0u8; 7]), None);
    }

    #[test]
    fn message_size_handles_multiple_segments() {
        // Two segments of 1 and 2 words. The segment table is 16 bytes (12 bytes of entries
        // padded to a word).
        let mut data = [0u8; 16 + 8 + 16];
        data[0..4].copy_from_slice(&1u32.to_le_bytes()); // segment count - 1
        data[4..8].copy_from_slice(&1u32.to_le_bytes()); // segment 0: 1 word
        data[8..12].copy_from_slice(&2u32.to_le_bytes()); // segment 1: 2 words
        assert_eq!(message_size(&data), Some(16 + 3 * 8));
    }
}
