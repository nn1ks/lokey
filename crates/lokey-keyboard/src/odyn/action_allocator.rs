use crate::Key;
use crate::action::{HoldTap, Layer, NoOp, Ordered, PerLayer, Sticky, Toggle, Unordered};
use crate::odyn::allocator::{AllocatedAction, Allocator};
use crate::odyn::{ACTION_ENTRY_BASE_TAG, ActionEntryId, ActionEntryType, ActionId};
use ekv::flash::Flash;
use embassy_time::Duration;
use generic_array::{ArrayLength, GenericArray};
use lokey::storage::{
    BASE_TAG_SIZE, DeserializeError, ReadTransaction, Storage, ValueDeserializeError,
};
use lokey_keyboard_odyn::protocol;
use lokey_layer::LayerId;
use lokey_odyn::MAX_PAYLOAD_SIZE;
use seq_macro::seq;

/// Error returned when allocating a stored action.
#[derive(Debug, Clone)]
pub enum ActionAllocatorError<E> {
    /// The action ID is not supported by this allocator.
    UnsupportedActionType,
    /// Failed to read the action entry payload from storage.
    Read(ekv::ReadError<E>),
    /// Failed to read or deserialize the action entry reference.
    Reference(ValueDeserializeError<ekv::ReadError<E>>),
    /// Failed to decode the stored action payload.
    Decode(capnp::Error),
    /// Failed to iterate the stored action entries.
    Cursor(DeserializeError<ekv::CursorError<E>>),
    /// The allocator is out of memory.
    OutOfMemory,
    /// The stored payload is invalid (e.g. mismatched list lengths or too many layers).
    InvalidPayload,
}

#[derive(Debug, Clone)]
pub(crate) enum NextActionEntryIdError<E> {
    Read(ekv::ReadError<E>),
    Cursor(DeserializeError<ekv::CursorError<E>>),
    /// No free action entry ID is left.
    Exhausted,
}

/// Shared context for allocating a stored action tree.
pub struct ActionAllocatorContext<'a, A: ActionAllocator, S: Storage> {
    /// The root allocator used to recursively allocate child actions.
    pub root_action_allocator: &'a A,
    /// The storage the action entries are read from.
    pub storage: &'a S,
    /// The memory allocator used to allocate the actions.
    pub allocator: &'static Allocator,
}

/// Allocates the action tree for a stored action entry.
pub trait ActionAllocator {
    /// Returns the action IDs this allocator supports.
    fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId>;

    /// Allocates the action for the given action ID and entry ID.
    fn allocate_stored_action<A: ActionAllocator, S: Storage>(
        &self,
        context: &ActionAllocatorContext<'_, A, S>,
        action_id: ActionId,
        action_entry_id: ActionEntryId,
    ) -> impl Future<
        Output = Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>>,
    >;
}

pub(crate) fn build_action_entry_key(action_entry_id: ActionEntryId) -> [u8; BASE_TAG_SIZE + 4] {
    let mut key = [0u8; BASE_TAG_SIZE + 4];
    key[..BASE_TAG_SIZE].copy_from_slice(&ACTION_ENTRY_BASE_TAG);
    key[BASE_TAG_SIZE..].copy_from_slice(&action_entry_id.to_be_bytes());
    key
}

/// Reads the stored payload of an action entry into a buffer.
async fn read_action_payload<S: Storage>(
    storage: &S,
    entry_id: ActionEntryId,
) -> Result<([u8; MAX_PAYLOAD_SIZE], usize), ActionAllocatorError<<S::Flash as Flash>::Error>> {
    let read_transaction = storage.read_transaction().await;
    let key = build_action_entry_key(entry_id);
    let mut value = [0u8; MAX_PAYLOAD_SIZE];
    let length = read_transaction
        .read_raw(&key, &mut value)
        .await
        .map_err(ActionAllocatorError::Read)?;
    Ok((value, length))
}

