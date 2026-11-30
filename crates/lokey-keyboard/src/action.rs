use crate::{Key, KeyboardReport, KeyboardReportState};
use core::future::Future;
use core::ops::{AsyncFnMut, AsyncFnOnce};
use core::sync::atomic::Ordering;
use derive_more::{Display, Error};
use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer, WithTimeout};
use generic_array::{ArrayLength, GenericArray};
use lokey::external::toggle;
use lokey::util::{error, unwrap, warn};
use lokey::{Address, AnyState, Context, Device, DynContext};
use lokey_layer::{LayerId, LayerManagerEntry, LayerManagerQuery};
use portable_atomic::AtomicBool;
use seq_macro::seq;
use typenum::Unsigned;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Display, Error)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
#[display("The action container does not have a child at the specified index")]
pub struct InvalidChildActionIndex {
    pub index: usize,
}

pub trait ActionContainer: Send + Sync + 'static {
    type NumChildren: ArrayLength;

    fn child_on_press<D, S>(
        &self,
        child_index: usize,
        context: Context<D, S>,
    ) -> impl Future<Output = Result<(), InvalidChildActionIndex>>
    where
        D: Device,
        S: AnyState;

    fn child_on_release<D, S>(
        &self,
        child_index: usize,
        context: Context<D, S>,
    ) -> impl Future<Output = Result<(), InvalidChildActionIndex>>
    where
        D: Device,
        S: AnyState;
}

pub trait ConcurrentActionContainer: Send + Sync + 'static {
    type NumChildren: ArrayLength;

    fn all_on_press<D, S>(&self, context: Context<D, S>) -> impl Future<Output = ()>
    where
        D: Device,
        S: AnyState;

    fn all_on_release<D, S>(&self, context: Context<D, S>) -> impl Future<Output = ()>
    where
        D: Device,
        S: AnyState;
}

/// Dynamic counterpart to [`ActionContainer`].
pub trait DynActionContainer: Send + Sync + 'static {
    type NumChildren: ArrayLength;

    fn child_on_press(
        &self,
        child_index: usize,
        context: DynContext,
    ) -> impl Future<Output = Result<(), InvalidChildActionIndex>>;

    fn child_on_release(
        &self,
        child_index: usize,
        context: DynContext,
    ) -> impl Future<Output = Result<(), InvalidChildActionIndex>>;
}

/// Dynamic counterpart to [`ConcurrentActionContainer`].
pub trait DynConcurrentActionContainer: Send + Sync + 'static {
    type NumChildren: ArrayLength;

    fn all_on_press(&self, context: DynContext) -> impl Future<Output = ()>;
    fn all_on_release(&self, context: DynContext) -> impl Future<Output = ()>;
}

