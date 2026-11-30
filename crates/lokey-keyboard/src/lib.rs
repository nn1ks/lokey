//! # Feature flags
//!
#![doc = document_features::document_features!(feature_label = r#"<span class="stab portability"><code>{feature}</code></span>"#)]
//!
//! #### Resource configuration
//!
//! - <span class="stab portability"><code>odyn-allocator-pool-size-*</code></span>
//!   — Sets the size of the allocator pool for [`OdynLayout`] in bytes where `*` must be one of
//!   the following values: `8k`, `16k`, `32k`, `48k`, `64k`.
//!   If multiple instances of this feature are enabled, the enabled feature with the highest
//!   value will be used.

#![no_std]
#![cfg_attr(docsrs, feature(doc_cfg))]

pub mod action;
#[cfg(feature = "ble")]
pub mod ble;
mod debounce;
mod direct_pins;
mod key;
mod key_override;
mod matrix;
#[cfg(feature = "odyn")]
pub mod odyn;
pub mod switch;
#[cfg(feature = "usb")]
pub mod usb;
mod util;

use action::InvalidChildActionIndex;
pub use action::{Action, ActionContainer};
use core::array;
use core::future::Future;
pub use debounce::Debounce;
pub use direct_pins::{DirectPins, DirectPinsConfig};
use embassy_futures::join::{join, join_array};
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use enumset::EnumSet;
#[doc(hidden)]
pub use generic_array; // Re-exported for use in the `layout!` macro.
use generic_array::GenericArray;
pub use key::{HidReportByte, Key};
pub use key_override::KeyOverride;
use lokey::external::ExternalMessage;
use lokey::util::{debug, error, unwrap};
use lokey::{AnyState, Component, Context, Device, DynContext, internal};
/// Macro for building a [`Layout`].
///
/// The arguments must be arrays where the type of the items must be either an [`Action`] or the
/// symbol `Transparent`. Each array represents a layer and must have the same amount of items as
/// the other arrays. The symbol `Transparent` means that the action at the same position from the
/// previous layer is used or [`NoOp`](action::NoOp) if it is the first layer.
///
/// # Example
///
/// ```no_run
/// # fn with_macro() {
/// use lokey_keyboard::action::{HoldTap, Layer};
/// use lokey_keyboard::{Key, layout};
/// use lokey_layer::LayerId;
///
/// let layout = layout!(
///     // Layer 0
///     [
///         Key::A,
///         HoldTap::new(Key::LControl, Key::B),
///         Layer::new(LayerId(1)),
///     ],
///     // Layer 1
///     [
///         Key::C,
///         Key::D,
///         Transparent, // Has the same action as the previous layer (i.e. Layer::new(LayerId(1)))
///     ],
/// );
/// # }
///
///
/// // The layout built with the macro is equivalent to this layout:
///
/// # fn without_macro() {
/// use lokey_keyboard::{Key, Layout};
/// use lokey_keyboard::action::{HoldTap, Layer, PerLayer};
/// use lokey_layer::LayerId;
///
/// let layout = Layout::new((
///     PerLayer::new(
///         (Key::A, Key::C),
///         [LayerId(0), LayerId(1)].into()
///     ),
///     PerLayer::new(
///         (HoldTap::new(Key::LControl, Key::B), Key::D),
///         [LayerId(0), LayerId(1)].into()
///     ),
///     PerLayer::new(
///         (Layer::new(LayerId(1)), Layer::new(LayerId(1))),
///         [LayerId(0), LayerId(1)].into()
///     ),
/// ));
/// # }
/// ```
#[cfg(feature = "macros")]
pub use lokey_keyboard_macros::layout;
#[doc(hidden)]
pub use lokey_layer; // Re-exported for use in the `layout!` macro.
pub use matrix::{Matrix, MatrixConfig};
#[cfg(feature = "odyn")]
pub use odyn::OdynLayout;
#[doc(hidden)]
pub use typenum; // Re-exported for use in the `layout!` macro.

/// The layout of the keys.
pub struct Layout<A: ActionContainer> {
    actions: A,
}

impl<A: ActionContainer> Component for Layout<A> {}

impl<A: ActionContainer> Layout<A> {
    pub const fn new(actions: A) -> Self {
        Self { actions }
    }

    async fn run_action_worker<D, S, const N: usize>(
        &self,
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
                    if let Err(InvalidChildActionIndex { .. }) = self
                        .actions
                        .child_on_press(key_index as usize, context)
                        .await
                    {
                        error!("Layout has no action at key index {}", key_index);
                    }
                }
                Message::Release { key_index } => {
                    if let Err(InvalidChildActionIndex { .. }) = self
                        .actions
                        .child_on_release(key_index as usize, context)
                        .await
                    {
                        error!("Layout has no action at key index {}", key_index);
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

        let mut receiver = unwrap!(context.internal_channel.receiver::<Message>());
        let action_queue = Channel::<CriticalSectionRawMutex, Message, ACTION_QUEUE_SIZE>::new();

        let receive_messages = async {
            loop {
                let message = receiver.next().await;
                debug!("Received layout message: {}", message);
                action_queue.send(message).await;
            }
        };

        let action_worker_futures = array::from_fn::<_, NUM_ACTION_WORKERS, _>(|_| {
            self.run_action_worker(&action_queue, context)
        });

        join(receive_messages, join_array(action_worker_futures)).await;
    }
}

#[derive(Default)]
pub struct Scanner<C, const NUM_KEYS: usize> {
    config: C,
}

impl<C, const NUM_KEYS: usize> Scanner<C, NUM_KEYS> {
    pub fn new() -> Self
    where
        C: Default,
    {
        Self::default()
    }

