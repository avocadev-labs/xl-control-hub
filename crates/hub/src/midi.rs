//! CoreMIDI transport via midir. Port matching is the LCXL3 profile's (`LCXL3 * DAW In/Out`), so
//! the hub opens exactly the ports AvocadoDrums verified on hardware.

use std::sync::mpsc::{self, Receiver};

use avocado_hal::MidiProfile;
use avocado_lcxl3::LaunchControlXl3;
use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};

use crate::transport::{MidiPort, PortProvider};

const CLIENT: &str = "xl-control-hub";

/// Opens the Launch Control XL 3's DAW ports.
#[derive(Default)]
pub struct MidirProvider {
    device: LaunchControlXl3,
}

/// Open midir connections.
pub struct MidirPort {
    _input: MidiInputConnection<()>,
    output: MidiOutputConnection,
    incoming: Receiver<Vec<u8>>,
}

impl PortProvider for MidirProvider {
    fn present(&mut self) -> bool {
        // A fresh client each time, so hot-plug changes are always visible.
        MidiInput::new(CLIENT).is_ok_and(|input| {
            input.ports().iter().any(|p| input.port_name(p).is_ok_and(|n| self.device.matches_input(&n)))
        })
    }

    fn open(&mut self) -> Result<Box<dyn MidiPort>, String> {
        let mut input = MidiInput::new(CLIENT).map_err(|e| e.to_string())?;
        input.ignore(Ignore::None);
        let output = MidiOutput::new(CLIENT).map_err(|e| e.to_string())?;
        let in_port = input
            .ports()
            .into_iter()
            .find(|p| input.port_name(p).is_ok_and(|n| self.device.matches_input(&n)))
            .ok_or("LCXL3 DAW input port not found")?;
        let out_port = output
            .ports()
            .into_iter()
            .find(|p| output.port_name(p).is_ok_and(|n| self.device.matches_output(&n)))
            .ok_or("LCXL3 DAW output port not found")?;
        let output = output.connect(&out_port, CLIENT).map_err(|e| e.to_string())?;
        let (tx, incoming) = mpsc::channel();
        let input = input
            .connect(&in_port, CLIENT, move |_, message, _| drop(tx.send(message.to_vec())), ())
            .map_err(|e| e.to_string())?;
        Ok(Box::new(MidirPort { _input: input, output, incoming }))
    }
}

impl MidiPort for MidirPort {
    fn send(&mut self, message: &[u8]) -> Result<(), String> {
        self.output.send(message).map_err(|e| e.to_string())
    }

    fn receive(&mut self) -> Vec<Vec<u8>> {
        self.incoming.try_iter().collect()
    }
}