/// Returns the action entry ID a transparent entry resolves to.
///
/// This searches the stored `PerLayer` actions for one that references `transparent_entry_id` and
/// then walks down one layer at a time (`layer - 1`, `layer - 2`, ...). The walk stops at the first
/// non-transparent layer, or at a gap (a layer that is not part of the `PerLayer` action). Returns
/// `None` if no parent `PerLayer` action references the entry or if the walk hits a gap.
async fn find_transparent_target<S: Storage>(
    storage: &S,
    transparent_entry_id: ActionEntryId,
) -> Result<Option<ActionEntryId>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
    let read_transaction = storage.read_transaction().await;
    let mut cursor = read_transaction
        .read_all::<ActionEntryType>()
        .await
        .map_err(ActionAllocatorError::Read)?;
    while let Some((parent_entry_id, action_type)) =
        cursor.next().await.map_err(ActionAllocatorError::Cursor)?
    {
        if action_type.action_id != protocol::action_id::PER_LAYER {
            continue;
        }
        let (value, length) = read_action_payload(storage, parent_entry_id).await?;
        let mut buf = [0u8; MAX_PAYLOAD_SIZE];
        let reader =
            lokey_odyn::decode::<protocol::per_layer_action::Owned>(&value[..length], &mut buf)
                .map_err(ActionAllocatorError::Decode)?;
        let reader = reader.get().map_err(ActionAllocatorError::Decode)?;
        let action_entry_ids = reader
            .get_action_entry_ids()
            .map_err(ActionAllocatorError::Decode)?;
        let layers = reader.get_layers().map_err(ActionAllocatorError::Decode)?;
        let count = action_entry_ids.len();
        if count != layers.len() {
            continue;
        }
        let Some(index) = (0..count).find(|&i| action_entry_ids.get(i) == transparent_entry_id)
        else {
            continue;
        };
        let mut layer = layers.get(index);
        loop {
            if layer == 0 {
                return Ok(None);
            }
            layer -= 1;
            let Some(j) = (0..count).find(|&j| layers.get(j) == layer) else {
                return Ok(None);
            };
            let candidate_entry_id = action_entry_ids.get(j);
            let candidate_type = read_action_entry_type(candidate_entry_id, storage).await?;
            if candidate_type.action_id != protocol::action_id::TRANSPARENT {
                return Ok(Some(candidate_entry_id));
            }
        }
    }
    Ok(None)
}

/// Allocator for [`NoOp`] actions.
pub struct NoOpAllocator;

impl ActionAllocator for NoOpAllocator {
    fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId> {
        [protocol::action_id::NONE]
    }

    async fn allocate_stored_action<A: ActionAllocator, S: Storage>(
        &self,
        context: &ActionAllocatorContext<'_, A, S>,
        action_id: ActionId,
        action_entry_id: ActionEntryId,
    ) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
        if action_id != protocol::action_id::NONE {
            return Err(ActionAllocatorError::UnsupportedActionType);
        }
        // Verify that the entry exists.
        read_action_payload(context.storage, action_entry_id).await?;
        context
            .allocator
            .allocate_action(action_entry_id, NoOp)
            .ok_or(ActionAllocatorError::OutOfMemory)
    }
}

/// Allocator for [`Key`] actions.
pub struct KeyCodeAllocator;

impl ActionAllocator for KeyCodeAllocator {
    fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId> {
        [protocol::action_id::KEY_CODE]
    }

    async fn allocate_stored_action<A: ActionAllocator, S: Storage>(
        &self,
        context: &ActionAllocatorContext<'_, A, S>,
        action_id: ActionId,
        action_entry_id: ActionEntryId,
    ) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
        if action_id != protocol::action_id::KEY_CODE {
            return Err(ActionAllocatorError::UnsupportedActionType);
        }
        let (value, length) = read_action_payload(context.storage, action_entry_id).await?;
        let mut buf = [0u8; MAX_PAYLOAD_SIZE];
        let reader =
            lokey_odyn::decode::<protocol::key_code_action::Owned>(&value[..length], &mut buf)
                .map_err(ActionAllocatorError::Decode)?;
        let reader = reader.get().map_err(ActionAllocatorError::Decode)?;
        if reader
            .get_type()
            .map_err(|_| ActionAllocatorError::InvalidPayload)?
            != protocol::KeyCodeType::Keyboard
        {
            // TODO: support consumer key codes
            return Err(ActionAllocatorError::UnsupportedActionType);
        }
        let key = Key::from_hid_usage(reader.get_key_code())
            .ok_or(ActionAllocatorError::InvalidPayload)?;
        context
            .allocator
            .allocate_action(action_entry_id, key)
            .ok_or(ActionAllocatorError::OutOfMemory)
    }
}

