use crate::storage::flash::EmptyFlash;
use crate::storage::{Entry, ReadTransaction, Storage, ValueDeserializeError, WriteTransaction};
use core::ops::RangeBounds;
use ekv::flash::Flash;

/// Configuration for [`EmptyStorage`].
pub struct EmptyStorageConfig;

/// A storage implementation that does not actually store anything.
///
/// This can be used for testing or for devices that do not have any non-volatile storage.
pub struct EmptyStorage;

impl Storage for EmptyStorage {
    type Flash = EmptyFlash;

    type ReadTransaction<'a> = EmptyReadTransaction;

    type WriteTransaction<'a> = EmptyWriteTransaction;

    async fn format(&self) -> Result<(), ekv::FormatError<<Self::Flash as Flash>::Error>> {
        Ok(())
    }

    async fn mount(&self) -> Result<(), ekv::MountError<<Self::Flash as Flash>::Error>> {
        Ok(())
    }

    async fn read_transaction(&self) -> Self::ReadTransaction<'_> {
        EmptyReadTransaction
    }

    async fn write_transaction(&self) -> Self::WriteTransaction<'_> {
        EmptyWriteTransaction
    }
}

/// Read transaction of [`EmptyStorage`].
pub struct EmptyReadTransaction;

impl<'a> ReadTransaction<'a> for EmptyReadTransaction {
    type Flash = EmptyFlash;

    async fn read<E: Entry>(
        &self,
        _: E::TagParam,
    ) -> Result<E, ValueDeserializeError<ekv::ReadError<<Self::Flash as Flash>::Error>>> {
        Err(ValueDeserializeError::Other(ekv::ReadError::KeyNotFound))
    }

    async fn read_all<'b, E: Entry>(
        &'b self,
    ) -> Result<super::Cursor<'b, E, Self::Flash>, ekv::ReadError<<Self::Flash as Flash>::Error>>
    where
        'a: 'b,
    {
        Err(ekv::ReadError::KeyNotFound)
    }

    async fn read_raw(
        &self,
        _: &[u8],
        _: &mut [u8],
    ) -> Result<usize, ekv::ReadError<<Self::Flash as Flash>::Error>> {
        Err(ekv::ReadError::KeyNotFound)
    }

    async fn read_range_raw<'b>(
        &'b self,
        _: impl RangeBounds<&'b [u8]>,
    ) -> Result<
        ekv::Cursor<
            'b,
            Self::Flash,
            embassy_sync_0_6::blocking_mutex::raw::CriticalSectionRawMutex,
        >,
        ekv::ReadError<<Self::Flash as Flash>::Error>,
    >
    where
        'a: 'b,
    {
        Err(ekv::ReadError::KeyNotFound)
    }
}

/// Write transaction of [`EmptyStorage`].
pub struct EmptyWriteTransaction;

impl<'a> WriteTransaction<'a> for EmptyWriteTransaction {
    type Flash = EmptyFlash;

    async fn write<E: Entry>(
        &mut self,
        _: E::TagParam,
        _: &E,
    ) -> Result<(), ekv::WriteError<<Self::Flash as Flash>::Error>> {
        Ok(())
    }

    async fn delete<E: Entry>(
        &mut self,
        _: E::TagParam,
    ) -> Result<(), ekv::WriteError<<Self::Flash as Flash>::Error>> {
        Ok(())
    }

    async fn write_raw(
        &mut self,
        _: &[u8],
        _: &[u8],
    ) -> Result<(), ekv::WriteError<<Self::Flash as Flash>::Error>> {
        Ok(())
    }

    async fn delete_raw(
        &mut self,
        _: &[u8],
    ) -> Result<(), ekv::WriteError<<Self::Flash as Flash>::Error>> {
        Ok(())
    }

    async fn commit(self) -> Result<(), ekv::CommitError<<Self::Flash as Flash>::Error>> {
        Ok(())
    }
}
