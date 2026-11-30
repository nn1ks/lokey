use super::action_allocator::{
    ActionAllocator, ActionAllocatorContext, ActionAllocatorError, NextActionEntryIdError,
    allocate_entry, build_action_entry_key, next_action_entry_id,
};
use super::message_handler::OdynMessageHandler;
use crate::Message;
use crate::odyn::allocator::{AllocatedAction, AllocatedActionCell, Allocator};
use crate::odyn::{ActionEntryId, ActionEntryType, StoredRootActionEntry};
use core::array;
use core::marker::PhantomData;
use ekv::flash::Flash;
use embassy_futures::join::{join_array, join3};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use generic_array::sequence::GenericSequence;
use generic_array::{ArrayLength, GenericArray};
use lokey::storage::{ReadTransaction, Storage, ValueDeserializeError, WriteTransaction};
use lokey::util::{debug, error};
use lokey::{AnyState, Component, Context, Device};
use lokey_keyboard_odyn::protocol;
use lokey_odyn::MAX_PAYLOAD_SIZE;

/// Error returned by [`OdynLayout::load_root_action_entries`].
#[derive(Debug)]
enum LoadRootActionEntriesError<E> {
    /// Failed to determine the next free action entry ID.
    NextActionEntryId(NextActionEntryIdError<E>),
    /// Failed to read a stored root action entry.
    ReadAction(ValueDeserializeError<ekv::ReadError<E>>),
    /// Failed to write a default root action entry.
    WriteAction(ekv::WriteError<E>),
    /// Failed to encode a default action payload.
    #[allow(dead_code)] // The capnp error is only read through the derived `Debug` impl.
    EncodeAction(capnp::Error),
    /// Failed to commit the default root action entries.
    CommitAction(ekv::CommitError<E>),
    /// Failed to allocate a root action.
    AllocateAction(ActionAllocatorError<E>),
}

pub struct OdynLayout<NumKeys: ArrayLength, A: ActionAllocator> {
    allocator: &'static Allocator,
    action_allocator: A,
    _phantom: PhantomData<NumKeys>,
}

impl<NumKeys: ArrayLength, A: ActionAllocator> Component for OdynLayout<NumKeys, A> {}

impl<NumKeys: ArrayLength, A: ActionAllocator> OdynLayout<NumKeys, A> {
    pub fn new(action_allocator: A) -> Self {
        Self {
            allocator: Allocator::get_or_init(),
            action_allocator,
            _phantom: PhantomData,
        }
    }
}

impl<NumKeys: ArrayLength, A: ActionAllocator> OdynLayout<NumKeys, A> {
    /// Loads the root action entries from storage, adding missing entries as `PerLayer` actions
    /// with a single `NoOp` child.
    async fn load_root_action_entries<S: Storage>(
        &self,
        storage: &S,
    ) -> Result<
        GenericArray<AllocatedActionCell<'static>, NumKeys>,
        LoadRootActionEntriesError<<S::Flash as Flash>::Error>,
    > {
        // Read the stored root action entry IDs, recording which keys are missing.
        let mut entry_ids = GenericArray::<ActionEntryId, NumKeys>::generate(|_| 0);
        let mut missing = GenericArray::<bool, NumKeys>::generate(|_| false);
        {
            let read_transaction = storage.read_transaction().await;
            for key_index in 0..NumKeys::USIZE {
                match read_transaction
                    .read::<StoredRootActionEntry>(key_index as u16)
                    .await
                {
                    Ok(entry) => entry_ids[key_index] = entry.0,
                    Err(ValueDeserializeError::Other(ekv::ReadError::KeyNotFound)) => {
                        missing[key_index] = true;
                    }
                    Err(e) => return Err(LoadRootActionEntriesError::ReadAction(e)),
                }
            }
        }

        // Create a `PerLayer` action with a single `NoOp` child for each missing key and point its
        // root at it.
        if missing.iter().any(|&is_missing| is_missing) {
            let mut next_id = next_action_entry_id(storage)
                .await
                .map_err(LoadRootActionEntriesError::NextActionEntryId)?;

            let mut write_transaction = storage.write_transaction().await;

            // Assign IDs and write the root entries (base tag 0x02, sorted by key index). Each
            // missing key gets a `PerLayer` root and a `NoOp` child.
            let mut noop_ids = GenericArray::<ActionEntryId, NumKeys>::generate(|_| 0);
            for key_index in 0..NumKeys::USIZE {
                if !missing[key_index] {
                    continue;
                }
                let root_id = next_id;
                // Wrapping is fine here: exhausting the u32 ID space is not realistic.
                next_id = next_id.wrapping_add(1);
                let noop_id = next_id;
                next_id = next_id.wrapping_add(1);
                entry_ids[key_index] = root_id;
                noop_ids[key_index] = noop_id;
                write_transaction
                    .write(key_index as u16, &StoredRootActionEntry(root_id))
                    .await
                    .map_err(LoadRootActionEntriesError::WriteAction)?;
            }

            // Write the references (base tag 0x10, sorted by ID). The root is a `PerLayer` action
            // and the child is a `NoOp` action.
            for key_index in 0..NumKeys::USIZE {
                if !missing[key_index] {
                    continue;
                }
                write_transaction
                    .write(
                        entry_ids[key_index],
                        &ActionEntryType {
                            action_id: protocol::action_id::PER_LAYER,
                        },
                    )
                    .await
                    .map_err(LoadRootActionEntriesError::WriteAction)?;
                write_transaction
                    .write(
                        noop_ids[key_index],
                        &ActionEntryType {
                            action_id: protocol::action_id::NONE,
                        },
                    )
                    .await
                    .map_err(LoadRootActionEntriesError::WriteAction)?;
            }

            // Write the payloads (base tag 0x11, sorted by ID). The `PerLayer` payload references
            // the `NoOp` child at layer 0, and the `NoOp` payload is an empty `NoneAction`.
            let noop_payload =
                lokey_odyn::encode::<protocol::none_action::Owned, MAX_PAYLOAD_SIZE>(|_| Ok(()))
                    .map_err(LoadRootActionEntriesError::EncodeAction)?;
            for key_index in 0..NumKeys::USIZE {
                if !missing[key_index] {
                    continue;
                }
                let payload = lokey_odyn::encode::<
                    protocol::per_layer_action::Owned,
                    MAX_PAYLOAD_SIZE,
                >(|builder| {
                    builder
                        .reborrow()
                        .init_action_entry_ids(1)
                        .set(0, noop_ids[key_index]);
                    builder.reborrow().init_layers(1).set(0, 0);
                    Ok(())
                })
                .map_err(LoadRootActionEntriesError::EncodeAction)?;
                write_transaction
                    .write_raw(&build_action_entry_key(entry_ids[key_index]), &payload)
                    .await
                    .map_err(LoadRootActionEntriesError::WriteAction)?;
                write_transaction
                    .write_raw(&build_action_entry_key(noop_ids[key_index]), &noop_payload)
                    .await
                    .map_err(LoadRootActionEntriesError::WriteAction)?;
            }

            write_transaction
                .commit()
                .await
                .map_err(LoadRootActionEntriesError::CommitAction)?;
        }

        // Allocate the action trees.
        let context = ActionAllocatorContext {
            root_action_allocator: &self.action_allocator,
            storage,
            allocator: self.allocator,
        };
        let mut actions =
            GenericArray::<Option<AllocatedAction<'static>>, NumKeys>::generate(|_| None);
        for key_index in 0..NumKeys::USIZE {
            let action = allocate_entry(&context, entry_ids[key_index])
                .await
                .map_err(LoadRootActionEntriesError::AllocateAction)?;
            actions[key_index] = Some(action);
        }

        Ok(GenericArray::generate(|key_index| {
            AllocatedActionCell::new(
                actions[key_index]
                    .take()
                    .expect("all root actions must be allocated"),
            )
        }))
    }