macro_rules! impl_action_container_for_tuples {
    ($num:literal) => {
        seq!(N in 0..=$num {
            #(impl_action_container_for_tuples!(@ N);)*
        });
    };
    (@ $num:literal) => {
        seq!(N in 0..$num {
            impl<#(A~N,)*> ActionContainer for (#(A~N,)*)
            where
                #(A~N: Action,)*
            {
                type NumChildren = seq!(M in $num..=$num { typenum::U~M });

                async fn child_on_press<D, S>(
                    &self,
                    child_index: usize,
                    #[allow(unused_variables)]
                    context: Context<D, S>,
                ) -> Result<(), InvalidChildActionIndex>
                where
                    D: Device,
                    S: AnyState,
                {
                    match child_index {
                        #(N => Ok(self.N.on_press(context).await),)*
                        _ => Err(InvalidChildActionIndex { index: child_index }),
                    }
                }

                async fn child_on_release<D, S>(
                    &self,
                    child_index: usize,
                    #[allow(unused_variables)]
                    context: Context<D, S>,
                ) -> Result<(), InvalidChildActionIndex>
                where
                    D: Device,
                    S: AnyState,
                {
                    match child_index {
                        #(N => Ok(self.N.on_release(context).await),)*
                        _ => Err(InvalidChildActionIndex { index: child_index }),
                    }
                }
            }

            impl<#(A~N,)*> ConcurrentActionContainer for (#(A~N,)*)
            where
                #(A~N: Action,)*
            {
                type NumChildren = seq!(M in $num..=$num { typenum::U~M });

                async fn all_on_press<D, S>(
                    &self,
                    #[allow(unused_variables)]
                    context: Context<D, S>
                )
                where
                    D: Device,
                    S: AnyState,
                {
                    futures_util::join!( #(self.N.on_press(context),)* );
                }

                async fn all_on_release<D, S>(
                    &self,
                    #[allow(unused_variables)]
                    context: Context<D, S>
                )
                where
                    D: Device,
                    S: AnyState,
                {
                    futures_util::join!( #(self.N.on_release(context),)* );
                }
            }
        });
    };
}

impl_action_container_for_tuples!(16);

macro_rules! impl_dyn_action_container_for_tuples {
    ($num:literal) => {
        seq!(N in 0..=$num {
            #(impl_dyn_action_container_for_tuples!(@ N);)*
        });
    };
    (@ $num:literal) => {
        seq!(N in 0..$num {
            impl<#(A~N,)*> DynActionContainer for (#(A~N,)*)
            where
                #(A~N: DynAction,)*
            {
                type NumChildren = seq!(M in $num..=$num { typenum::U~M });

                async fn child_on_press(
                    &self,
                    child_index: usize,
                    #[allow(unused_variables)]
                    context: DynContext,
                ) -> Result<(), InvalidChildActionIndex> {
                    match child_index {
                        #(N => Ok(self.N.on_press(context).await),)*
                        _ => Err(InvalidChildActionIndex { index: child_index }),
                    }
                }

                async fn child_on_release(
                    &self,
                    child_index: usize,
                    #[allow(unused_variables)]
                    context: DynContext,
                ) -> Result<(), InvalidChildActionIndex> {
                    match child_index {
                        #(N => Ok(self.N.on_release(context).await),)*
                        _ => Err(InvalidChildActionIndex { index: child_index }),
                    }
                }
            }

            impl<#(A~N,)*> DynConcurrentActionContainer for (#(A~N,)*)
            where
                #(A~N: DynAction,)*
            {
                type NumChildren = seq!(M in $num..=$num { typenum::U~M });

                async fn all_on_press(
                    &self,
                    #[allow(unused_variables)]
                    context: DynContext,
                ) {
                    futures_util::join!( #(self.N.on_press(context),)* );
                }

                async fn all_on_release(
                    &self,
                    #[allow(unused_variables)]
                    context: DynContext,
                ) {
                    futures_util::join!( #(self.N.on_release(context),)* );
                }
            }
        });
    };
}

impl_dyn_action_container_for_tuples!(16);

pub trait Action: Send + Sync + 'static {
    fn on_press<D, S>(&self, context: Context<D, S>) -> impl Future<Output = ()>
    where
        D: Device,
        S: AnyState;

    fn on_release<D, S>(&self, context: Context<D, S>) -> impl Future<Output = ()>
    where
        D: Device,
        S: AnyState;
}

/// An action that can be used with a dynamically-typed context.
///
/// This is implemented separately from [`Action`] so that actions can choose whether they support
/// [`DynContext`]. Actions that need a concrete context only implement [`Action`].
pub trait DynAction: Send + Sync + 'static {
    fn on_press(&self, context: DynContext) -> impl Future<Output = ()>;
    fn on_release(&self, context: DynContext) -> impl Future<Output = ()>;
}

#[derive(Clone, Copy)]
pub struct NoOp;

impl DynAction for NoOp {
    async fn on_press(&self, _: DynContext) {}

    async fn on_release(&self, _: DynContext) {}
}

impl Action for NoOp {
    async fn on_press<D, S>(&self, _: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
    }

    async fn on_release<D, S>(&self, _: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
    }
}

pub struct Unordered<A> {
    action_container: A,
}

impl<A> Unordered<A> {
    pub const fn new(action_container: A) -> Self {
        Self { action_container }
    }

    /// Returns the child actions.
    pub fn actions(&self) -> &A {
        &self.action_container
    }
}

impl<A: ConcurrentActionContainer> Action for Unordered<A> {
    async fn on_press<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        self.action_container.all_on_press(context).await;
    }

    async fn on_release<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        self.action_container.all_on_release(context).await;
    }
}