/// Allocator for [`Layer`] actions.
pub struct LayerAllocator;

impl ActionAllocator for LayerAllocator {
    fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId> {
        [protocol::action_id::LAYER]
    }

    async fn allocate_stored_action<A: ActionAllocator, S: Storage>(
        &self,
        context: &ActionAllocatorContext<'_, A, S>,
        action_id: ActionId,
        action_entry_id: ActionEntryId,
    ) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
        if action_id != protocol::action_id::LAYER {
            return Err(ActionAllocatorError::UnsupportedActionType);
        }
        let (value, length) = read_action_payload(context.storage, action_entry_id).await?;
        let mut buf = [0u8; MAX_PAYLOAD_SIZE];
        let reader =
            lokey_odyn::decode::<protocol::layer_action::Owned>(&value[..length], &mut buf)
                .map_err(ActionAllocatorError::Decode)?;
        let reader = reader.get().map_err(ActionAllocatorError::Decode)?;
        let layer =
            u8::try_from(reader.get_layer()).map_err(|_| ActionAllocatorError::InvalidPayload)?;
        context
            .allocator
            .allocate_action(action_entry_id, Layer::new(LayerId(layer)))
            .ok_or(ActionAllocatorError::OutOfMemory)
    }
}

/// Builds a [`PerLayer`] action with exactly `N` layers.
fn build_per_layer<N: ArrayLength, E>(
    children: impl IntoIterator<Item = Option<AllocatedAction<'static>>>,
    layers: impl IntoIterator<Item = u32>,
    allocator: &'static Allocator,
    entry_id: ActionEntryId,
) -> Result<AllocatedAction<'static>, ActionAllocatorError<E>> {
    let actions = children
        .into_iter()
        .map(|child| child.expect("all children must be allocated"))
        .collect::<GenericArray<AllocatedAction<'static>, N>>();
    let layer_ids = layers
        .into_iter()
        .map(|layer| LayerId(layer as u8))
        .collect::<GenericArray<LayerId, N>>();
    let per_layer = PerLayer::new(actions, layer_ids);
    allocator
        .allocate_action(entry_id, per_layer)
        .ok_or(ActionAllocatorError::OutOfMemory)
}

/// Allocator for [`PerLayer`] actions.
pub struct PerLayerAllocator;

impl ActionAllocator for PerLayerAllocator {
    fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId> {
        [
            protocol::action_id::PER_LAYER,
            protocol::action_id::TRANSPARENT,
        ]
    }

    async fn allocate_stored_action<A: ActionAllocator, S: Storage>(
        &self,
        context: &ActionAllocatorContext<'_, A, S>,
        action_id: ActionId,
        action_entry_id: ActionEntryId,
    ) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
        if action_id == protocol::action_id::TRANSPARENT {
            return match find_transparent_target(context.storage, action_entry_id).await? {
                Some(target_entry_id) => allocate_entry(context, target_entry_id).await,
                None => context
                    .allocator
                    .allocate_action(action_entry_id, NoOp)
                    .ok_or(ActionAllocatorError::OutOfMemory),
            };
        }
        if action_id != protocol::action_id::PER_LAYER {
            return Err(ActionAllocatorError::UnsupportedActionType);
        }

        const MAX_NUM_LAYERS: usize = 10; // TODO

