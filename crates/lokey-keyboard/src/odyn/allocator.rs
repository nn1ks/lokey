use crate::action::{DynAction, DynActionContainer, InvalidChildActionIndex};
use crate::odyn::{ActionEntryId, ContainsEntry};
use crate::util::declare_const_for_feature_group;
use core::alloc::Layout;
use core::cell::RefCell;
use core::future::Future;
use core::mem::MaybeUninit;
use core::num::NonZeroUsize;
use core::ops::{Deref, DerefMut};
use core::pin::Pin;
use core::ptr::NonNull;
use core::sync::atomic::Ordering;
use critical_section::Mutex;
use generic_array::{ArrayLength, GenericArray};
use lokey::DynContext;
use portable_atomic::AtomicBool;
use rlsf::Tlsf;

declare_const_for_feature_group!(
    /// The allocator pool size for [`OdynLayout`](crate::odyn::OdynLayout).
    ///
    /// This can be configured via the `odyn-allocator-pool-size-*` features. See the
    /// [crate-level documentation](crate) for details.
    ALLOCATOR_POOL_SIZE,
    [
        ("odyn-allocator-pool-size-8k", 8 * 1024),
        ("odyn-allocator-pool-size-16k", 16 * 1024),
        ("odyn-allocator-pool-size-32k", 32 * 1024),
        ("odyn-allocator-pool-size-48k", 48 * 1024),
        ("odyn-allocator-pool-size-64k", 64 * 1024),
    ]
);

static mut ALLOCATOR_POOL: MaybeUninit<[u8; ALLOCATOR_POOL_SIZE]> = MaybeUninit::uninit();

static ALLOCATOR_WAS_INITIALIZED: AtomicBool = AtomicBool::new(false);

static ALLOCATOR: Allocator = Allocator {
    tlsf: Mutex::new(RefCell::new(Tlsf::new())),
};

pub struct Allocator {
    tlsf: Mutex<RefCell<Tlsf<'static, u16, u16, 12, 16>>>,
}

impl Allocator {
    /// Returns the global odyn allocator, initializing its memory pool on the first call.
    pub fn get_or_init() -> &'static Self {
        critical_section::with(|cs| {
            if !ALLOCATOR_WAS_INITIALIZED.swap(true, Ordering::AcqRel) {
                let mut tlsf = ALLOCATOR.tlsf.borrow_ref_mut(cs);
                let pool = core::ptr::addr_of_mut!(ALLOCATOR_POOL).cast::<u8>();
                let block = NonNull::slice_from_raw_parts(
                    NonNull::new(pool).expect("allocator pool pointer is null"),
                    ALLOCATOR_POOL_SIZE,
                );
                // SAFETY: `ALLOCATOR_POOL` is a distinct static allocation that is exclusively
                // owned by `ALLOCATOR` (enforced by `ALLOCATOR_WAS_INITIALIZED`).
                unsafe {
                    tlsf.insert_free_block_ptr(block)
                        .expect("allocator pool is too small");
                }
            }
        });
        &ALLOCATOR
    }

    pub fn allocate_action<A: DynAction + ContainsEntry>(
        &self,
        entry_id: ActionEntryId,
        action: A,
    ) -> Option<AllocatedAction<'_>> {
        let ptr = self.allocate_value(action)?;
        let ptr: NonNull<dyn ErasedDynAction> = ptr;
        Some(AllocatedAction {
            entry_id,
            action: AllocatedBox {
                ptr,
                allocator: self,
            },
        })
    }

    pub(crate) fn allocate_future<'a, F: Future<Output = ()> + 'a>(
        &'a self,
        future: F,
    ) -> Option<ActionFuture<'a>> {
        let ptr = self.allocate_value(future)?;
        let ptr: NonNull<dyn Future<Output = ()> + 'a> = ptr;
        let boxed = AllocatedBox {
            ptr,
            allocator: self,
        };
        // SAFETY: The future lives in a pool allocation and is never moved while pinned.
        Some(unsafe { Pin::new_unchecked(boxed) })
    }

    fn allocate_value<T>(&self, value: T) -> Option<NonNull<T>> {
        let layout = Layout::new::<T>();
        let ptr = self.allocate_raw(layout)?.cast::<T>();
        // SAFETY: `ptr` is properly aligned and valid for writing a `T` (or dangling for ZSTs,
        // which `ptr::write` explicitly permits).
        unsafe { ptr.as_ptr().write(value) };
        Some(ptr)
    }

    fn allocate_raw(&self, layout: Layout) -> Option<NonNull<u8>> {
        if layout.size() == 0 {
            // SAFETY: `Layout::align()` is always a non-zero power of two.
            let align = unsafe { NonZeroUsize::new_unchecked(layout.align()) };
            return Some(NonNull::without_provenance(align));
        }
        critical_section::with(|cs| self.tlsf.borrow_ref_mut(cs).allocate(layout))
    }

    /// Deallocates a block previously allocated by [`Self::allocate_raw`] with the same `layout`.
    ///
    /// # Safety
    ///
    /// - If `layout.size() != 0`, `ptr` must have been returned by [`Self::allocate_raw`] on this
    ///   allocator with the same `layout`, and must not have been deallocated yet.
    unsafe fn deallocate_raw(&self, ptr: NonNull<u8>, layout: Layout) {
        if layout.size() == 0 {
            return;
        }
        critical_section::with(|cs| {
            // SAFETY: Upheld by the caller.
            unsafe { self.tlsf.borrow_ref_mut(cs).deallocate(ptr, layout.align()) };
        });
    }
}