impl<A: DynConcurrentActionContainer> DynAction for Unordered<A> {
    async fn on_press(&self, context: DynContext) {
        self.action_container.all_on_press(context).await;
    }

    async fn on_release(&self, context: DynContext) {
        self.action_container.all_on_release(context).await;
    }
}

pub struct Ordered<A> {
    action_container: A,
}

impl<A> Ordered<A> {
    pub const fn new(action_container: A) -> Self {
        Self { action_container }
    }

    /// Returns the child actions.
    pub fn actions(&self) -> &A {
        &self.action_container
    }

    async fn on_press_with<OnPress>(&self, num_children: usize, mut on_press: OnPress)
    where
        OnPress: AsyncFnMut(usize) -> Result<(), InvalidChildActionIndex>,
    {
        for i in 0..num_children {
            let _ = on_press(i).await;
        }
    }

    async fn on_release_with<OnRelease>(&self, num_children: usize, mut on_release: OnRelease)
    where
        OnRelease: AsyncFnMut(usize) -> Result<(), InvalidChildActionIndex>,
    {
        for i in (0..num_children).rev() {
            let _ = on_release(i).await;
        }
    }
}

impl<A: ActionContainer> Action for Ordered<A> {
    async fn on_press<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        self.on_press_with(A::NumChildren::USIZE, async |i| {
            self.action_container.child_on_press(i, context).await
        })
        .await;
    }

    async fn on_release<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        self.on_release_with(A::NumChildren::USIZE, async |i| {
            self.action_container.child_on_release(i, context).await
        })
        .await;
    }
}

impl<A: DynActionContainer> DynAction for Ordered<A> {
    async fn on_press(&self, context: DynContext) {
        self.on_press_with(A::NumChildren::USIZE, async |i| {
            self.action_container.child_on_press(i, context).await
        })
        .await;
    }

    async fn on_release(&self, context: DynContext) {
        self.on_release_with(A::NumChildren::USIZE, async |i| {
            self.action_container.child_on_release(i, context).await
        })
        .await;
    }
}

impl DynAction for Key {
    async fn on_press(&self, context: DynContext) {
        let report = match context.state.try_get::<KeyboardReportState>() {
            Some(report) => report,
            None => {
                error!("Key action requires KeyboardReportState");
                return;
            }
        };
        let keyboard_report = report.modify_and_get(|keyboard_report| {
            keyboard_report.keys.insert(*self);
        });
        if let Err(e) = context.external_channel.try_send(keyboard_report).await {
            error!("Failed to send keyboard report: {:?}", e);
        }
    }

    async fn on_release(&self, context: DynContext) {
        let report = match context.state.try_get::<KeyboardReportState>() {
            Some(report) => report,
            None => {
                error!("Key action requires KeyboardReportState");
                return;
            }
        };
        let keyboard_report = report.modify_and_get(|keyboard_report| {
            keyboard_report.keys.remove(*self);
        });
        if let Err(e) = context.external_channel.try_send(keyboard_report).await {
            error!("Failed to send keyboard report: {:?}", e);
        }
    }
}

impl Action for Key {
    async fn on_press<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        DynAction::on_press(self, context.as_dyn()).await;
    }

    async fn on_release<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        DynAction::on_release(self, context.as_dyn()).await;
    }
}

pub struct Layer {
    pub layer: LayerId,
    layer_manager_entry: Mutex<CriticalSectionRawMutex, Option<LayerManagerEntry>>,
}