        // Read and decode the stored payload, copying the child IDs out so the read transaction
        // can be dropped before allocating the children.
        let (child_entry_ids, child_layers, count) = {
            let (value, length) = read_action_payload(context.storage, action_entry_id).await?;

            let mut buf = [0u8; MAX_PAYLOAD_SIZE];
            let reader =
                lokey_odyn::decode::<protocol::per_layer_action::Owned>(&value[..length], &mut buf)
                    .map_err(ActionAllocatorError::Decode)?;
            let reader = reader.get().map_err(ActionAllocatorError::Decode)?;
            let action_entry_ids = reader
                .get_action_entry_ids()
                .map_err(ActionAllocatorError::Decode)?;
            let layers = reader.get_layers().map_err(ActionAllocatorError::Decode)?;

            let count = action_entry_ids.len() as usize;
            if count != layers.len() as usize || count > MAX_NUM_LAYERS {
                return Err(ActionAllocatorError::InvalidPayload);
            }

            let mut child_entry_ids = [0u32; MAX_NUM_LAYERS];
            let mut child_layers = [0u32; MAX_NUM_LAYERS];
            for i in 0..count {
                child_entry_ids[i] = action_entry_ids.get(i as u32);
                child_layers[i] = layers.get(i as u32);
            }
            (child_entry_ids, child_layers, count)
        };

        let mut children: [Option<AllocatedAction<'static>>; MAX_NUM_LAYERS] =
            [const { None }; MAX_NUM_LAYERS];
        for i in 0..count {
            children[i] = Some(allocate_entry(context, child_entry_ids[i]).await?);
        }

        seq!(N in 0..=10 {
            match count {
                #(
                    N => build_per_layer::<typenum::U~N, _>(
                        children[..N].iter_mut().map(|child| child.take()),
                        child_layers[..N].iter().copied(),
                        context.allocator,
                        action_entry_id,
                    ),
                )*
                _ => unreachable!("count is checked against MAX_NUM_LAYERS"),
            }
        })
    }
}

/// Allocator for [`HoldTap`] actions.
pub struct HoldTapAllocator;

impl ActionAllocator for HoldTapAllocator {
    fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId> {
        [protocol::action_id::HOLD_TAP]
    }

    async fn allocate_stored_action<A: ActionAllocator, S: Storage>(
        &self,
        context: &ActionAllocatorContext<'_, A, S>,
        action_id: ActionId,
        action_entry_id: ActionEntryId,
    ) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
        if action_id != protocol::action_id::HOLD_TAP {
            return Err(ActionAllocatorError::UnsupportedActionType);
        }
        let (hold_entry_id, tap_entry_id, tapping_term) = {
            let (value, length) = read_action_payload(context.storage, action_entry_id).await?;
            let mut buf = [0u8; MAX_PAYLOAD_SIZE];
            let reader =
                lokey_odyn::decode::<protocol::hold_tap_action::Owned>(&value[..length], &mut buf)
                    .map_err(ActionAllocatorError::Decode)?;
            let reader = reader.get().map_err(ActionAllocatorError::Decode)?;
            (
                reader.get_hold_action_entry_id(),
                reader.get_tap_action_entry_id(),
                reader.get_tapping_term(),
            )
        };
        let hold_action = allocate_entry(context, hold_entry_id).await?;
        let tap_action = allocate_entry(context, tap_entry_id).await?;
        let action = HoldTap::new(hold_action, tap_action)
            .tapping_term(Duration::from_millis(tapping_term as u64));
        context
            .allocator
            .allocate_action(action_entry_id, action)
            .ok_or(ActionAllocatorError::OutOfMemory)
    }
}

/// Allocator for [`Ordered`] actions.
pub struct OrderedAllocator;

impl ActionAllocator for OrderedAllocator {
    fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId> {
        [protocol::action_id::ORDERED]
    }