/// A heap-like owned pointer backed by [`Allocator`].
pub struct AllocatedBox<'a, T: ?Sized> {
    ptr: NonNull<T>,
    allocator: &'a Allocator,
}

// SAFETY: `AllocatedBox` exclusively owns `T`, and `Allocator` is `Sync`.
unsafe impl<T: ?Sized + Send> Send for AllocatedBox<'_, T> {}
// SAFETY: `AllocatedBox` only provides shared access to `T` via `&self`, and `Allocator` is `Sync`.
unsafe impl<T: ?Sized + Sync> Sync for AllocatedBox<'_, T> {}

impl<T: ?Sized> Deref for AllocatedBox<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        // SAFETY: `self.ptr` is valid, initialized, and exclusively owned by `self`.
        unsafe { self.ptr.as_ref() }
    }
}

impl<T: ?Sized> DerefMut for AllocatedBox<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: `self.ptr` is valid, initialized, and exclusively owned by `self`.
        unsafe { self.ptr.as_mut() }
    }
}

struct DeallocGuard<'a> {
    ptr: NonNull<u8>,
    layout: Layout,
    allocator: &'a Allocator,
}

impl Drop for DeallocGuard<'_> {
    fn drop(&mut self) {
        // SAFETY: `self.ptr` was allocated by `self.allocator` with `self.layout` (or is ZST).
        unsafe { self.allocator.deallocate_raw(self.ptr, self.layout) };
    }
}

impl<T: ?Sized> Drop for AllocatedBox<'_, T> {
    fn drop(&mut self) {
        // SAFETY: `self.ptr` points to a valid, initialized `T` allocated by `self.allocator`
        // (or a dangling aligned pointer if `T` is zero-sized).
        let layout = unsafe { Layout::for_value(self.ptr.as_ref()) };
        let _guard = DeallocGuard {
            ptr: self.ptr.cast::<u8>(),
            layout,
            allocator: self.allocator,
        };
        // SAFETY: `self.ptr` is exclusively owned by this `AllocatedBox` and valid for dropping.
        unsafe { core::ptr::drop_in_place(self.ptr.as_ptr()) };
    }
}

/// A pinned future allocated in [`Allocator`].
pub type ActionFuture<'a> = Pin<AllocatedBox<'a, dyn Future<Output = ()> + 'a>>;

trait ErasedDynAction: Send + Sync + 'static {
    fn on_press<'a>(
        &'a self,
        context: DynContext,
        allocator: &'a Allocator,
    ) -> Option<ActionFuture<'a>>;

    fn on_release<'a>(
        &'a self,
        context: DynContext,
        allocator: &'a Allocator,
    ) -> Option<ActionFuture<'a>>;

    fn contains_entry(&self, entry_id: ActionEntryId) -> bool;
}

