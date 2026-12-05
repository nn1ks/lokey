#![no_std]

#[cfg(feature = "defmt")]
use defmt_rtt as _;
use embassy_nrf::gpio::{AnyPin, Input, Level, Output, OutputDrive, Pull};
use embassy_nrf::pwm::SimplePwm;
use embassy_time::Duration;
use lokey::external::NoMessage;
use lokey::storage::DefaultStorageConfig;
use lokey::{Address, AnyState, ComponentSupport, Context, Device, State, external, internal};
use lokey_blink::Blink;
use lokey_keyboard::switch::IntoSwitch;
use lokey_keyboard::{
    ActionContainer, DirectPins, DirectPinsConfig, KeyboardReport, KeyboardReportState, Layout,
    Scanner,
};
use lokey_layer::LayerManager;
use lokey_led_array::pwm::nrf52840::Pwm;
use lokey_led_array::pwm::{Pwm as _, PwmChannel};
use lokey_led_array::{HookBundle, LedArray};
use lokey_mouse::MouseReportState;
use lokey_nrf::Nrf;
use panic_probe as _;
use trouble_host::prelude::appearance;

pub const KEYBOARD_LEFT_ADDRESS: Address = Address(1);
pub const KEYBOARD_RIGHT_ADDRESS: Address = Address(2);

pub const NUM_KEYS: usize = 36;
pub type NumKeys = <typenum::Const<NUM_KEYS> as typenum::ToUInt>::Output;

pub const NUM_LEDS: usize = 5;

#[derive(Default, State)]
pub struct DefaultState {
    #[state(query)]
    pub layer_manager: LayerManager<0>,
    pub keyboard_report: KeyboardReportState,
    pub mouse_report: MouseReportState,
}

pub struct KeyboardLeft;

impl Device for KeyboardLeft {
    type Mcu = Nrf;
    type StorageConfig = DefaultStorageConfig;
    type ExternalTransport = lokey_ble::external::Transport<Nrf, KeyboardReport, NoMessage>;
    type InternalTransport = lokey_ble::internal::CentralTransport<Nrf>;

    fn mcu_config() -> <Self::Mcu as lokey::Mcu>::Config {
        Default::default()
    }

    fn storage_config() -> Self::StorageConfig {
        DefaultStorageConfig {
            flash_page_range: 0xF0..0x100,
        }
    }

    fn external_transport_config() -> <Self::ExternalTransport as external::Transport>::Config {
        lokey_ble::external::TransportConfig {
            name: "split-keyboard-nrf52840",
            appearance: &appearance::human_interface_device::KEYBOARD,
            min_connection_interval: Some(Duration::from_millis(15)),
            max_connection_interval: Some(Duration::from_millis(30)),
            supervision_timeout: Some(Duration::from_millis(6)),
            ..Default::default()
        }
    }

    fn internal_transport_config() -> <Self::InternalTransport as internal::Transport>::Config {
        lokey_ble::internal::CentralTransportConfig
    }
}

impl<S: AnyState> ComponentSupport<Blink, S> for KeyboardLeft {
    async fn enable(component: Blink, _context: Context<Self, S>) {
        let pin = unsafe { embassy_nrf::peripherals::P0_17::steal() };
        let led = Output::new(pin, Level::Low, OutputDrive::Standard);
        component.run(led).await;
    }
}

impl<S: AnyState, A: ActionContainer<NumChildren = NumKeys>> ComponentSupport<Layout<A>, S>
    for KeyboardLeft
{
    async fn enable(component: Layout<A>, context: Context<Self, S>) {
        component.run(context).await;
    }
}