    async fn allocate_stored_action<A: ActionAllocator, S: Storage>(
        &self,
        context: &ActionAllocatorContext<'_, A, S>,
        action_id: ActionId,
        action_entry_id: ActionEntryId,
    ) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
        if action_id != protocol::action_id::ORDERED {
            return Err(ActionAllocatorError::UnsupportedActionType);
        }
        let (action1_entry_id, action2_entry_id) = {
            let (value, length) = read_action_payload(context.storage, action_entry_id).await?;
            let mut buf = [0u8; MAX_PAYLOAD_SIZE];
            let reader =
                lokey_odyn::decode::<protocol::ordered_action::Owned>(&value[..length], &mut buf)
                    .map_err(ActionAllocatorError::Decode)?;
            let reader = reader.get().map_err(ActionAllocatorError::Decode)?;
            (reader.get_action1_entry_id(), reader.get_action2_entry_id())
        };
        let action1 = allocate_entry(context, action1_entry_id).await?;
        let action2 = allocate_entry(context, action2_entry_id).await?;
        context
            .allocator
            .allocate_action(action_entry_id, Ordered::new((action1, action2)))
            .ok_or(ActionAllocatorError::OutOfMemory)
    }
}

/// Allocator for [`Unordered`] actions.
pub struct UnorderedAllocator;

impl ActionAllocator for UnorderedAllocator {
    fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId> {
        [protocol::action_id::UNORDERED]
    }

    async fn allocate_stored_action<A: ActionAllocator, S: Storage>(
        &self,
        context: &ActionAllocatorContext<'_, A, S>,
        action_id: ActionId,
        action_entry_id: ActionEntryId,
    ) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
        if action_id != protocol::action_id::UNORDERED {
            return Err(ActionAllocatorError::UnsupportedActionType);
        }
        let (action1_entry_id, action2_entry_id) = {
            let (value, length) = read_action_payload(context.storage, action_entry_id).await?;
            let mut buf = [0u8; MAX_PAYLOAD_SIZE];
            let reader =
                lokey_odyn::decode::<protocol::unordered_action::Owned>(&value[..length], &mut buf)
                    .map_err(ActionAllocatorError::Decode)?;
            let reader = reader.get().map_err(ActionAllocatorError::Decode)?;
            (reader.get_action1_entry_id(), reader.get_action2_entry_id())
        };
        let action1 = allocate_entry(context, action1_entry_id).await?;
        let action2 = allocate_entry(context, action2_entry_id).await?;
        context
            .allocator
            .allocate_action(action_entry_id, Unordered::new((action1, action2)))
            .ok_or(ActionAllocatorError::OutOfMemory)
    }
}

/// Allocator for [`Sticky`] actions.
pub struct StickyAllocator;

impl ActionAllocator for StickyAllocator {
    fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId> {
        [protocol::action_id::STICKY]
    }

    async fn allocate_stored_action<A: ActionAllocator, S: Storage>(
        &self,
        context: &ActionAllocatorContext<'_, A, S>,
        action_id: ActionId,
        action_entry_id: ActionEntryId,
    ) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
        if action_id != protocol::action_id::STICKY {
            return Err(ActionAllocatorError::UnsupportedActionType);
        }
        let (child_entry_id, timeout, ignore_modifiers) = {
            let (value, length) = read_action_payload(context.storage, action_entry_id).await?;
            let mut buf = [0u8; MAX_PAYLOAD_SIZE];
            let reader =
                lokey_odyn::decode::<protocol::sticky_action::Owned>(&value[..length], &mut buf)
                    .map_err(ActionAllocatorError::Decode)?;
            let reader = reader.get().map_err(ActionAllocatorError::Decode)?;
            (
                reader.get_action_entry_id(),
                reader.get_timeout(),
                reader.get_ignore_modifiers(),
            )
        };
        let child = allocate_entry(context, child_entry_id).await?;
        let action = Sticky::new(child)
            .timeout(Duration::from_millis(timeout as u64))
            .ignore_modifiers(ignore_modifiers);
        context
            .allocator
            .allocate_action(action_entry_id, action)
            .ok_or(ActionAllocatorError::OutOfMemory)
    }
}

/// Allocator for [`Toggle`] actions.
pub struct ToggleAllocator;

impl ActionAllocator for ToggleAllocator {
    fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId> {
        [protocol::action_id::TOGGLE]
    }

