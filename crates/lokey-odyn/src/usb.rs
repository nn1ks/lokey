use crate::{MAX_MESSAGE_SIZE, Message, message_size};
use embassy_usb::Builder;
use embassy_usb::class::cdc_acm::{self, CdcAcmClass};
use embassy_usb::driver::{Driver, EndpointError};
use lokey::util::{debug, error, info};
use lokey_usb::external::{
    InitRxMessageService, InitTxMessageService, RxMessageService, RxMessageServiceContainer,
    SingleMessageServiceContainer, TxMessageService,
};

const MAX_USB_PACKET_SIZE: usize = 64;

impl lokey_usb::external::TxMessage for Message {
    type MessageService<'d, D: Driver<'d> + 'd> = OdynServiceTx<'d, D>;
}

pub struct OdynServiceTx<'d, D: Driver<'d>> {
    sender: cdc_acm::Sender<'d, D>,
}

impl<'d, D: Driver<'d> + 'd> InitTxMessageService<'d, D> for OdynServiceTx<'d, D> {
    type Params = cdc_acm::State<'d>;
    type RxMessageServiceContainer = SingleMessageServiceContainer<OdynServiceRx<'d, D>>;

    fn create_params() -> Self::Params {
        cdc_acm::State::new()
    }

    fn init(
        builder: &mut Builder<'d, D>,
        state: &'d mut Self::Params,
    ) -> (Self, Self::RxMessageServiceContainer) {
        let cdc_acm = CdcAcmClass::new(builder, state, MAX_USB_PACKET_SIZE as u16);
        let (sender, receiver) = cdc_acm.split();
        let tx_service = Self { sender };
        let rx_service = OdynServiceRx {
            receiver,
            buf: [0u8; MAX_MESSAGE_SIZE],
            len: 0,
        };
        (tx_service, SingleMessageServiceContainer(Some(rx_service)))
    }
}

impl<'d, D: Driver<'d> + 'd> InitRxMessageService<'d, D> for OdynServiceRx<'d, D> {
    type Params = cdc_acm::State<'d>;

    fn create_params() -> Self::Params {
        cdc_acm::State::new()
    }

    fn init<C: RxMessageServiceContainer<'d>>(
        builder: &mut Builder<'d, D>,
        state: &'d mut Self::Params,
        rx_message_service_container: &mut C,
    ) -> Self {
        if let Some(existing) =
            unsafe { rx_message_service_container.take_rx_message_service::<Self>() }
        {
            return existing;
        }
        let cdc_acm = CdcAcmClass::new(builder, state, MAX_USB_PACKET_SIZE as u16);
        let (_sender, receiver) = cdc_acm.split();
        Self {
            receiver,
            buf: [0u8; MAX_MESSAGE_SIZE],
            len: 0,
        }
    }
}

impl<'d, D: Driver<'d>> TxMessageService<Message> for OdynServiceTx<'d, D> {
    async fn send(&mut self, message: Message) {
        let data = match message.encode() {
            Ok(v) => v,
            Err(e) => {
                #[cfg(feature = "defmt")]
                error!("Failed to encode message: {}", defmt::Debug2Format(&e));
                #[cfg(not(feature = "defmt"))]
                error!("Failed to encode message: {:?}", e);
                return;
            }
        };

        for chunk in data.chunks(MAX_USB_PACKET_SIZE) {
            if let Err(e) = self.sender.write_packet(chunk).await {
                error!("Failed to write USB packet: {}", e);
            }
        }
    }
}

impl lokey_usb::external::RxMessage for Message {
    type MessageService<'d, D: Driver<'d> + 'd> = OdynServiceRx<'d, D>;
}

pub struct OdynServiceRx<'d, D: Driver<'d>> {
    receiver: cdc_acm::Receiver<'d, D>,
    /// Buffer for the message currently being received.
    buf: [u8; MAX_MESSAGE_SIZE],
    /// Number of valid bytes in `buf`.
    len: usize,
}

impl<'d, D: Driver<'d>> OdynServiceRx<'d, D> {
    /// Returns the next complete message from the buffer, if any.
    fn take_buffered_message(&mut self) -> Option<Message> {
        let size = message_size(&self.buf[..self.len])?;
        if self.len < size {
            return None;
        }

        let message = match Message::decode(&self.buf[..size]) {
            Ok(v) => v,
            Err(e) => {
                // TODO: send error response
                #[cfg(feature = "defmt")]
                error!("Failed to decode message: {}", defmt::Debug2Format(&e));
                #[cfg(not(feature = "defmt"))]
                error!("Failed to decode message: {:?}", e);
                self.len = 0;
                return None;
            }
        };

        #[cfg(feature = "defmt")]
        debug!("Decoded USB message: {}", defmt::Debug2Format(&message));
        #[cfg(not(feature = "defmt"))]
        debug!("Decoded USB message: {:?}", message);

        // Keep any bytes that belong to the next message.
        let leftover = self.len - size;
        if leftover > 0 {
            self.buf.copy_within(size..self.len, 0);
        }
        self.len = leftover;

        Some(message)
    }
}

impl<'d, D: Driver<'d>> RxMessageService<Message> for OdynServiceRx<'d, D> {
    async fn receive(&mut self) -> Message {
        info!("Waiting for USB connection...");
        self.receiver.wait_connection().await;
        info!("USB connected");
        loop {
            if let Some(message) = self.take_buffered_message() {
                return message;
            }

            info!("Waiting for USB packet...");
            let mut packet = [0u8; MAX_USB_PACKET_SIZE];
            let len = match self.receiver.read_packet(&mut packet).await {
                Ok(v) => v,
                Err(EndpointError::Disabled) => {
                    info!("Waiting for USB connection...");
                    self.receiver.wait_connection().await;
                    info!("USB connected");
                    self.len = 0;
                    continue;
                }
                Err(e @ EndpointError::BufferOverflow) => {
                    error!("Failed to read USB packet: {}", e);
                    self.len = 0;
                    continue;
                }
            };
            info!("Received USB packet ({} bytes)", len);

            let end = self.len + len;
            if end > self.buf.len() {
                error!("USB message exceeds maximum size");
                self.len = 0;
                continue;
            }
            self.buf[self.len..end].copy_from_slice(&packet[..len]);
            self.len = end;
        }
    }
}
