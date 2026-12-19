//! Non-blocking TCP client for the AVOCADO DRUMS link (`avocado_link` wire format). Keeps the
//! latest OLED frame and LED colours, sends input, and reconnects when AVOCADO DRUMS restarts.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Instant;

use avocado_hal::{Bitmap, InputEvent, Rgb};
use avocado_link::{Decoder, PROTOCOL_VERSION, ToEditor, ToInstrument, encode_instrument, unpack_frame};

use crate::config::{DRUMS_CONNECT_TIMEOUT, DRUMS_RETRY, DRUMS_SEND_BUFFER};

/// See the module documentation.
pub struct DrumsLink {
    address: SocketAddr,
    stream: Option<TcpStream>,
    decoder: Decoder,
    ready: bool,
    next_try: Option<Instant>,
    frame: Option<Bitmap>,
    leds: Vec<Rgb>,
    status: Vec<String>,
    /// Bytes the socket has not taken yet (it is non-blocking), at most [`DRUMS_SEND_BUFFER`].
    outgoing: Vec<u8>,
    /// The mismatched protocol version already reported, so retries stay quiet.
    reported_mismatch: Option<u8>,
}

impl DrumsLink {
    /// A link that will connect to `address` on the first [`Self::poll`].
    pub fn new(address: SocketAddr) -> Self {
        Self {
            address,
            stream: None,
            decoder: Decoder::default(),
            ready: false,
            next_try: None,
            frame: None,
            leds: Vec::new(),
            status: Vec::new(),
            outgoing: Vec::new(),
            reported_mismatch: None,
        }
    }

    /// True once AVOCADO DRUMS has said hello with our protocol version.
    pub fn connected(&self) -> bool {
        self.ready
    }

    /// The last OLED frame, exactly as AVOCADO DRUMS renders it for the device.
    pub fn frame(&self) -> Option<&Bitmap> {
        self.frame.as_ref()
    }

    /// The last LED colours, in `avocado_lcxl3::led_controls()` order.
    pub fn leds(&self) -> &[Rgb] {
        &self.leds
    }

    /// Status lines since the last call.
    pub fn take_status(&mut self) -> Vec<String> {
        std::mem::take(&mut self.status)
    }

    /// Connects when due, then reads and applies everything that has arrived. Never blocks longer
    /// than the connect timeout.
    pub fn poll(&mut self, now: Instant) {
        if self.stream.is_none() {
            self.try_connect(now);
        }
        self.read();
        self.flush();
        while let Some(message) = self.decoder.next_for_editor() {
            match message {
                Ok(message) => self.apply(message),
                Err(e) => return self.drop_link(&format!("bad message: {e:?}")),
            }
        }
    }

    /// Sends one control event; it enters AVOCADO DRUMS' input path like the hardware's.
    pub fn send_input(&mut self, event: InputEvent) {
        if !self.ready {
            return;
        }
        let bytes = encode_instrument(&ToInstrument::Input(event));
        if self.outgoing.len() + bytes.len() > DRUMS_SEND_BUFFER {
            return self.drop_link("LAUNCHCONTROL DRUMS is not reading");
        }
        self.outgoing.extend_from_slice(&bytes);
        self.flush();
    }

    /// Writes as much of the outgoing buffer as the socket takes now; the rest waits for the next call.
    fn flush(&mut self) {
        while !self.outgoing.is_empty() {
            let Some(stream) = self.stream.as_mut() else { return };
            match stream.write(&self.outgoing) {
                Ok(0) => return self.drop_link("LAUNCHCONTROL DRUMS closed the link"),
                Ok(n) => {
                    self.outgoing.drain(..n);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return self.drop_link(&format!("send failed: {e}")),
            }
        }
    }

    fn try_connect(&mut self, now: Instant) {
        if self.next_try.is_some_and(|t| now < t) {
            return;
        }
        self.next_try = Some(now + DRUMS_RETRY);
        let Ok(stream) = TcpStream::connect_timeout(&self.address, DRUMS_CONNECT_TIMEOUT) else { return };
        // Small writes (one input event) must leave at once; reads must never stall the loop.
        if stream.set_nodelay(true).is_err() || stream.set_nonblocking(true).is_err() {
            return;
        }
        self.stream = Some(stream);
    }

    fn read(&mut self) {
        let mut buffer = [0u8; 4096];
        loop {
            let Some(stream) = self.stream.as_mut() else { return };
            match stream.read(&mut buffer) {
                Ok(0) => return self.drop_link("LAUNCHCONTROL DRUMS closed the link"),
                Ok(n) => self.decoder.push(&buffer[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return self.drop_link(&format!("read failed: {e}")),
            }
        }
    }

    fn apply(&mut self, message: ToEditor) {
        match message {
            ToEditor::Hello { version } if version == PROTOCOL_VERSION => {
                self.ready = true;
                self.reported_mismatch = None;
                self.status.push(format!("LAUNCHCONTROL DRUMS linked ({})", self.address));
            }
            ToEditor::Hello { version } => {
                // One clear line per mismatched version; the retries every second stay quiet.
                if self.reported_mismatch != Some(version) {
                    self.reported_mismatch = Some(version);
                    self.status.push(format!(
                        "LAUNCHCONTROL DRUMS speaks link protocol {version}, the hub {PROTOCOL_VERSION}: update the older app; retrying quietly"
                    ));
                }
                self.drop_link("protocol mismatch");
            }
            ToEditor::Frame(bytes) => self.frame = Some(unpack_frame(&bytes)),
            ToEditor::Leds(colours) => self.leds = colours,
            ToEditor::Surface(_) => {}
        }
    }

    fn drop_link(&mut self, reason: &str) {
        if self.stream.take().is_some() && self.ready {
            self.status.push(format!("LAUNCHCONTROL DRUMS link down ({reason}); retrying"));
        }
        // Bytes read before the close belong to the dead connection.
        self.decoder = Decoder::default();
        self.outgoing.clear();
        self.ready = false;
        self.frame = None;
        self.leds.clear();
    }
}