impl<S: AnyState> ComponentSupport<Scanner<DirectPinsConfig, NUM_KEYS>, S> for KeyboardLeft {
    async fn enable(component: Scanner<DirectPinsConfig, NUM_KEYS>, context: Context<Self, S>) {
        let input_pins = unsafe {
            [
                Input::new(
                    embassy_nrf::peripherals::P0_19::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P0_21::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P0_23::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P1_03::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P1_00::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P0_22::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P1_04::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P1_02::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P1_01::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P0_10::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P0_09::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P1_06::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P1_13::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P1_10::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P1_11::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P0_02::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P0_28::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
                Input::new(
                    embassy_nrf::peripherals::P0_29::steal().into::<AnyPin>(),
                    Pull::Up,
                )
                .into_active_low_switch(),
            ]
        };
        let scanner = DirectPins::new::<NUM_KEYS>(input_pins)
            .map::<0, 4>()
            .map::<1, 14>()
            .map::<2, 24>()
            .map::<3, 3>()
            .map::<4, 13>()
            .map::<5, 23>()
            .map::<6, 2>()
            .map::<7, 12>()
            .map::<8, 22>()
            .map::<9, 1>()
            .map::<10, 11>()
            .map::<11, 21>()
            .map::<12, 0>()
            .map::<13, 10>()
            .map::<14, 20>()
            .map::<15, 30>()
            .map::<16, 31>()
            .map::<17, 32>();

        component.run(scanner, context.as_dyn()).await
    }
}

impl<S: AnyState, H: HookBundle> ComponentSupport<LedArray<NUM_LEDS, H>, S> for KeyboardLeft {
    async fn enable(component: LedArray<NUM_LEDS, H>, context: Context<Self, S>) {
        let pwm0 = unsafe { embassy_nrf::peripherals::PWM0::steal() };
        let pwm1 = unsafe { embassy_nrf::peripherals::PWM1::steal() };
        let ch0 = unsafe { embassy_nrf::peripherals::P0_30::steal().into::<AnyPin>() };
        let ch1 = unsafe { embassy_nrf::peripherals::P0_31::steal().into::<AnyPin>() };
        let ch2 = unsafe { embassy_nrf::peripherals::P0_07::steal().into::<AnyPin>() };
        let ch3 = unsafe { embassy_nrf::peripherals::P1_09::steal().into::<AnyPin>() };
        let ch4 = unsafe { embassy_nrf::peripherals::P0_12::steal().into::<AnyPin>() };
        let pwm_config = embassy_nrf::pwm::SimpleConfig::default();
        let simple_pwm0 = SimplePwm::new_4ch(pwm0, ch0, ch1, ch2, ch3, &pwm_config);
        let simple_pwm1 = SimplePwm::new_1ch(pwm1, ch4, &pwm_config);
        // frequency = base clock of NRF52840 / prescaler * max_duty
        // frequency = 16MHz / 1 * 1_000 = 16kHz
        let max_duty = 1_000;
        let mut led_pwm0 = Pwm::<4>::new(simple_pwm0, max_duty);
        let mut led_pwm1 = Pwm::<1>::new(simple_pwm1, max_duty);
        let [channel0, channel1, channel2, channel3] = led_pwm0.split();
        let [channel4] = led_pwm1.split();
        let mut channels = [channel0, channel1, channel2, channel3, channel4];
        let channels = channels
            .each_mut()
            .map(|channel| channel as &mut dyn PwmChannel);
        component.run(context, channels).await;
    }
}

pub struct KeyboardRight;

impl Device for KeyboardRight {
    type Mcu = Nrf;
    type StorageConfig = DefaultStorageConfig;
    type ExternalTransport = external::empty::Transport<Nrf>;
    type InternalTransport = lokey_ble::internal::PeripheralTransport<Nrf>;

    fn mcu_config() -> <Self::Mcu as lokey::Mcu>::Config {
        Default::default()
    }

    fn storage_config() -> Self::StorageConfig {
        DefaultStorageConfig {
            flash_page_range: 0xF0..0x100,
        }
    }

    fn external_transport_config() -> <Self::ExternalTransport as external::Transport>::Config {
        external::empty::TransportConfig
    }

    fn internal_transport_config() -> <Self::InternalTransport as internal::Transport>::Config {
        lokey_ble::internal::PeripheralTransportConfig
    }
}

impl<S: AnyState> ComponentSupport<Blink, S> for KeyboardRight {
    async fn enable(component: Blink, _context: Context<Self, S>) {
        let pin = unsafe { embassy_nrf::peripherals::P0_17::steal() };
        let led = Output::new(pin, Level::Low, OutputDrive::Standard);
        component.run(led).await;
    }
}

impl<S: AnyState> ComponentSupport<Scanner<DirectPinsConfig, NUM_KEYS>, S> for KeyboardRight {
    async fn enable(component: Scanner<DirectPinsConfig, NUM_KEYS>, context: Context<Self, S>) {
        let input_pins = unsafe {
            [Input::new(
                embassy_nrf::peripherals::P1_11::steal().into::<AnyPin>(),
                Pull::Up,
            )
            .into_active_low_switch()]
        };
        let scanner = DirectPins::new::<NUM_KEYS>(input_pins).continuous::<18>();

        component.run(scanner, context.as_dyn()).await
    }
}