    async fn allocate_stored_action<A: ActionAllocator, S: Storage>(
        &self,
        context: &ActionAllocatorContext<'_, A, S>,
        action_id: ActionId,
        action_entry_id: ActionEntryId,
    ) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
        if action_id != protocol::action_id::TOGGLE {
            return Err(ActionAllocatorError::UnsupportedActionType);
        }
        let child_entry_id = {
            let (value, length) = read_action_payload(context.storage, action_entry_id).await?;
            let mut buf = [0u8; MAX_PAYLOAD_SIZE];
            let reader =
                lokey_odyn::decode::<protocol::toggle_action::Owned>(&value[..length], &mut buf)
                    .map_err(ActionAllocatorError::Decode)?;
            let reader = reader.get().map_err(ActionAllocatorError::Decode)?;
            reader.get_action_entry_id()
        };
        let child = allocate_entry(context, child_entry_id).await?;
        context
            .allocator
            .allocate_action(action_entry_id, Toggle::new(child))
            .ok_or(ActionAllocatorError::OutOfMemory)
    }
}

/// Allocator for all builtin actions.
pub struct BuiltinActionsAllocator;

impl ActionAllocator for BuiltinActionsAllocator {
    fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId> {
        [
            protocol::action_id::NONE,
            protocol::action_id::TRANSPARENT,
            protocol::action_id::KEY_CODE,
            protocol::action_id::LAYER,
            protocol::action_id::PER_LAYER,
            protocol::action_id::HOLD_TAP,
            protocol::action_id::ORDERED,
            protocol::action_id::UNORDERED,
            protocol::action_id::STICKY,
            protocol::action_id::TOGGLE,
        ]
    }

    async fn allocate_stored_action<A: ActionAllocator, S: Storage>(
        &self,
        context: &ActionAllocatorContext<'_, A, S>,
        action_id: ActionId,
        action_entry_id: ActionEntryId,
    ) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
        match action_id {
            protocol::action_id::NONE => {
                NoOpAllocator
                    .allocate_stored_action(context, action_id, action_entry_id)
                    .await
            }
            protocol::action_id::TRANSPARENT => {
                PerLayerAllocator
                    .allocate_stored_action(context, action_id, action_entry_id)
                    .await
            }
            protocol::action_id::KEY_CODE => {
                KeyCodeAllocator
                    .allocate_stored_action(context, action_id, action_entry_id)
                    .await
            }
            protocol::action_id::LAYER => {
                LayerAllocator
                    .allocate_stored_action(context, action_id, action_entry_id)
                    .await
            }
            protocol::action_id::PER_LAYER => {
                PerLayerAllocator
                    .allocate_stored_action(context, action_id, action_entry_id)
                    .await
            }
            protocol::action_id::HOLD_TAP => {
                HoldTapAllocator
                    .allocate_stored_action(context, action_id, action_entry_id)
                    .await
            }
            protocol::action_id::ORDERED => {
                OrderedAllocator
                    .allocate_stored_action(context, action_id, action_entry_id)
                    .await
            }
            protocol::action_id::UNORDERED => {
                UnorderedAllocator
                    .allocate_stored_action(context, action_id, action_entry_id)
                    .await
            }
            protocol::action_id::STICKY => {
                StickyAllocator
                    .allocate_stored_action(context, action_id, action_entry_id)
                    .await
            }
            protocol::action_id::TOGGLE => {
                ToggleAllocator
                    .allocate_stored_action(context, action_id, action_entry_id)
                    .await
            }
            _ => Err(ActionAllocatorError::UnsupportedActionType),
        }
    }
}

