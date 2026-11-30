//! Odyn protocol message handling for [`OdynLayout`](super::OdynLayout).

use super::action_allocator::{
    ActionAllocator, ActionAllocatorContext, ActionAllocatorError, allocate_entry,
    build_action_entry_key,
};
use crate::odyn::allocator::{AllocatedActionCell, Allocator};
use crate::odyn::{
    ActionEntryId, ActionEntryType, ActionId, StoredHostLayout, StoredRootActionEntry,
};
use arrayvec::ArrayVec;
use ekv::flash::Flash;
use generic_array::sequence::GenericSequence;
use generic_array::{ArrayLength, GenericArray};
use lokey::external::UnsupportedMessageType;
use lokey::storage::{ReadTransaction, Storage, WriteTransaction};
use lokey::util::{error, info};
use lokey_keyboard_odyn::protocol;
use lokey_odyn::MAX_PAYLOAD_SIZE;

/// Handles odyn protocol messages for an [`OdynLayout`](super::OdynLayout).
pub struct OdynMessageHandler<'a, NumKeys: ArrayLength, A: ActionAllocator> {
    action_allocator: &'a A,
    allocator: &'static Allocator,
    root_action_entries: &'a GenericArray<AllocatedActionCell<'static>, NumKeys>,
}

impl<'a, NumKeys: ArrayLength, A: ActionAllocator> OdynMessageHandler<'a, NumKeys, A> {
    pub fn new(
        action_allocator: &'a A,
        allocator: &'static Allocator,
        root_action_entries: &'a GenericArray<AllocatedActionCell<'static>, NumKeys>,
    ) -> Self {
        Self {
            action_allocator,
            allocator,
            root_action_entries,
        }
    }

    /// Dispatches a message to the appropriate handler.
    pub async fn handle_message<T, S>(
        &self,
        message: &lokey_odyn::Message,
        external_channel: &lokey::external::Channel<T>,
        storage: &S,
    ) where
        T: lokey::external::Transport,
        S: Storage,
    {
        match message.id {
            protocol::message_id::GET_NUMBER_OF_KEYS_REQUEST => {
                info!("Received GetNumberOfKeysRequest");
                self.handle_get_number_of_keys_request(message, external_channel)
                    .await;
                info!("Handled GetNumberOfKeysRequest");
            }
            protocol::message_id::GET_AVAILABLE_ACTIONS_REQUEST => {
                info!("Received GetAvailableActionsRequest");
                self.handle_get_available_actions_request(message, external_channel)
                    .await;
                info!("Handled GetAvailableActionsRequest");
            }
            protocol::message_id::GET_LAYOUT_REQUEST => {
                info!("Received GetLayoutRequest");
                self.handle_get_layout_request(message, external_channel, storage)
                    .await;
                info!("Handled GetLayoutRequest");
            }
            protocol::message_id::GET_ACTIVE_ACTION_ENTRIES_REQUEST => {
                info!("Received GetActiveActionEntriesRequest");
                self.handle_get_active_action_entries_request(message, external_channel, storage)
                    .await;
                info!("Handled GetActiveActionEntriesRequest");
            }
            protocol::message_id::GET_HOST_LAYOUT_REQUEST => {
                info!("Received GetHostLayoutRequest");
                self.handle_get_host_layout_request(message, external_channel, storage)
                    .await;
                info!("Handled GetHostLayoutRequest");
            }
            protocol::message_id::SET_HOST_LAYOUT_REQUEST => {
                info!("Received SetHostLayoutRequest");
                self.handle_set_host_layout_request(message, external_channel, storage)
                    .await;
                info!("Handled SetHostLayoutRequest");
            }
            protocol::message_id::ADD_ACTION_ENTRIES_REQUEST => {
                info!("Received AddActionEntriesRequest");
                self.handle_add_action_entries_request(message, external_channel, storage)
                    .await;
                info!("Handled AddActionEntriesRequest");
            }
            protocol::message_id::UPDATE_LAYOUT_REQUEST => {
                info!("Received UpdateLayoutRequest");
                self.handle_update_layout_request(message, external_channel, storage)
                    .await;
                info!("Handled UpdateLayoutRequest");
            }
            _ => {}
        }
    }