impl Layer {
    pub const fn new(layer: LayerId) -> Self {
        Self {
            layer,
            layer_manager_entry: Mutex::new(None),
        }
    }
}

impl DynAction for Layer {
    async fn on_press(&self, context: DynContext) {
        if let Some(entry) = self.layer_manager_entry.lock().await.take() {
            warn!(
                "on_press was called again without calling on_release first for layer {}",
                self.layer.0
            );
            if let Some(layer_manager) = context.state.try_query::<LayerManagerQuery>() {
                layer_manager.remove(entry);
            }
        }
        if let Some(layer_manager) = context.state.try_query::<LayerManagerQuery>() {
            let entry = layer_manager.push(self.layer);
            *self.layer_manager_entry.lock().await = Some(entry);
        }
    }

    async fn on_release(&self, context: DynContext) {
        if let Some(entry) = self.layer_manager_entry.lock().await.take()
            && let Some(layer_manager) = context.state.try_query::<LayerManagerQuery>()
        {
            layer_manager.remove(entry);
        }
    }
}

impl Action for Layer {
    async fn on_press<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        DynAction::on_press(self, context.as_dyn()).await;
    }

    async fn on_release<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        DynAction::on_release(self, context.as_dyn()).await;
    }
}

pub struct PerLayer<A, N: ArrayLength> {
    actions: A,
    layer_ids: GenericArray<LayerId, N>,
    active_action_index: Mutex<CriticalSectionRawMutex, Option<usize>>,
}

impl<A, N: ArrayLength> PerLayer<A, N> {
    pub const fn new(actions: A, layer_ids: GenericArray<LayerId, N>) -> Self {
        Self {
            actions,
            layer_ids,
            active_action_index: Mutex::new(None),
        }
    }

    /// Returns the child actions.
    pub fn actions(&self) -> &A {
        &self.actions
    }

    async fn on_press_with<OnPress>(&self, active_layer_id: LayerId, on_press: OnPress)
    where
        OnPress: AsyncFnOnce(usize) -> Result<(), InvalidChildActionIndex>,
    {
        if let Some(index) = self
            .layer_ids
            .iter()
            .position(|layer_id| *layer_id == active_layer_id)
        {
            *self.active_action_index.lock().await = Some(index);
            unwrap!(on_press(index).await);
        }
    }

    async fn on_release_with<OnRelease>(&self, on_release: OnRelease)
    where
        OnRelease: AsyncFnOnce(usize) -> Result<(), InvalidChildActionIndex>,
    {
        if let Some(index) = *self.active_action_index.lock().await {
            unwrap!(on_release(index).await);
        }
    }
}

impl<A: DynActionContainer<NumChildren = N>, N: ArrayLength> DynAction for PerLayer<A, N> {
    async fn on_press(&self, context: DynContext) {
        if let Some(layer_manager) = context.state.try_query::<LayerManagerQuery>() {
            self.on_press_with(layer_manager.active(), async |index| {
                self.actions.child_on_press(index, context).await
            })
            .await;
        }
    }

    async fn on_release(&self, context: DynContext) {
        self.on_release_with(async |index| self.actions.child_on_release(index, context).await)
            .await;
    }
}

impl<A: ActionContainer<NumChildren = N>, N: ArrayLength> Action for PerLayer<A, N> {
    async fn on_press<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        if let Some(layer_manager) = context.state.try_query::<LayerManagerQuery>() {
            self.on_press_with(layer_manager.active(), async |index| {
                self.actions.child_on_press(index, context).await
            })
            .await;
        }
    }

    async fn on_release<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        self.on_release_with(async |index| self.actions.child_on_release(index, context).await)
            .await;
    }
}

pub struct Toggle<A> {
    action: A,
    active: AtomicBool,
}

impl<A> Toggle<A> {
    pub const fn new(action: A) -> Self {
        Self {
            action,
            active: AtomicBool::new(false),
        }
    }

    /// Returns the child action.
    pub fn action(&self) -> &A {
        &self.action
    }

