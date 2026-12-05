#![no_std]
#![no_main]

#[cfg(feature = "defmt")]
use defmt_rtt as _;
use embassy_executor::Spawner;
use embassy_nrf::gpio::{AnyPin, Input, Level, Output, OutputDrive, Pull};
use embassy_nrf::pwm::SimplePwm;
use lokey::storage::DefaultStorageConfig;
use lokey::{AnyState, ComponentSupport, Context, Device, State, external, internal};
use lokey_blink::Blink;
use lokey_keyboard::odyn::action_allocator::{ActionAllocator, BuiltinActionsAllocator};
use lokey_keyboard::switch::IntoSwitch;
use lokey_keyboard::{
    ActionContainer, DirectPins, DirectPinsConfig, KeyboardReport, KeyboardReportState, Layout,
    OdynLayout, Scanner,
};
use lokey_layer::LayerManager;
use lokey_led_array::odyn::OdynHookBundle;
use lokey_led_array::pwm::nrf52840::Pwm;
use lokey_led_array::pwm::{Pwm as _, PwmChannel};
use lokey_led_array::{BlePairingHook, BleProfileHook, BootHook, OdynLedArray};
use lokey_mouse::MouseReportState;
use lokey_nrf::Nrf;
use lokey_odyn::{Message as OdynMessage, OdynCore};
use panic_probe as _;

pub const NUM_KEYS: usize = 36;
pub type NumKeys = <typenum::Const<NUM_KEYS> as typenum::ToUInt>::Output;

#[derive(Default, State)]
pub struct DefaultState {
    #[state(query)]
    pub layer_manager: LayerManager<0>,
    pub keyboard_report: KeyboardReportState,
    pub mouse_report: MouseReportState,
}

#[derive(Clone, lokey::external::ExternalMessage, lokey_usb::external::TxMessage)]
#[allow(clippy::large_enum_variant)]
pub enum TxMessage {
    Odyn(OdynMessage),
    Keyboard(KeyboardReport),
}

pub struct Keyboard;

impl Device for Keyboard {
    type Mcu = Nrf;
    type StorageConfig = DefaultStorageConfig;
    type ExternalTransport = lokey_usb::external::Transport<Nrf, TxMessage, OdynMessage>;
    type InternalTransport = internal::empty::Transport<Nrf>;

    fn mcu_config() -> <Self::Mcu as lokey::Mcu>::Config {
        Default::default()
    }

    fn storage_config() -> Self::StorageConfig {
        DefaultStorageConfig {
            flash_page_range: 0xF0..0x100,
        }
    }

    fn external_transport_config() -> <Self::ExternalTransport as external::Transport>::Config {
        lokey_usb::external::TransportConfig {
            product: Some("keyboard-odyn"),
            serial_number: Some("keyboard-odyn-001"),
            self_powered: true,
            ..Default::default()
        }
    }

    fn internal_transport_config() -> <Self::InternalTransport as internal::Transport>::Config {
        internal::empty::TransportConfig
    }
}

impl<S: AnyState> ComponentSupport<Blink, S> for Keyboard {
    async fn enable(component: Blink, _context: Context<Self, S>) {
        let pin = unsafe { embassy_nrf::peripherals::P0_17::steal() };
        let led = Output::new(pin, Level::Low, OutputDrive::Standard);
        component.run(led).await;
    }
}

impl<S: AnyState, A: ActionContainer<NumChildren = NumKeys>> ComponentSupport<Layout<A>, S>
    for Keyboard
{
    async fn enable(component: Layout<A>, context: Context<Self, S>) {
        component.run(context).await;
    }
}

impl<S: AnyState, A: ActionAllocator> ComponentSupport<OdynLayout<NumKeys, A>, S> for Keyboard {
    async fn enable(component: OdynLayout<NumKeys, A>, context: Context<Self, S>) {
        component.run(context).await;
    }
}

impl<S: AnyState> ComponentSupport<Scanner<DirectPinsConfig, NUM_KEYS>, S> for Keyboard {
    async fn enable(component: Scanner<DirectPinsConfig, NUM_KEYS>, context: Context<Self, S>) {
        let input_pins = unsafe {
            [
                Input::new(
                    embassy_nrf::peripherals::P0_02::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P0_04::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
            ]
        };
        let scanner = DirectPins::new::<NUM_KEYS>(input_pins).continuous::<0>();
        component.run(scanner, context.as_dyn()).await;
    }
}

impl<S: AnyState, H: OdynHookBundle> ComponentSupport<OdynLedArray<4, H>, S> for Keyboard {
    async fn enable(component: OdynLedArray<4, H>, context: Context<Self, S>) {
        let pwm1 = unsafe { embassy_nrf::peripherals::PWM1::steal() };
        let ch0 = unsafe { embassy_nrf::peripherals::P1_11::steal().into::<AnyPin>() };
        let ch1 = unsafe { embassy_nrf::peripherals::P0_05::steal().into::<AnyPin>() };
        let ch2 = unsafe { embassy_nrf::peripherals::P0_04::steal().into::<AnyPin>() };
        let ch3 = unsafe { embassy_nrf::peripherals::P0_29::steal().into::<AnyPin>() };
        let simple_pwm = SimplePwm::new_4ch(
            pwm1,
            ch0,
            ch1,
            ch2,
            ch3,
            &embassy_nrf::pwm::SimpleConfig::default(),
        );
        // frequency = base clock of NRF52840 / prescaler * max_duty
        // frequency = 16MHz / 1 * 1_000 = 16kHz
        let max_duty = 1_000;
        let mut pwm = Pwm::<4>::new(simple_pwm, max_duty);
        let mut channels = pwm.split();
        let channels = channels
            .each_mut()
            .map(|channel| channel as &mut dyn PwmChannel);
        component.run(context, channels).await;
    }
}

impl<S: AnyState> ComponentSupport<OdynCore, S> for Keyboard {
    async fn enable(component: OdynCore, context: Context<Self, S>) {
        component.run(context).await;
    }
}

#[lokey::device]
async fn main(context: Context<Keyboard, DefaultState>, _spawner: Spawner) {
    let odyn_led_array = OdynLedArray::<4, _>::new((BootHook, BlePairingHook, BleProfileHook));

    let scanner = Scanner::<DirectPinsConfig, NUM_KEYS>::new();
    let odyn_layout = OdynLayout::new(BuiltinActionsAllocator);

    let odyn_core = OdynCore {
        device_id: 0x1000_0001,
        device_name: "Lokey Odyn Example",
        device_type: lokey_odyn::protocol::DeviceType::Keyboard,
    };

    context
        .enable_all((
            odyn_core,
            scanner,
            odyn_layout,
            odyn_led_array,
            Blink::new(),
        ))
        .await;
}
