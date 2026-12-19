//! The runner's choice-following steps, kept in the library so the headless binary and the tests
//! run the same code.

use std::path::Path;

use crate::choice::{ChoiceWatcher, Route, Target};
use crate::hub::Hub;
use crate::transport::PortProvider;

/// Profile indices in the runner's `ProfileManager`.
pub const ECHO: usize = 0;
pub const PRK4: usize = 1;
pub const DRUMS: usize = 2;
pub const DFAM: usize = 3;
pub const QUASAR: usize = 4;
/// Appended last so the indices above (and stored choices) never shift.
pub const LIRA: usize = 5;

/// Re-reads `choice.json` when it changed under us (e.g. by `--pick`) and stores a valid new choice
/// in `choice`. Returns the new choice, `None` when nothing changed.
pub fn poll_choice_file(
    watcher: &mut ChoiceWatcher,
    dir: &Path,
    choice: &mut Option<Target>,
) -> Option<Option<Target>> {
    let changed = watcher.poll(dir)?;
    choice.clone_from(&changed);
    Some(changed)
}

/// The link side of a route change, implemented by the session (and by tests).
pub trait LinkRouting {
    /// Sends what profile `left` queued in `leave()` to the instance that is still picked, or
    /// drops it when that instance is gone (never to the instance picked next).
    fn flush_left(&mut self, left: usize);
    /// Picks the linked instance `key` (PRK-4, DFAM, QUASAR-23 or LIRA-8).
    fn pick(&mut self, key: &str);
}

/// Makes the hub run `route`: switches profile, or hands the controller back. On a profile change
/// the old profile leaves and its requests are flushed (to the old instance) before a new instance
/// is picked, so e.g. PRK-4's neutral macro offsets never reach a DFAM picked in the same step.
pub fn apply_route<P: PortProvider>(hub: &mut Hub<P>, route: &Route, link: &mut impl LinkRouting) {
    let (profile, current, key) = match route {
        Route::Handback(kind) => {
            // Echo is the idle profile: leaving PRK-4 or AVOCADO DRUMS releases what they hold.
            if hub.profiles().active() != ECHO {
                hub.switch_profile_with(ECHO, |left| link.flush_left(left));
            }
            hub.hand_back(*kind);
            return;
        }
        Route::Prk4(key) => (PRK4, Some(Target::Prk4(key.clone())), Some(key)),
        Route::Dfam(key) => (DFAM, Some(Target::Prk4(key.clone())), Some(key)),
        Route::Quasar(key) => (QUASAR, Some(Target::Prk4(key.clone())), Some(key)),
        Route::Lira(key) => (LIRA, Some(Target::Prk4(key.clone())), Some(key)),
        Route::Drums => (DRUMS, Some(Target::Drums), None),
        Route::Echo => (ECHO, None, None),
    };
    hub.resume();
    hub.set_current(current);
    if hub.profiles().active() != profile {
        hub.switch_profile_with(profile, |left| {
            link.flush_left(left);
            key.iter().for_each(|k| link.pick(k));
        });
    } else if let Some(key) = key {
        link.pick(key);
    }
}