impl<A: DynAction + ContainsEntry> ErasedDynAction for A {
    fn on_press<'a>(
        &'a self,
        context: DynContext,
        allocator: &'a Allocator,
    ) -> Option<ActionFuture<'a>> {
        allocator.allocate_future(DynAction::on_press(self, context))
    }

    fn on_release<'a>(
        &'a self,
        context: DynContext,
        allocator: &'a Allocator,
    ) -> Option<ActionFuture<'a>> {
        allocator.allocate_future(DynAction::on_release(self, context))
    }

    fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
        ContainsEntry::contains_entry(self, entry_id)
    }
}

/// A type-erased [`DynAction`] allocated in [`Allocator`].
pub struct AllocatedAction<'a> {
    entry_id: ActionEntryId,
    action: AllocatedBox<'a, dyn ErasedDynAction>,
}

impl AllocatedAction<'_> {
    pub fn on_press(&self, context: DynContext) -> Option<ActionFuture<'_>> {
        self.action.on_press(context, self.action.allocator)
    }

    pub fn on_release(&self, context: DynContext) -> Option<ActionFuture<'_>> {
        self.action.on_release(context, self.action.allocator)
    }

    /// Returns `true` if this action or any of its children has the given action entry ID.
    pub fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
        self.entry_id == entry_id || self.action.contains_entry(entry_id)
    }
}

impl DynAction for AllocatedAction<'static> {
    async fn on_press(&self, context: DynContext) {
        if let Some(future) = AllocatedAction::on_press(self, context) {
            future.await;
        }
    }

    async fn on_release(&self, context: DynContext) {
        if let Some(future) = AllocatedAction::on_release(self, context) {
            future.await;
        }
    }
}

impl<N: ArrayLength> DynActionContainer for GenericArray<AllocatedAction<'static>, N> {
    type NumChildren = N;

    async fn child_on_press(
        &self,
        child_index: usize,
        context: DynContext,
    ) -> Result<(), InvalidChildActionIndex> {
        let action = self
            .get(child_index)
            .ok_or(InvalidChildActionIndex { index: child_index })?;
        if let Some(future) = action.on_press(context) {
            future.await;
        }
        Ok(())
    }

    async fn child_on_release(
        &self,
        child_index: usize,
        context: DynContext,
    ) -> Result<(), InvalidChildActionIndex> {
        let action = self
            .get(child_index)
            .ok_or(InvalidChildActionIndex { index: child_index })?;
        if let Some(future) = action.on_release(context) {
            future.await;
        }
        Ok(())
    }
}

struct State<'a> {
    /// The current action (when idle) or the active action (when pressed).
    ///
    /// `None` while a press or release future is running, because the action is owned by the
    /// worker for the duration of the future.
    slot: Option<AllocatedAction<'a>>,
    /// A replacement waiting to be applied on the next press.
    pending: Option<AllocatedAction<'a>>,
    pressed: bool,
    release_pending: bool,
}

/// A replaceable [`AllocatedAction`] that can be changed while it is running.
///
/// A replacement takes effect on the next press. A release that arrives while `on_press` is still
/// running is deferred until the press future completes.
pub struct AllocatedActionCell<'a> {
    state: Mutex<RefCell<State<'a>>>,
}

impl<'a> AllocatedActionCell<'a> {
    /// Creates a new cell holding `action`.
    pub fn new(action: AllocatedAction<'a>) -> Self {
        Self {
            state: Mutex::new(RefCell::new(State {
                slot: Some(action),
                pending: None,
                pressed: false,
                release_pending: false,
            })),
        }
    }

    /// Requests that the action be replaced.
    ///
    /// If the key is idle, the replacement takes effect immediately. If a press is in progress,
    /// the replacement is applied on the next press.
    pub fn replace(&self, new_action: AllocatedAction<'a>) {
        critical_section::with(|cs| {
            let mut state = self.state.borrow_ref_mut(cs);
            if state.pressed {
                state.pending = Some(new_action);
            } else {
                state.slot = Some(new_action);
            }
        });
    }