    pub const fn with_config(config: C) -> Self {
        Self { config }
    }

    pub async fn run<S: ScannerDriver<NUM_KEYS, Config = C>>(
        self,
        scanner: S,
        context: DynContext,
    ) {
        scanner.run(self.config, context).await;
    }
}

impl<C, const NUM_KEYS: usize> Component for Scanner<C, NUM_KEYS> {}

/// Trait for detecting key presses by scanning pins.
pub trait ScannerDriver<const NUM_KEYS: usize> {
    /// The configuration for this scanner.
    type Config;
    /// Runs the scanner.
    ///
    /// This function should send a [`Message`] to the internal channel for each key press and key
    /// release.
    fn run(self, config: Self::Config, context: DynContext) -> impl Future<Output = ()>;
}

/// A message type for key press and key release events.
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub enum Message {
    /// The key at the specified index was pressed.
    Press { key_index: u16 },
    /// The key at the specified index was released.
    Release { key_index: u16 },
}

impl internal::Message for Message {
    type Size = typenum::U3;

    const TAG: [u8; 4] = [0x7f, 0xc4, 0xf7, 0xc7];

    fn from_bytes(bytes: GenericArray<u8, Self::Size>) -> Option<Self>
    where
        Self: Sized,
    {
        match bytes.into_array::<3>() {
            [0, bytes @ ..] => Some(Message::Press {
                key_index: u16::from_be_bytes(bytes),
            }),
            [1, bytes @ ..] => Some(Message::Release {
                key_index: u16::from_be_bytes(bytes),
            }),
            v => {
                error!("Unknown tag byte: {}", v);
                None
            }
        }
    }

    fn to_bytes(&self) -> GenericArray<u8, Self::Size> {
        match self {
            Message::Press { key_index } => {
                let bytes = key_index.to_be_bytes();
                [0, bytes[0], bytes[1]]
            }
            Message::Release { key_index } => {
                let bytes = key_index.to_be_bytes();
                [1, bytes[0], bytes[1]]
            }
        }
        .into()
    }
}

pub type KeySet = EnumSet<Key>;

#[derive(Debug, Clone, ExternalMessage)]
#[cfg_attr(feature = "defmt", derive(defmt::Format))]
pub struct KeyboardReport {
    pub keys: KeySet,
}

impl Default for KeyboardReport {
    fn default() -> Self {
        Self::empty()
    }
}

impl KeyboardReport {
    pub const fn empty() -> Self {
        Self {
            keys: EnumSet::empty(),
        }
    }

    pub const fn clear(&mut self) {
        self.keys = EnumSet::empty();
    }

    #[cfg(any(feature = "usb", feature = "ble"))]
    pub fn to_hid_report(&self) -> usbd_hid::descriptor::KeyboardReport {
        let mut hid_report = usbd_hid::descriptor::KeyboardReport {
            modifier: 0,
            reserved: 0,
            leds: 0,
            keycodes: [0; 6],
        };
        for key in self.keys {
            match key.to_hid_report_byte() {
                HidReportByte::Key(v) => {
                    if let Some(i) = hid_report.keycodes.iter().position(|keycode| *keycode == 0) {
                        hid_report.keycodes[i] = v;
                    } else {
                        error!("Too many keys pressed at once, only 6 keys can be reported");
                    }
                }
                HidReportByte::Modifier(v) => hid_report.modifier |= v,
            }
        }
        hid_report
    }
}

/// State type for a keyboard report.
///
/// This type contains a [`KeyboardReport`] and provides methods for accessing it and modifying it
/// via interior mutability.
pub struct KeyboardReportState {
    inner: Mutex<CriticalSectionRawMutex, KeyboardReport>,
}

impl Default for KeyboardReportState {
    fn default() -> Self {
        Self::new(KeyboardReport::default())
    }
}

impl KeyboardReportState {
    /// Creates a new [`KeyboardReportState`] with the specified initial keyboard report.
    pub fn new(keyboard_report: KeyboardReport) -> Self {
        Self {
            inner: Mutex::new(keyboard_report),
        }
    }

    /// Gets a clone of the current keyboard report.
    pub fn get(&self) -> KeyboardReport {
        self.inner.lock(|v| v.clone())
    }

    /// Sets the current keyboard report.
    pub fn set(&self, keyboard_report: KeyboardReport) {
        // SAFETY: This method is guaranteed to never be called within another `lock` or `lock_mut`
        //         method as the lock methods are not exposed in the public API of
        //         KeyboardReportState.
        unsafe { self.inner.lock_mut(|report| *report = keyboard_report) };
    }

    /// Modifies the current keyboard report by applying the specified function to it and returns a
    /// clone of the modified report.
    pub fn modify_and_get(&self, f: impl FnOnce(&mut KeyboardReport)) -> KeyboardReport {
        let mut report = self.get();
        f(&mut report);
        self.set(report.clone());
        report
    }
}