macro_rules! impl_action_allocator_for_tuples {
    ($num:literal) => {
        seq!(N in 0..=$num {
            #(impl_action_allocator_for_tuples!(@ N);)*
        });
    };
    (@ $num:literal) => {
        seq!(N in 0..$num {
            impl<#(A~N,)*> ActionAllocator for (#(A~N,)*)
            where
                #(A~N: ActionAllocator,)*
            {
                fn supported_action_ids(&self) -> impl IntoIterator<Item = ActionId> {
                    core::iter::empty::<ActionId>()
                        #(.chain(self.N.supported_action_ids().into_iter()))*
                }

                #[allow(unused_variables)]
                async fn allocate_stored_action<A: ActionAllocator, S: Storage>(
                    &self,
                    context: &ActionAllocatorContext<'_, A, S>,
                    action_id: ActionId,
                    action_entry_id: ActionEntryId,
                ) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>>
                {
                    #(
                        match self
                            .N
                            .allocate_stored_action(context, action_id, action_entry_id)
                            .await
                        {
                            Err(ActionAllocatorError::UnsupportedActionType) => {}
                            result => return result,
                        }
                    )*
                    Err(ActionAllocatorError::UnsupportedActionType)
                }
            }
        });
    };
}

impl_action_allocator_for_tuples!(16);

/// Reads the action type entry for an action entry ID.
async fn read_action_entry_type<S: Storage>(
    entry_id: ActionEntryId,
    storage: &S,
) -> Result<ActionEntryType, ActionAllocatorError<<S::Flash as Flash>::Error>> {
    let read_transaction = storage.read_transaction().await;
    read_transaction
        .read::<ActionEntryType>(entry_id)
        .await
        .map_err(ActionAllocatorError::Reference)
}

/// Returns the next free action entry ID (one above the current maximum).
pub(crate) async fn next_action_entry_id<S: Storage>(
    storage: &S,
) -> Result<ActionEntryId, NextActionEntryIdError<<S::Flash as Flash>::Error>> {
    let read_transaction = storage.read_transaction().await;
    let mut cursor = read_transaction
        .read_all::<ActionEntryType>()
        .await
        .map_err(NextActionEntryIdError::Read)?;

    let mut max_id: Option<ActionEntryId> = None;
    while let Some((entry_id, _)) = cursor
        .next()
        .await
        .map_err(NextActionEntryIdError::Cursor)?
    {
        max_id = Some(max_id.map_or(entry_id, |max| max.max(entry_id)));
    }

    match max_id {
        None => Ok(0),
        Some(max) => max.checked_add(1).ok_or(NextActionEntryIdError::Exhausted),
    }
}

/// Allocates the action tree for the given action entry ID.
pub(crate) async fn allocate_entry<A: ActionAllocator, S: Storage>(
    context: &ActionAllocatorContext<'_, A, S>,
    entry_id: ActionEntryId,
) -> Result<AllocatedAction<'static>, ActionAllocatorError<<S::Flash as Flash>::Error>> {
    let action_type = read_action_entry_type(entry_id, context.storage).await?;

    // `allocate_entry` and `allocate_stored_action` are mutually recursive, so the compiler cannot
    // compute the size of this future. Allocate the recursive call in the pool to break the cycle.
    let mut result = None;
    {
        let future = async {
            result = Some(
                context
                    .root_action_allocator
                    .allocate_stored_action(context, action_type.action_id, entry_id)
                    .await,
            );
        };
        let future = context
            .allocator
            .allocate_future(future)
            .ok_or(ActionAllocatorError::OutOfMemory)?;
        future.await;
    }
    result.expect("the allocated future always sets the result")
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::future::Future;
    use lokey::storage::EmptyStorage;

    #[test]
    fn allocate_entry_has_finite_layout() {
        // Force monomorphization of `allocate_entry` for a concrete storage. This would fail to
        // compile if the recursive async fn layout cycle were not broken.
        let future = async {
            let storage = EmptyStorage;
            let allocator = Allocator::get_or_init();
            let context = ActionAllocatorContext {
                root_action_allocator: &PerLayerAllocator,
                storage: &storage,
                allocator,
            };
            let _ = allocate_entry(&context, 0).await;
        };
        let waker = noop_waker::noop_waker();
        let mut cx = core::task::Context::from_waker(&waker);
        let mut future = core::pin::pin!(future);
        let _ = future.as_mut().poll(&mut cx);
    }
}
