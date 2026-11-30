pub mod action_allocator;
mod allocator;
mod contains_entry;
mod layout;
mod message_handler;

pub use allocator::{ALLOCATOR_POOL_SIZE, AllocatedAction, Allocator};
pub use contains_entry::ContainsEntry;
use generic_array::GenericArray;
pub use layout::OdynLayout;
use lokey::storage::{BASE_TAG_SIZE, Entry};
use lokey_keyboard_odyn::protocol;

pub type ActionEntryId = u32;

pub type ActionId = u32;

/// Maps a key index to the action entry ID of its root action.
struct StoredRootActionEntry(ActionEntryId);

impl Entry for StoredRootActionEntry {
    type Size = typenum::U4;
    type TagParam = u16;

    const BASE_TAG: [u8; BASE_TAG_SIZE] = [0x00, 0x00, 0x10, 0x02];

    fn from_bytes(bytes: &GenericArray<u8, Self::Size>) -> Option<Self>
    where
        Self: Sized,
    {
        Some(Self(u32::from_be_bytes(bytes.into_array::<4>())))
    }

    fn to_bytes(&self) -> GenericArray<u8, Self::Size> {
        self.0.to_be_bytes().into()
    }
}

struct StoredHostLayout(protocol::HostLayout);

impl Entry for StoredHostLayout {
    type Size = typenum::U2;
    type TagParam = ();

    const BASE_TAG: [u8; BASE_TAG_SIZE] = [0x00, 0x00, 0x10, 0x01];

    fn from_bytes(bytes: &GenericArray<u8, Self::Size>) -> Option<Self>
    where
        Self: Sized,
    {
        let host_layout = match u16::from_be_bytes(bytes.into_array::<2>()) {
            0 => protocol::HostLayout::EnglishUs,
            1 => protocol::HostLayout::German,
            _ => return None,
        };
        Some(Self(host_layout))
    }

    fn to_bytes(&self) -> GenericArray<u8, Self::Size> {
        (self.0 as u16).to_be_bytes().into()
    }
}

const ACTION_ENTRY_BASE_TAG: [u8; BASE_TAG_SIZE] = [0x00, 0x00, 0x10, 0x11];

/// The action type of a stored action entry.
pub struct ActionEntryType {
    pub action_id: ActionId,
}

impl Entry for ActionEntryType {
    type Size = typenum::U4;
    type TagParam = ActionEntryId;

    const BASE_TAG: [u8; BASE_TAG_SIZE] = [0x00, 0x00, 0x10, 0x10];

    fn from_bytes(bytes: &GenericArray<u8, Self::Size>) -> Option<Self> {
        Some(Self {
            action_id: u32::from_be_bytes(bytes.into_array::<4>()),
        })
    }

    fn to_bytes(&self) -> GenericArray<u8, Self::Size> {
        self.action_id.to_be_bytes().into()
    }
}