    async fn on_press_with<OnPress, OnRelease>(&self, on_press: OnPress, on_release: OnRelease)
    where
        OnPress: AsyncFnOnce(),
        OnRelease: AsyncFnOnce(),
    {
        let active = self.active.load(Ordering::SeqCst);
        if active {
            on_release().await;
        } else {
            on_press().await;
        }
        self.active.store(!active, Ordering::SeqCst);
    }
}

impl<A: DynAction> DynAction for Toggle<A> {
    async fn on_press(&self, context: DynContext) {
        self.on_press_with(
            async || self.action.on_press(context).await,
            async || self.action.on_release(context).await,
        )
        .await;
    }

    async fn on_release(&self, _context: DynContext) {}
}

impl<A: Action> Action for Toggle<A> {
    async fn on_press<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        self.on_press_with(
            async || self.action.on_press(context).await,
            async || self.action.on_release(context).await,
        )
        .await;
    }

    async fn on_release<D, S>(&self, _context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
    }
}

pub struct Sticky<A> {
    action: A,
    timeout: Duration,
    ignore_modifiers: bool,
    is_held: AtomicBool,
    was_released: AtomicBool,
}

impl<A> Sticky<A> {
    pub const fn new(action: A) -> Self {
        Self {
            action,
            timeout: Duration::from_secs(1),
            ignore_modifiers: true,
            is_held: AtomicBool::new(false),
            was_released: AtomicBool::new(false),
        }
    }

    /// Returns the child action.
    pub fn action(&self) -> &A {
        &self.action
    }

    pub const fn timeout(mut self, value: Duration) -> Self {
        self.timeout = value;
        self
    }

    pub const fn ignore_modifiers(mut self, value: bool) -> Self {
        self.ignore_modifiers = value;
        self
    }

    async fn on_press_with<OnPress, OnRelease, Next>(
        &self,
        previous_keyboard_report: KeyboardReport,
        mut next: Next,
        on_press: OnPress,
        on_release: OnRelease,
    ) where
        OnPress: AsyncFnOnce(),
        OnRelease: AsyncFnOnce(),
        Next: AsyncFnMut() -> KeyboardReport,
    {
        self.is_held.store(true, Ordering::SeqCst);
        on_press().await;
        let fut1 = async {
            loop {
                let keyboard_report = next().await;
                let new_keys = keyboard_report
                    .keys
                    .difference(previous_keyboard_report.keys);
                if self.ignore_modifiers && new_keys.iter().all(|key| key.is_modifier()) {
                    continue;
                }
                break;
            }
        };
        let _ = fut1.with_timeout(self.timeout).await;
        if !self.is_held.load(Ordering::SeqCst) {
            self.was_released.store(true, Ordering::SeqCst);
            on_release().await;
        }
    }

    async fn on_release_with<OnRelease>(&self, on_release: OnRelease)
    where
        OnRelease: AsyncFnOnce(),
    {
        self.is_held.store(false, Ordering::SeqCst);
        if !self.was_released.load(Ordering::SeqCst) {
            on_release().await;
        }
    }
}

impl<A: DynAction> DynAction for Sticky<A> {
    async fn on_press(&self, context: DynContext) {
        let previous_keyboard_report = match context.state.try_get::<KeyboardReportState>() {
            Some(report) => report.get(),
            None => {
                error!("Sticky action requires KeyboardReportState");
                return;
            }
        };
        let mut observer = unwrap!(context.external_channel.try_observer::<KeyboardReport>());
        self.on_press_with(
            previous_keyboard_report,
            async || observer.next().await,
            async || self.action.on_press(context).await,
            async || self.action.on_release(context).await,
        )
        .await;
    }

    async fn on_release(&self, context: DynContext) {
        self.on_release_with(async || self.action.on_release(context).await)
            .await;
    }
}

