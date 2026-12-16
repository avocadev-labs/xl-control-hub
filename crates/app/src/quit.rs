//! When the app hands the controller back and exits. Every quit path ends in [`must_shut_down`]:
//! the Quit menu item and the window's Quit button and SIGTERM/SIGINT clear `running` (seen within one
//! refresh); NSApplication terminate (Cmd-Q, logout, restart, an AppleEvent quit) runs tao's
//! `applicationWillTerminate:`, which delivers `Event::LoopDestroyed` before the process exits.
//! Not covered: SIGKILL and crashes of the main thread.

use tao::event::Event;

/// True if the shell must hand the device back now: `running` was cleared, or the event loop is
/// being destroyed (NSApplication terminate).
pub fn must_shut_down<T>(event: &Event<'_, T>, running: bool) -> bool {
    !running || matches!(event, Event::LoopDestroyed)
}