    async fn run_action_worker<D, S, const N: usize>(
        &self,
        root_action_entries: &GenericArray<AllocatedActionCell<'static>, NumKeys>,
        queue: &Channel<CriticalSectionRawMutex, Message, N>,
        context: Context<D, S>,
    ) where
        D: Device,
        S: AnyState,
    {
        loop {
            let message = queue.receive().await;
            match message {
                Message::Press { key_index } => {
                    let Some(cell) = root_action_entries.get(key_index as usize) else {
                        error!("Layout has no action at key index {}", key_index);
                        continue;
                    };
                    if let Some(action) = cell.begin_press() {
                        if let Some(future) = action.on_press(context.as_dyn()) {
                            future.await;
                        }
                        if let Some(action) = cell.finish_press(action) {
                            // A release arrived while `on_press` was still running.
                            if let Some(future) = action.on_release(context.as_dyn()) {
                                future.await;
                            }
                            cell.finish_release(action);
                        }
                    }
                }
                Message::Release { key_index } => {
                    let Some(cell) = root_action_entries.get(key_index as usize) else {
                        error!("Layout has no action at key index {}", key_index);
                        continue;
                    };
                    if let Some(action) = cell.begin_release() {
                        if let Some(future) = action.on_release(context.as_dyn()) {
                            future.await;
                        }
                        cell.finish_release(action);
                    }
                }
            }
        }
    }

    pub async fn run<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        const ACTION_QUEUE_SIZE: usize = 32;
        const NUM_ACTION_WORKERS: usize = 8;

        // Load the root action entries from storage, adding missing ones.
        debug!("Loading actions from storage...");
        let root_action_entries = match self.load_root_action_entries(context.storage).await {
            Ok(entries) => entries,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Debug2Format(&e);
                error!("Failed to load root action entries: {}", e);
                return;
            }
        };
        debug!("Finished loading actions from storage");

        let mut receiver = match context.internal_channel.receiver::<Message>() {
            Ok(v) => v,
            Err(e) => {
                error!("Failed to create receiver: {}", e);
                return;
            }
        };
        let action_queue = Channel::<CriticalSectionRawMutex, Message, ACTION_QUEUE_SIZE>::new();

        let receive_messages = async {
            loop {
                let message = receiver.next().await;
                debug!("Received layout message: {}", message);
                action_queue.send(message).await;
            }
        };

        let action_worker_futures = array::from_fn::<_, NUM_ACTION_WORKERS, _>(|_| {
            self.run_action_worker(&root_action_entries, &action_queue, context)
        });

        let handle_odyn_messages = async {
            let handler = OdynMessageHandler::new(
                &self.action_allocator,
                self.allocator,
                &root_action_entries,
            );
            let mut odyn_receiver = match context
                .external_channel
                .try_receiver::<lokey_odyn::Message>()
            {
                Ok(v) => v,
                Err(e) => {
                    error!("Failed to create receiver: {}", e);
                    return;
                }
            };
            loop {
                let message = odyn_receiver.next().await;
                handler
                    .handle_message(&message, context.external_channel, context.storage)
                    .await;
            }
        };

        join3(
            receive_messages,
            join_array(action_worker_futures),
            handle_odyn_messages,
        )
        .await;
    }
}