impl<A: Action> Action for Sticky<A> {
    async fn on_press<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        let previous_keyboard_report = match context.state.try_get::<KeyboardReportState>() {
            Some(report) => report.get(),
            None => {
                error!("Sticky action requires KeyboardReportState");
                return;
            }
        };
        let mut observer = unwrap!(context.external_channel.try_observer::<KeyboardReport>());
        self.on_press_with(
            previous_keyboard_report,
            async || observer.next().await,
            async || self.action.on_press(context).await,
            async || self.action.on_release(context).await,
        )
        .await;
    }

    async fn on_release<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        self.on_release_with(async || self.action.on_release(context).await)
            .await;
    }
}

pub struct HoldTap<Hold, Tap> {
    hold_action: Hold,
    tap_action: Tap,
    tapping_term: Duration,
    activated_hold: AtomicBool,
    activated_tap: Signal<CriticalSectionRawMutex, ()>,
}

impl<Hold, Tap> HoldTap<Hold, Tap> {
    pub const fn new(hold_action: Hold, tap_action: Tap) -> Self {
        Self {
            hold_action,
            tap_action,
            tapping_term: Duration::from_millis(200),
            activated_hold: AtomicBool::new(false),
            activated_tap: Signal::new(),
        }
    }

    /// Returns the hold action.
    pub fn hold_action(&self) -> &Hold {
        &self.hold_action
    }

    /// Returns the tap action.
    pub fn tap_action(&self) -> &Tap {
        &self.tap_action
    }

    /// Sets how long a key must be pressed to trigger the hold action.
    pub const fn tapping_term(mut self, value: Duration) -> Self {
        self.tapping_term = value;
        self
    }

    async fn on_press_with<HoldPress>(&self, hold_on_press: HoldPress)
    where
        HoldPress: AsyncFnOnce(),
    {
        self.activated_hold.store(false, Ordering::SeqCst);
        self.activated_tap.reset();
        if let Either::First(_) =
            select(Timer::after(self.tapping_term), self.activated_tap.wait()).await
        {
            self.activated_hold.store(true, Ordering::SeqCst);
            hold_on_press().await;
        }
    }

    async fn on_release_with<HoldRelease, TapPress, TapRelease>(
        &self,
        hold_on_release: HoldRelease,
        tap_on_press: TapPress,
        tap_on_release: TapRelease,
    ) where
        HoldRelease: AsyncFnOnce(),
        TapPress: AsyncFnOnce(),
        TapRelease: AsyncFnOnce(),
    {
        if self.activated_hold.load(Ordering::SeqCst) {
            hold_on_release().await;
        } else {
            self.activated_tap.signal(());
            tap_on_press().await;
            Timer::after_millis(10).await;
            tap_on_release().await;
        }
    }
}

impl<Hold: DynAction, Tap: DynAction> DynAction for HoldTap<Hold, Tap> {
    async fn on_press(&self, context: DynContext) {
        self.on_press_with(async || self.hold_action.on_press(context).await)
            .await;
    }

    async fn on_release(&self, context: DynContext) {
        self.on_release_with(
            async || self.hold_action.on_release(context).await,
            async || self.tap_action.on_press(context).await,
            async || self.tap_action.on_release(context).await,
        )
        .await;
    }
}

impl<Hold: Action, Tap: Action> Action for HoldTap<Hold, Tap> {
    async fn on_press<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        self.on_press_with(async || self.hold_action.on_press(context).await)
            .await;
    }

    async fn on_release<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        self.on_release_with(
            async || self.hold_action.on_release(context).await,
            async || self.tap_action.on_press(context).await,
            async || self.tap_action.on_release(context).await,
        )
        .await;
    }
}

pub struct ToggleExternalTransport(pub Address);

impl DynAction for ToggleExternalTransport {
    async fn on_press(&self, context: DynContext) {
        context
            .internal_channel
            .send(toggle::Message::Toggle(self.0))
            .await;
    }

    async fn on_release(&self, _: DynContext) {}
}

impl Action for ToggleExternalTransport {
    async fn on_press<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        DynAction::on_press(self, context.as_dyn()).await;
    }

    async fn on_release<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        DynAction::on_release(self, context.as_dyn()).await;
    }
}

