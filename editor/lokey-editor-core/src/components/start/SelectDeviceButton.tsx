import type { Component } from "solid-js";
import { Usb } from "lucide-solid";
import { SerialPort as PolyfillSerialPort } from "web-serial-polyfill";
import { useConnection } from "../../contexts";
import { getSerialTransport } from "../../contexts/serial";
import type { UsbLike } from "../../contexts/serial";
import StartButton from "./StartButton";
import type { StartButtonProps } from "./StartButton";

export type SelectDeviceButtonProps = Omit<
  StartButtonProps,
  "icon" | "label" | "onClick"
>;

export const SelectDeviceButton: Component<SelectDeviceButtonProps> = (
  props,
) => {
  const { connect } = useConnection();

  const selectDevice = async () => {
    const transport = getSerialTransport();
    if (!transport) {
      // eslint-disable-next-line no-console
      console.error("Web Serial API is not available in this browser.");
      return;
    }

    try {
      if (transport.kind === "polyfill") {
        const usb = (navigator as Navigator & { usb?: UsbLike }).usb;
        if (!usb) {
          // eslint-disable-next-line no-console
          console.error("WebUSB API is not available in this browser.");
          return;
        }

        const device = await usb.requestDevice({
          filters: [{ classCode: 2 }],
        });
        const port = new PolyfillSerialPort(
          device as unknown as ConstructorParameters<
            typeof PolyfillSerialPort
          >[0],
        );
        await connect(port, device);
      } else {
        const port = await transport.serial.requestPort();
        await connect(port);
      }
    } catch (cause) {
      if (cause instanceof DOMException && cause.name === "NotFoundError") {
        // eslint-disable-next-line no-console
        console.info("No Web Serial port was selected.");
      } else {
        // eslint-disable-next-line no-console
        console.error("Unable to select or open a Web Serial port.", cause);
      }
    }
  };

  return (
    <StartButton
      {...props}
      icon={Usb}
      label="Select Device"
      onClick={selectDevice}
    />
  );
};

export default SelectDeviceButton;
