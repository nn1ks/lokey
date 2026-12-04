import { createContext, createSignal, useContext } from "solid-js";
import type { Accessor, ParentComponent } from "solid-js";
import { supportsSerial } from "./serial";
import type { UsbConnectionEvent, UsbDevice, UsbLike } from "./serial";

export type Writer = {
  write: (data: Uint8Array) => Promise<void>;
};

export type Reader = {
  read: () => Promise<Uint8Array | undefined>;
};

export type SerialPortLike = {
  open(options: { baudRate: number }): Promise<void>;
  close(): Promise<void>;
  addEventListener?(type: "disconnect", listener: () => void): void;
  removeEventListener?(type: "disconnect", listener: () => void): void;
  readable?: ReadableStream<Uint8Array> | null;
  writable?: WritableStream<Uint8Array> | null;
};

export type ConnectionState =
  | { status: "unsupported" }
  | { status: "disconnected" }
  | { status: "connected"; isDemo: true }
  | {
      status: "connected";
      isDemo: false;
      port: SerialPortLike;
      writer: WritableStreamDefaultWriter<Uint8Array>;
      reader: ReadableStreamDefaultReader<Uint8Array>;
    };

export type ConnectionContextValue = {
  connection: Accessor<ConnectionState>;
  connect: (port: SerialPortLike, usbDevice?: UsbDevice) => Promise<void>;
  connectDemo: () => Promise<void>;
  disconnect: () => Promise<void>;
};

export const ConnectionContext = createContext<ConnectionContextValue>();

export const ConnectionProvider: ParentComponent = (props) => {
  const [connection, setConnection] = createSignal<ConnectionState>(
    supportsSerial() ? { status: "disconnected" } : { status: "unsupported" },
  );

  let removeConnectionListeners: (() => void) | undefined;

  const connect = async (port: SerialPortLike, usbDevice?: UsbDevice) => {
    await port.open({ baudRate: 115200 });

    if (!port.readable) {
      throw new Error("The Web Serial port is not readable.");
    }
    if (!port.writable) {
      throw new Error("The Web Serial port is not writable.");
    }

    const writer: WritableStreamDefaultWriter<Uint8Array> =
      port.writable.getWriter();
    const reader: ReadableStreamDefaultReader<Uint8Array> =
      port.readable.getReader();

    let disconnected = false;
    let removeUsbDisconnect: (() => void) | undefined;

    function removeListeners() {
      port.removeEventListener?.("disconnect", handleDisconnect);
      removeUsbDisconnect?.();
      removeUsbDisconnect = undefined;
      removeConnectionListeners = undefined;
    }

    function handleDisconnect() {
      if (disconnected) {
        return;
      }
      disconnected = true;
      removeListeners();
      try {
        writer.releaseLock();
        // void reader.cancel()
        reader.releaseLock();
      } catch (cause) {
        // eslint-disable-next-line no-console
        console.error("Unable to release the Web Serial streams.", cause);
      }
      setConnection({ status: "disconnected" });
    }

    port.addEventListener?.("disconnect", handleDisconnect);

    if (usbDevice) {
      const usb = (navigator as Navigator & { usb?: UsbLike }).usb;
      if (usb) {
        const handleUsbDisconnect = (event: UsbConnectionEvent) => {
          if (event.device !== usbDevice) {
            return;
          }
          handleDisconnect();
        };

        usb.addEventListener("disconnect", handleUsbDisconnect);
        removeUsbDisconnect = () => {
          usb.removeEventListener("disconnect", handleUsbDisconnect);
        };
      }
    }

    removeConnectionListeners = removeListeners;

    setConnection({ status: "connected", port, writer, reader, isDemo: false });
  };

  const connectDemo = async () => {
    setConnection({ status: "connected", isDemo: true });
  };

  const disconnect = async () => {
    const current = connection();

    if (current.status === "connected" && !current.isDemo) {
      try {
        removeConnectionListeners?.();
        await current.reader.cancel();
        current.writer.releaseLock();
        await current.port.close();
        current.reader.releaseLock();
      } catch (cause) {
        // eslint-disable-next-line no-console
        console.error("Unable to close the Web Serial port.", cause);
      }
    }

    setConnection(
      supportsSerial() ? { status: "disconnected" } : { status: "unsupported" },
    );
  };

  const value: ConnectionContextValue = {
    connection,
    connect,
    connectDemo,
    disconnect,
  };

  return (
    <ConnectionContext.Provider value={value}>
      {props.children}
    </ConnectionContext.Provider>
  );
};

export const useConnection = () => {
  const context = useContext(ConnectionContext);

  if (!context) {
    throw new Error("useConnection must be used inside a ConnectionProvider");
  }

  return context;
};