pub struct ActivateExternalTransport(pub Address);

impl DynAction for ActivateExternalTransport {
    async fn on_press(&self, context: DynContext) {
        context
            .internal_channel
            .send(toggle::Message::Activate(self.0))
            .await;
    }

    async fn on_release(&self, _: DynContext) {}
}

impl Action for ActivateExternalTransport {
    async fn on_press<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        DynAction::on_press(self, context.as_dyn()).await;
    }

    async fn on_release<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        DynAction::on_release(self, context.as_dyn()).await;
    }
}

pub struct DeactivateExternalTransport(pub Address);

impl DynAction for DeactivateExternalTransport {
    async fn on_press(&self, context: DynContext) {
        context
            .internal_channel
            .send(toggle::Message::Deactivate(self.0))
            .await;
    }

    async fn on_release(&self, _: DynContext) {}
}

impl Action for DeactivateExternalTransport {
    async fn on_press<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        DynAction::on_press(self, context.as_dyn()).await;
    }

    async fn on_release<D, S>(&self, context: Context<D, S>)
    where
        D: Device,
        S: AnyState,
    {
        DynAction::on_release(self, context.as_dyn()).await;
    }
}

#[cfg(feature = "ble")]
pub use ble::{
    BleClear, BleClearActive, BleClearAll, BleDisconnectActive, BleInternalCentralClear,
    BleInternalPeripheralClear, BleNextProfile, BlePreviousProfile, BleSelectProfile,
};

#[cfg(feature = "ble")]
mod ble {
    use super::*;
    use lokey_ble::external::Message;
    use lokey_ble::internal::{CentralMessage, PeripheralMessage};

    pub struct BleDisconnectActive;

    impl DynAction for BleDisconnectActive {
        async fn on_press(&self, context: DynContext) {
            context
                .internal_channel
                .send(Message::DisconnectActive)
                .await;
        }

        async fn on_release(&self, _context: DynContext) {}
    }

    impl Action for BleDisconnectActive {
        async fn on_press<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_press(self, context.as_dyn()).await;
        }

