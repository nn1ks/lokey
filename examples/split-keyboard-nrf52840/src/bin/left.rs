#![no_main]
#![no_std]

use embassy_executor::Spawner;
use lokey::Context;
use lokey_keyboard::action::NoOp;
use lokey_keyboard::{DirectPinsConfig, Key, KeyOverride, Scanner, layout};
use lokey_led_array::{
    BlePairingHook, BleProfileHook, BootHook, LedArray, default_gamma_correction,
};
use split_keyboard_nrf52840::{
    DefaultState, KEYBOARD_LEFT_ADDRESS, KeyboardLeft, NUM_KEYS, NUM_LEDS,
};

fn key_override() -> KeyOverride {
    KeyOverride::new(Key::LShift | Key::A, Key::E)
}

#[lokey::device(address = KEYBOARD_LEFT_ADDRESS, message_override = key_override())]
async fn main(context: Context<KeyboardLeft, DefaultState>, _spawner: Spawner) {
    let layout = layout!(
        // Layer 0
        [
            Key::A,
            Key::B,
            Key::C,
            Key::D,
            Key::E,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
            NoOp,
        ],
    );

    let scanner = Scanner::<DirectPinsConfig, NUM_KEYS>::new();

    let hooks = (BootHook, BlePairingHook, BleProfileHook);
    let led_array =
        LedArray::<NUM_LEDS, _>::new(hooks).gamma_correction(|v| default_gamma_correction(v) * 0.2);

    context.enable_all((scanner, layout, led_array)).await;
}