    async fn handle_get_number_of_keys_request<T>(
        &self,
        message: &lokey_odyn::Message,
        external_channel: &lokey::external::Channel<T>,
    ) where
        T: lokey::external::Transport,
    {
        let mut buf = [0u8; MAX_PAYLOAD_SIZE];
        let reader = match Self::decode_request::<protocol::get_number_of_keys_request::Owned>(
            &mut buf, message,
        ) {
            Some(v) => v,
            None => return,
        };
        match reader.get() {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to decode message: {}", e);
                // TODO: send error message
                return;
            }
        };

        Self::send_encoded_response::<T, protocol::get_number_of_keys_response::Owned>(
            message,
            protocol::message_id::GET_NUMBER_OF_KEYS_RESPONSE,
            external_channel,
            |v| {
                v.set_num_keys(NumKeys::U32);
                Ok(())
            },
        )
        .await;
    }

    async fn handle_get_available_actions_request<T>(
        &self,
        message: &lokey_odyn::Message,
        external_channel: &lokey::external::Channel<T>,
    ) where
        T: lokey::external::Transport,
    {
        let mut buf = [0u8; MAX_PAYLOAD_SIZE];
        let reader = match Self::decode_request::<protocol::get_available_actions_request::Owned>(
            &mut buf, message,
        ) {
            Some(v) => v,
            None => return,
        };
        match reader.get() {
            Ok(_) => {}
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to decode message: {}", e);
                // TODO: send error message
                return;
            }
        };

        let count = self
            .action_allocator
            .supported_action_ids()
            .into_iter()
            .count();
        Self::send_encoded_response::<T, protocol::get_available_actions_response::Owned>(
            message,
            protocol::message_id::GET_AVAILABLE_ACTIONS_RESPONSE,
            external_channel,
            |v| {
                {
                    let mut list = v.reborrow().init_available_action_ids(count as u32);
                    for (index, action_id) in self
                        .action_allocator
                        .supported_action_ids()
                        .into_iter()
                        .enumerate()
                    {
                        list.set(index as u32, action_id);
                    }
                }
                v.set_is_final_response(true);
                Ok(())
            },
        )
        .await;
    }

    async fn handle_get_layout_request<T, S>(
        &self,
        message: &lokey_odyn::Message,
        external_channel: &lokey::external::Channel<T>,
        storage: &S,
    ) where
        T: lokey::external::Transport,
        S: lokey::storage::Storage,
    {
        // Conservative upper bound for the number of action entry IDs that fit in one response.
        const MAX_IDS_PER_RESPONSE: usize = MAX_PAYLOAD_SIZE.saturating_sub(32) / 4;
        const _: () = assert!(MAX_IDS_PER_RESPONSE > 0);

        let mut buf = [0u8; MAX_PAYLOAD_SIZE];
        let reader =
            match Self::decode_request::<protocol::get_layout_request::Owned>(&mut buf, message) {
                Some(v) => v,
                None => return,
            };
        match reader.get() {
            Ok(_) => {}
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to decode message: {}", e);
                // TODO: send error message
                return;
            }
        };

        // Read the root action entry IDs for every key.
        let mut action_entry_ids = GenericArray::<ActionEntryId, NumKeys>::generate(|_| 0);
        {
            let read_transaction = storage.read_transaction().await;
            for key_index in 0..NumKeys::USIZE {
                match read_transaction
                    .read::<StoredRootActionEntry>(key_index as u16)
                    .await
                {
                    Ok(entry) => action_entry_ids[key_index] = entry.0,
                    Err(e) => {
                        #[cfg(feature = "defmt")]
                        let e = defmt::Debug2Format(&e);
                        error!("Failed to read root action entry {}: {}", key_index, e);
                        // TODO: send error message
                        return;
                    }
                }
            }
        }

        // Send the layout in pages, each with as many entry IDs as fit in one response.
        let mut start = 0;
        loop {
            let end = (start + MAX_IDS_PER_RESPONSE).min(NumKeys::USIZE);
            let is_final = end == NumKeys::USIZE;

            if !Self::send_encoded_response::<T, protocol::get_layout_response::Owned>(
                message,
                protocol::message_id::GET_LAYOUT_RESPONSE,
                external_channel,
                |v| {
                    v.set_start_key_index(start as u32);
                    v.set_action_entry_ids(&action_entry_ids[start..end])?;
                    v.set_is_final_response(is_final);
                    Ok(())
                },
            )
            .await
            {
                return;
            }

            if is_final {
                break;
            }
            start = end;
        }
    }

    async fn handle_get_active_action_entries_request<T, S>(
        &self,
        message: &lokey_odyn::Message,
        external_channel: &lokey::external::Channel<T>,
        storage: &S,
    ) where
        T: lokey::external::Transport,
        S: lokey::storage::Storage,
    {
        let mut buf = [0u8; MAX_PAYLOAD_SIZE];
        let reader = match Self::decode_request::<protocol::get_active_action_entries_request::Owned>(
            &mut buf, message,
        ) {
            Some(v) => v,
            None => return,
        };
        match reader.get() {
            Ok(_) => {}
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to decode message: {}", e);
                // TODO: send error message
                return;
            }
        };

        let read_transaction = storage.read_transaction().await;
        let mut cursor = match read_transaction.read_all::<ActionEntryType>().await {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Debug2Format(&e);
                error!("Failed to read action entries: {}", e);
                // TODO: send error message
                return;
            }
        };

        let mut current = match cursor.next().await {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Debug2Format(&e);
                error!("Failed to read action entry: {}", e);
                // TODO: send error message
                return;
            }
        };

        if current.is_none() {
            // No action entries: send a single empty final response.
            Self::send_encoded_response::<T, protocol::get_active_action_entries_response::Owned>(
                message,
                protocol::message_id::GET_ACTIVE_ACTION_ENTRIES_RESPONSE,
                external_channel,
                |v| {
                    v.reborrow().init_entries(0);
                    v.set_is_final_response(true);
                    Ok(())
                },
            )
            .await;
            return;
        }

        // Send one entry per response, marking the last one as final.
        loop {
            let (entry_id, action_type) = match current {
                Some(v) => v,
                None => break,
            };

            let next = match cursor.next().await {
                Ok(v) => v,
                Err(e) => {
                    #[cfg(feature = "defmt")]
                    let e = defmt::Debug2Format(&e);
                    error!("Failed to read action entry: {}", e);
                    // TODO: send error message
                    return;
                }
            };
            let is_final = next.is_none();

            let key = build_action_entry_key(entry_id);
            let mut payload_buf = [0u8; MAX_PAYLOAD_SIZE];
            let payload_length = match read_transaction.read_raw(&key, &mut payload_buf).await {
                Ok(v) => v,
                Err(e) => {
                    #[cfg(feature = "defmt")]
                    let e = defmt::Debug2Format(&e);
                    error!("Failed to read action entry payload {}: {}", entry_id, e);
                    // TODO: send error message
                    return;
                }
            };

            if !Self::send_encoded_response::<
                T,
                protocol::get_active_action_entries_response::Owned,
            >(
                message,
                protocol::message_id::GET_ACTIVE_ACTION_ENTRIES_RESPONSE,
                external_channel,
                |v| {
                    {
                        let mut list = v.reborrow().init_entries(1);
                        let mut entry = list.reborrow().get(0);
                        entry.set_entry_id(entry_id);
                        let mut action = entry.init_action();
                        action.set_action_id(action_type.action_id);
                        action.set_payload(&payload_buf[..payload_length]);
                    }
                    v.set_is_final_response(is_final);
                    Ok(())
                },
            )
            .await
            {
                return;
            }

            current = next;
        }
    }

    async fn handle_get_host_layout_request<T, S>(
        &self,
        message: &lokey_odyn::Message,
        external_channel: &lokey::external::Channel<T>,
        storage: &S,
    ) where
        T: lokey::external::Transport,
        S: lokey::storage::Storage,
    {
        let mut buf = [0u8; MAX_PAYLOAD_SIZE];
        let reader = match Self::decode_request::<protocol::get_host_layout_request::Owned>(
            &mut buf, message,
        ) {
            Some(v) => v,
            None => return,
        };
        match reader.get() {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to decode message: {}", e);
                // TODO: send error message
                return;
            }
        };

        let stored_host_layout = {
            let read_transaction = storage.read_transaction().await;
            match read_transaction.read::<StoredHostLayout>(()).await {
                Ok(v) => v.0,
                Err(e) => {
                    #[cfg(feature = "defmt")]
                    let e = defmt::Debug2Format(&e);
                    error!("Failed to read host layout from storage: {}", e);
                    protocol::HostLayout::EnglishUs
                }
            }
        };

        Self::send_encoded_response::<T, protocol::get_host_layout_response::Owned>(
            message,
            protocol::message_id::GET_HOST_LAYOUT_RESPONSE,
            external_channel,
            |v| {
                v.set_host_layout(stored_host_layout);
                Ok(())
            },
        )
        .await;
    }

    async fn handle_set_host_layout_request<T, S>(
        &self,
        message: &lokey_odyn::Message,
        external_channel: &lokey::external::Channel<T>,
        storage: &S,
    ) where
        T: lokey::external::Transport,
        S: lokey::storage::Storage,
    {
        let mut buf = [0u8; MAX_PAYLOAD_SIZE];
        let reader = match Self::decode_request::<protocol::set_host_layout_request::Owned>(
            &mut buf, message,
        ) {
            Some(v) => v,
            None => return,
        };
        let request = match reader.get() {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to decode message: {}", e);
                // TODO: send error message
                return;
            }
        };

        let new_host_layout = match request.get_host_layout() {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to get host layout from message: {}", e);
                // TODO: send error message
                return;
            }
        };

        {
            let mut write_transaction = storage.write_transaction().await;
            if let Err(e) = write_transaction
                .write((), &StoredHostLayout(new_host_layout))
                .await
            {
                #[cfg(feature = "defmt")]
                let e = defmt::Debug2Format(&e);
                error!("Failed to write host layout to storage: {}", e);
            }
            if let Err(e) = write_transaction.commit().await {
                #[cfg(feature = "defmt")]
                let e = defmt::Debug2Format(&e);
                error!("Failed to commit to storage: {}", e);
            };
        }

        Self::send_success_response(message, external_channel).await;
    }

    /// Rebuilds the root action for `key_index` from the given action entry ID.
    async fn rebuild_root_with_entry<S: Storage>(
        &self,
        key_index: usize,
        entry_id: ActionEntryId,
        storage: &S,
    ) -> Result<(), ActionAllocatorError<<S::Flash as Flash>::Error>> {
        let context = ActionAllocatorContext {
            root_action_allocator: self.action_allocator,
            storage,
            allocator: self.allocator,
        };
        let action = allocate_entry(&context, entry_id).await?;
        if let Some(cell) = self.root_action_entries.get(key_index) {
            cell.replace(action);
        }
        Ok(())
    }

    /// Rebuilds the root action for `key_index` from its stored layout entry.
    async fn rebuild_root<S: Storage>(
        &self,
        key_index: usize,
        storage: &S,
    ) -> Result<(), ActionAllocatorError<<S::Flash as Flash>::Error>> {
        let entry_id = {
            let read_transaction = storage.read_transaction().await;
            read_transaction
                .read::<StoredRootActionEntry>(key_index as u16)
                .await
                .map_err(ActionAllocatorError::Reference)?
                .0
        };
        self.rebuild_root_with_entry(key_index, entry_id, storage)
            .await
    }

    /// Decodes the request payload into a [`TypedReader`](capnp::message::TypedReader).
    fn decode_request<'b, T>(
        buf: &'b mut [u8; MAX_PAYLOAD_SIZE],
        message: &'b lokey_odyn::Message,
    ) -> Option<capnp::message::TypedReader<capnp::serialize::NoAllocSliceSegments<'b>, T>>
    where
        T: capnp::traits::Owned,
    {
        match lokey_odyn::decode::<T>(&message.payload, buf) {
            Ok(v) => Some(v),
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to decode message: {}", e);
                // TODO: send error message
                None
            }
        }
    }

    /// Encodes a response and sends it, returning `false` if encoding or sending failed.
    async fn send_encoded_response<T, R>(
        request: &lokey_odyn::Message,
        response_id: u32,
        external_channel: &lokey::external::Channel<T>,
        build: impl for<'b> FnOnce(&mut R::Builder<'b>) -> capnp::Result<()>,
    ) -> bool
    where
        T: lokey::external::Transport,
        R: capnp::traits::Owned,
    {
        let response = match lokey_odyn::encode::<R, MAX_PAYLOAD_SIZE>(build) {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to encode response: {}", e);
                return false;
            }
        };
        let response_message = lokey_odyn::Message {
            sequence_number: request.sequence_number,
            id: response_id,
            payload: response,
        };
        match external_channel.try_send(response_message).await {
            Ok(()) => true,
            Err(UnsupportedMessageType) => {
                error!("External transport does not support sending odyn message");
                false
            }
        }
    }

    async fn send_success_response<T>(
        message: &lokey_odyn::Message,
        external_channel: &lokey::external::Channel<T>,
    ) where
        T: lokey::external::Transport,
    {
        Self::send_encoded_response::<T, lokey_odyn::protocol::success_response::Owned>(
            message,
            lokey_odyn::protocol::message_id::SUCCESS_RESPONSE,
            external_channel,
            |_| Ok(()),
        )
        .await;
    }

    async fn handle_add_action_entries_request<T, S>(
        &self,
        message: &lokey_odyn::Message,
        external_channel: &lokey::external::Channel<T>,
        storage: &S,
    ) where
        T: lokey::external::Transport,
        S: lokey::storage::Storage,
    {
        let mut buf = [0u8; MAX_PAYLOAD_SIZE];
        let reader = match Self::decode_request::<protocol::add_action_entries_request::Owned>(
            &mut buf, message,
        ) {
            Some(v) => v,
            None => return,
        };
        let request = match reader.get() {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to decode message: {}", e);
                // TODO: send error message
                return;
            }
        };
        let entries = match request.get_entries() {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to get entries from message: {}", e);
                // TODO: send error message
                return;
            }
        };

        // Collect the entries so they can be written in ascending key order, which the storage
        // requires within a transaction.
        let mut entries_to_write =
            ArrayVec::<(ActionEntryId, ActionId, &[u8]), { MAX_PAYLOAD_SIZE / 8 }>::new();
        for entry in entries.iter() {
            let entry_id = entry.get_entry_id();
            let action = match entry.get_action() {
                Ok(v) => v,
                Err(e) => {
                    #[cfg(feature = "defmt")]
                    let e = defmt::Display2Format(&e);
                    error!("Failed to get action from entry {}: {}", entry_id, e);
                    // TODO: send error message
                    continue;
                }
            };
            let action_id = action.get_action_id();
            let payload = match action.get_payload() {
                Ok(v) => v,
                Err(e) => {
                    #[cfg(feature = "defmt")]
                    let e = defmt::Display2Format(&e);
                    error!("Failed to get payload from entry {}: {}", entry_id, e);
                    // TODO: send error message
                    continue;
                }
            };
            if entries_to_write
                .try_push((entry_id, action_id, &payload[..]))
                .is_err()
            {
                error!("Too many action entries in request");
                // TODO: send error message
                return;
            }
        }
        entries_to_write.sort_unstable_by_key(|(entry_id, _, _)| *entry_id);
        // Keep the first entry for each ID so the keys stay strictly ascending.
        let mut last_entry_id = None;
        entries_to_write.retain(|(entry_id, _, _)| {
            if last_entry_id == Some(*entry_id) {
                false
            } else {
                last_entry_id = Some(*entry_id);
                true
            }
        });

        {
            let mut write_transaction = storage.write_transaction().await;
            // References sort before payloads because their base tag is lower.
            for (entry_id, action_id, _) in &entries_to_write {
                let action_type = ActionEntryType {
                    action_id: *action_id,
                };
                if let Err(e) = write_transaction.write(*entry_id, &action_type).await {
                    #[cfg(feature = "defmt")]
                    let e = defmt::Debug2Format(&e);
                    error!("Failed to write action entry reference {}: {}", entry_id, e);
                    // TODO: send error message
                    return;
                }
            }
            for (entry_id, _, payload) in &entries_to_write {
                let key = build_action_entry_key(*entry_id);
                if let Err(e) = write_transaction.write_raw(&key, *payload).await {
                    #[cfg(feature = "defmt")]
                    let e = defmt::Debug2Format(&e);
                    error!("Failed to write action entry payload {}: {}", entry_id, e);
                    // TODO: send error message
                    return;
                }
            }
            if let Err(e) = write_transaction.commit().await {
                #[cfg(feature = "defmt")]
                let e = defmt::Debug2Format(&e);
                error!("Failed to commit action entries: {}", e);
                // TODO: send error message
                return;
            }
        }

        // Rebuild the roots that contain any of the changed entries. Keys that are currently
        // pressed own their action in the worker, so they can't be scanned; rebuild them
        // conservatively (the replacement is deferred until the next press).
        for entry in entries.iter() {
            let entry_id = entry.get_entry_id();
            for key_index in 0..NumKeys::USIZE {
                let cell = &self.root_action_entries[key_index];
                if cell.is_pressed() || cell.contains_entry(entry_id) {
                    if let Err(e) = self.rebuild_root(key_index, storage).await {
                        #[cfg(feature = "defmt")]
                        let e = defmt::Debug2Format(&e);
                        error!("Failed to rebuild root action {}: {}", key_index, e);
                        // TODO: send error message
                    }
                }
            }
        }

        Self::send_success_response(message, external_channel).await;
    }

    async fn handle_update_layout_request<T, S>(
        &self,
        message: &lokey_odyn::Message,
        external_channel: &lokey::external::Channel<T>,
        storage: &S,
    ) where
        T: lokey::external::Transport,
        S: lokey::storage::Storage,
    {
        let mut buf = [0u8; MAX_PAYLOAD_SIZE];
        let reader =
            match Self::decode_request::<protocol::update_layout_request::Owned>(&mut buf, message)
            {
                Some(v) => v,
                None => return,
            };
        let request = match reader.get() {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to decode message: {}", e);
                // TODO: send error message
                return;
            }
        };
        let start_key_index = request.get_start_key_index();
        let action_entry_ids = match request.get_action_entry_ids() {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                let e = defmt::Display2Format(&e);
                error!("Failed to get action entry IDs from message: {}", e);
                // TODO: send error message
                return;
            }
        };

        // Store the layout mapping.
        {
            let mut write_transaction = storage.write_transaction().await;
            for (offset, entry_id) in action_entry_ids.iter().enumerate() {
                let key_index = start_key_index as usize + offset;
                if key_index >= NumKeys::USIZE {
                    error!("Key index {} out of range", key_index);
                    // TODO: send error message
                    continue;
                }
                if let Err(e) = write_transaction
                    .write(key_index as u16, &StoredRootActionEntry(entry_id))
                    .await
                {
                    #[cfg(feature = "defmt")]
                    let e = defmt::Debug2Format(&e);
                    error!("Failed to write layout entry {}: {}", key_index, e);
                    // TODO: send error message
                    continue;
                }
            }
            if let Err(e) = write_transaction.commit().await {
                #[cfg(feature = "defmt")]
                let e = defmt::Debug2Format(&e);
                error!("Failed to commit layout: {}", e);
                // TODO: send error message
                return;
            }
        }

        // Rebuild the changed roots.
        for (offset, entry_id) in action_entry_ids.iter().enumerate() {
            let key_index = start_key_index as usize + offset;
            if key_index >= NumKeys::USIZE {
                continue;
            }
            if let Err(e) = self
                .rebuild_root_with_entry(key_index, entry_id, storage)
                .await
            {
                #[cfg(feature = "defmt")]
                let e = defmt::Debug2Format(&e);
                error!("Failed to rebuild root action {}: {}", key_index, e);
                // TODO: send error message
            }
        }

        Self::send_success_response(message, external_channel).await;
    }
}
