import { serial as polyfillSerial } from "web-serial-polyfill";
import type { SerialPortLike } from "./ConnectionContext";

export type SerialLike = {
  requestPort: (options?: {
    filters?: { usbVendorId?: number; usbProductId?: number }[];
  }) => Promise<SerialPortLike>;
};

export type SerialTransport =
  | { kind: "native"; serial: SerialLike }
  | { kind: "polyfill"; serial: SerialLike };

export type UsbDevice = {
  vendorId: number;
  productId: number;
};

export type UsbConnectionEvent = {
  device: UsbDevice;
};

export type UsbLike = {
  requestDevice(options: {
    filters: {
      vendorId?: number;
      productId?: number;
      classCode?: number;
    }[];
  }): Promise<UsbDevice>;
  addEventListener(
    type: "disconnect",
    listener: (event: UsbConnectionEvent) => void,
  ): void;
  removeEventListener(
    type: "disconnect",
    listener: (event: UsbConnectionEvent) => void,
  ): void;
};

const isAndroid = () =>
  typeof navigator !== "undefined" &&
  ((navigator as Navigator & { userAgentData?: { platform?: string } })
    .userAgentData?.platform === "Android" ||
    /Android/i.test(navigator.userAgent));

const nativeUsable = () =>
  typeof navigator !== "undefined" && "serial" in navigator && !isAndroid();

const polyfillUsable = () =>
  typeof navigator !== "undefined" &&
  "usb" in navigator &&
  (isAndroid() || !("serial" in navigator));

export const supportsSerial = () => nativeUsable() || polyfillUsable();

export const getSerialTransport = (): SerialTransport | undefined => {
  if (typeof navigator === "undefined") {
    return undefined;
  }

  if (polyfillUsable()) {
    return {
      kind: "polyfill",
      serial: polyfillSerial as unknown as SerialLike,
    };
  }

  if (nativeUsable()) {
    return {
      kind: "native",
      serial: (navigator as Navigator & { serial: SerialLike }).serial,
    };
  }

  return undefined;
};