        async fn on_release<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_release(self, context.as_dyn()).await;
        }
    }

    pub struct BleClear(pub u8);

    impl DynAction for BleClear {
        async fn on_press(&self, context: DynContext) {
            context
                .internal_channel
                .send(Message::Clear {
                    profile_index: self.0,
                })
                .await;
        }

        async fn on_release(&self, _context: DynContext) {}
    }

    impl Action for BleClear {
        async fn on_press<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_press(self, context.as_dyn()).await;
        }

        async fn on_release<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_release(self, context.as_dyn()).await;
        }
    }

    pub struct BleClearActive;

    impl DynAction for BleClearActive {
        async fn on_press(&self, context: DynContext) {
            context.internal_channel.send(Message::ClearActive).await;
        }

        async fn on_release(&self, _context: DynContext) {}
    }

    impl Action for BleClearActive {
        async fn on_press<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_press(self, context.as_dyn()).await;
        }

        async fn on_release<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_release(self, context.as_dyn()).await;
        }
    }

    pub struct BleClearAll;

    impl DynAction for BleClearAll {
        async fn on_press(&self, context: DynContext) {
            context.internal_channel.send(Message::ClearAll).await;
        }

        async fn on_release(&self, _context: DynContext) {}
    }

    impl Action for BleClearAll {
        async fn on_press<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_press(self, context.as_dyn()).await;
        }

        async fn on_release<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_release(self, context.as_dyn()).await;
        }
    }

    pub struct BleSelectProfile(pub u8);

    impl DynAction for BleSelectProfile {
        async fn on_press(&self, context: DynContext) {
            context
                .internal_channel
                .send(Message::SelectProfile { index: self.0 })
                .await;
        }

        async fn on_release(&self, _context: DynContext) {}
    }

    impl Action for BleSelectProfile {
        async fn on_press<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_press(self, context.as_dyn()).await;
        }

        async fn on_release<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_release(self, context.as_dyn()).await;
        }
    }

    pub struct BleNextProfile;

    impl DynAction for BleNextProfile {
        async fn on_press(&self, context: DynContext) {
            context
                .internal_channel
                .send(Message::SelectNextProfile)
                .await;
        }

        async fn on_release(&self, _context: DynContext) {}
    }

    impl Action for BleNextProfile {
        async fn on_press<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_press(self, context.as_dyn()).await;
        }

        async fn on_release<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_release(self, context.as_dyn()).await;
        }
    }

    pub struct BlePreviousProfile;

    impl DynAction for BlePreviousProfile {
        async fn on_press(&self, context: DynContext) {
            context
                .internal_channel
                .send(Message::SelectPreviousProfile)
                .await;
        }

        async fn on_release(&self, _context: DynContext) {}
    }

    impl Action for BlePreviousProfile {
        async fn on_press<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_press(self, context.as_dyn()).await;
        }

        async fn on_release<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_release(self, context.as_dyn()).await;
        }
    }

    pub struct BleInternalCentralClear(pub Address);

    impl DynAction for BleInternalCentralClear {
        async fn on_press(&self, context: DynContext) {
            context
                .internal_channel
                .send(CentralMessage::RemoveBond(self.0))
                .await;
        }

        async fn on_release(&self, _context: DynContext) {}
    }

    impl Action for BleInternalCentralClear {
        async fn on_press<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_press(self, context.as_dyn()).await;
        }

        async fn on_release<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_release(self, context.as_dyn()).await;
        }
    }

    pub struct BleInternalPeripheralClear(pub Address);

    impl DynAction for BleInternalPeripheralClear {
        async fn on_press(&self, context: DynContext) {
            context
                .internal_channel
                .send(PeripheralMessage::RemoveBond(self.0))
                .await;
        }

        async fn on_release(&self, _context: DynContext) {}
    }

    impl Action for BleInternalPeripheralClear {
        async fn on_press<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_press(self, context.as_dyn()).await;
        }

        async fn on_release<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_release(self, context.as_dyn()).await;
        }
    }
}

#[cfg(feature = "usb-ble")]
pub use usb_ble::{SwitchToBle, SwitchToUsb};

#[cfg(feature = "usb-ble")]
mod usb_ble {
    use super::*;
    use lokey_usb_ble::external::{Message, TransportSelection};

    /// Switches the active output to USB.
    ///
    /// Only has an effect if [`lokey_usb_ble::external::Transport`](lokey_usb_ble::external::Transport)
    /// is used as the external transport.
    pub struct SwitchToUsb;

    impl DynAction for SwitchToUsb {
        async fn on_press(&self, context: DynContext) {
            context
                .internal_channel
                .send(Message::SetActive(TransportSelection::Usb))
                .await;
        }

        async fn on_release(&self, _context: DynContext) {}
    }

    impl Action for SwitchToUsb {
        async fn on_press<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_press(self, context.as_dyn()).await;
        }

        async fn on_release<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_release(self, context.as_dyn()).await;
        }
    }

    /// Switches the active output to BLE.
    ///
    /// Only has an effect if [`lokey_usb_ble::external::Transport`](lokey_usb_ble::external::Transport)
    /// is used as the external transport.
    pub struct SwitchToBle;

    impl DynAction for SwitchToBle {
        async fn on_press(&self, context: DynContext) {
            context
                .internal_channel
                .send(Message::SetActive(TransportSelection::Ble))
                .await;
        }

        async fn on_release(&self, _context: DynContext) {}
    }

    impl Action for SwitchToBle {
        async fn on_press<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_press(self, context.as_dyn()).await;
        }

        async fn on_release<D, S>(&self, context: Context<D, S>)
        where
            D: Device,
            S: AnyState,
        {
            DynAction::on_release(self, context.as_dyn()).await;
        }
    }
}
