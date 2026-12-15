//! The MIDI transport seen by the hub. Real ports live in [`crate::midi`]; tests use a fake.

/// An open bidirectional connection to the controller's DAW ports.
pub trait MidiPort {
    /// Sends one complete MIDI message. An error means the device is gone.
    fn send(&mut self, message: &[u8]) -> Result<(), String>;
    /// Messages received since the last call, oldest first.
    fn receive(&mut self) -> Vec<Vec<u8>>;
}

/// Finds and opens the controller.
pub trait PortProvider {
    /// True if the controller's ports are in the system port list right now.
    fn present(&mut self) -> bool;
    /// Opens the controller's input and output ports.
    fn open(&mut self) -> Result<Box<dyn MidiPort>, String>;
}
