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

/// Makes the hub run `route`: switches profile, or hands the controller back. `pick_prk4` is called
/// with the instance key whenever the route selects a linked instance (PRK-4 or DFAM).
pub fn apply_route<P: PortProvider>(hub: &mut Hub<P>, route: &Route, mut pick_prk4: impl FnMut(&str)) {
    let (profile, current) = match route {
        Route::Handback(kind) => {
            // Echo is the idle profile: leaving PRK-4 or AVOCADO DRUMS releases what they hold.
            if hub.profiles().active() != ECHO {
                hub.switch_profile(ECHO);
            }
            hub.hand_back(*kind);
            return;
        }
        Route::Prk4(key) => {
            pick_prk4(key);
            (PRK4, Some(Target::Prk4(key.clone())))
        }
        Route::Dfam(key) => {
            pick_prk4(key);
            (DFAM, Some(Target::Prk4(key.clone())))
        }
        Route::Drums => (DRUMS, Some(Target::Drums)),
        Route::Echo => (ECHO, None),
    };
    hub.resume();
    hub.set_current(current);
    if hub.profiles().active() != profile {
        hub.switch_profile(profile);
    }
}