    /// Takes the action to run `on_press` on.
    ///
    /// Returns `None` if the key is already pressed or has no action.
    pub fn begin_press(&self) -> Option<AllocatedAction<'a>> {
        critical_section::with(|cs| {
            let mut state = self.state.borrow_ref_mut(cs);
            if state.pressed {
                return None;
            }
            if let Some(new_action) = state.pending.take() {
                state.slot = Some(new_action);
            }
            let action = state.slot.take()?;
            state.pressed = true;
            Some(action)
        })
    }

    /// Stores the action after `on_press` completed.
    ///
    /// Returns the action to run `on_release` on if a release arrived while `on_press` was
    /// running.
    pub fn finish_press(&self, action: AllocatedAction<'a>) -> Option<AllocatedAction<'a>> {
        critical_section::with(|cs| {
            let mut state = self.state.borrow_ref_mut(cs);
            state.slot = Some(action);
            if state.release_pending {
                state.release_pending = false;
                state.slot.take()
            } else {
                None
            }
        })
    }

    /// Takes the action to run `on_release` on.
    ///
    /// Returns `None` if the key is not pressed or if `on_press` is still running (in which case
    /// the release is deferred until the press future completes).
    pub fn begin_release(&self) -> Option<AllocatedAction<'a>> {
        critical_section::with(|cs| {
            let mut state = self.state.borrow_ref_mut(cs);
            if !state.pressed {
                return None;
            }
            if state.slot.is_some() {
                state.slot.take()
            } else {
                state.release_pending = true;
                None
            }
        })
    }

    /// Restores the action after `on_release` completed.
    pub fn finish_release(&self, action: AllocatedAction<'a>) {
        critical_section::with(|cs| {
            let mut state = self.state.borrow_ref_mut(cs);
            state.pressed = false;
            if state.slot.is_none() && state.pending.is_none() {
                state.slot = Some(action);
            }
        });
    }

    /// Returns `true` if a press or release future is currently running.
    pub fn is_pressed(&self) -> bool {
        critical_section::with(|cs| self.state.borrow_ref(cs).pressed)
    }

    /// Returns `true` if the current or pending action contains the given action entry ID.
    pub fn contains_entry(&self, entry_id: ActionEntryId) -> bool {
        critical_section::with(|cs| {
            let state = self.state.borrow_ref(cs);
            state
                .slot
                .as_ref()
                .is_some_and(|action| action.contains_entry(entry_id))
                || state
                    .pending
                    .as_ref()
                    .is_some_and(|action| action.contains_entry(entry_id))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::NoOp;
    use portable_atomic::AtomicUsize;

    struct CountingAction {
        _payload: [u8; 64],
        drops: &'static AtomicUsize,
    }

    impl DynAction for CountingAction {
        async fn on_press(&self, _: DynContext) {}
        async fn on_release(&self, _: DynContext) {}
    }

    impl ContainsEntry for CountingAction {
        fn contains_entry(&self, _entry_id: ActionEntryId) -> bool {
            false
        }
    }

    impl Drop for CountingAction {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::Relaxed);
        }
    }

    struct OversizedAction {
        _payload: [u8; ALLOCATOR_POOL_SIZE + 1],
    }

    impl DynAction for OversizedAction {
        async fn on_press(&self, _: DynContext) {}
        async fn on_release(&self, _: DynContext) {}
    }

    impl ContainsEntry for OversizedAction {
        fn contains_entry(&self, _entry_id: ActionEntryId) -> bool {
            false
        }
    }

    #[test]
    fn allocate_drop_reuse_zst_and_oom() {
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        let allocator = Allocator::get_or_init();

        // Zero-sized actions should not consume pool memory.
        let zst_actions: [_; 64] = core::array::from_fn(|_| {
            allocator
                .allocate_action(0, NoOp)
                .expect("ZST allocation should succeed")
        });
        drop(zst_actions);

        // Oversized allocation should fail gracefully with `None`.
        assert!(
            allocator
                .allocate_action(
                    0,
                    OversizedAction {
                        _payload: [0; ALLOCATOR_POOL_SIZE + 1],
                    },
                )
                .is_none()
        );

        // Allocate, drop, and verify memory is reclaimed for reuse across many iterations.
        for i in 0..32 {
            let action = allocator
                .allocate_action(
                    0,
                    CountingAction {
                        _payload: [i as u8; 64],
                        drops: &DROPS,
                    },
                )
                .expect("allocation should succeed after previous allocations were dropped");
            assert_eq!(DROPS.load(Ordering::Relaxed), i);
            drop(action);
            assert_eq!(DROPS.load(Ordering::Relaxed), i + 1);
        }
    }
}
