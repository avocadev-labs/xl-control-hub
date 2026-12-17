//! SEQ step gestures (H16, DECISIONS #17): while steps are held, Track ◂ copies the first held step,
//! Track ▸ pastes it onto every held step and Page ▲ clears their locks; Shift+Track ◂ ▸ copy and
//! paste the whole SEQ voice; Shift+Record undoes the last paste or clear from a one-level snapshot
//! the Hub rebuilds with link `step` requests. Nothing here toggles a held step's trig.

use super::Prk4Profile;
use super::screen::VOICE_NAMES;
use super::seq::{STEPS, Step};

/// Clipboards and the undo snapshot.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clipboard {
    step: Option<Step>,
    track: Option<[Step; STEPS]>,
    /// Voice (0-based) and its steps before the last destructive gesture.
    undo: Option<(usize, [Step; STEPS])>,
}

impl Prk4Profile {
    fn clip_say(&mut self, what: &str) {
        let v = self.seq.voice;
        self.say(format!("V{} {} {what}", v + 1, VOICE_NAMES[v]));
    }

    /// Track ◂ with steps held: copies the first held step (trig, accent, options, locks).
    pub(super) fn copy_step(&mut self) {
        self.seq.used = true;
        let Some(&at) = self.seq.held.first().filter(|_| self.seq.known()) else { return };
        let step = self.seq.row().steps[at];
        if step.fixed {
            self.clip_say("VCF: NO COPY");
            return;
        }
        self.seq.clip.step = Some(step);
        self.clip_say(&format!("STEP {:02} COPIED", at + 1));
    }

    /// Track ▸ with steps held: pastes the copied step onto every held step.
    pub(super) fn paste_steps(&mut self) {
        self.seq.used = true;
        let Some(step) = self.seq.clip.step.filter(|_| self.seq.known()) else {
            self.clip_say("NOTHING COPIED");
            return;
        };
        let mut want = self.seq.row();
        for &s in &self.seq.held {
            want.steps[s] = step;
        }
        let count = self.seq.held.len();
        self.edit_with_undo(want);
        self.clip_say(&format!("PASTED x{count}"));
    }

    /// Page ▲ with steps held: removes every lock of the held steps, keeping their trigs.
    pub(super) fn clear_locks(&mut self) {
        self.seq.used = true;
        if !self.seq.known() {
            return;
        }
        let mut want = self.seq.row();
        for &s in &self.seq.held {
            want.steps[s] = want.steps[s].without_locks();
        }
        self.edit_with_undo(want);
        self.clip_say("LOCKS CLEARED");
    }

    /// Shift+Track ◂: copies the SEQ voice's 16 steps.
    pub(super) fn copy_track(&mut self) {
        self.seq.used = true;
        if !self.seq.known() {
            return;
        }
        let steps = self.seq.row().steps;
        if steps.iter().any(|s| s.fixed) {
            self.clip_say("VCF: NO COPY");
            return;
        }
        self.seq.clip.track = Some(steps);
        self.clip_say("TRACK COPIED");
    }

    /// Shift+Track ▸: pastes the copied 16 steps onto the SEQ voice.
    pub(super) fn paste_track(&mut self) {
        self.seq.used = true;
        let Some(steps) = self.seq.clip.track.filter(|_| self.seq.known()) else {
            self.clip_say("NOTHING COPIED");
            return;
        };
        let mut want = self.seq.row();
        want.steps = steps;
        self.edit_with_undo(want);
        self.clip_say("TRACK PASTED");
    }

    /// Shift+Record: restores the steps saved before the last paste or clear (one level).
    pub(super) fn undo_steps(&mut self) {
        // Only take the snapshot once the pattern is known: until then it must survive for a later undo.
        let snapshot = if self.seq.known() { self.seq.clip.undo.take() } else { None };
        let Some((voice, steps)) = snapshot else {
            self.say("NOTHING TO UNDO".to_owned());
            return;
        };
        self.seq.used = true;
        if self.seq.voice != voice {
            self.seq.voice = voice;
            self.seq.held.clear();
        }
        let now = self.seq.row().steps;
        // A VCF lock that was wiped cannot be written back through the link.
        let lost = (0..STEPS).any(|s| steps[s].fixed && !now[s].fixed);
        let mut want = self.seq.row();
        want.steps = steps.map(|s| Step { fixed: false, ..s });
        for s in 0..STEPS {
            if steps[s].fixed && now[s].fixed {
                want.steps[s] = now[s];
            }
        }
        self.edit_steps_to(want);
        self.say(if lost { format!("V{} UNDO (VCF LOST)", voice + 1) } else { format!("V{} UNDO", voice + 1) });
    }

    /// Saves the undo snapshot and moves the SEQ voice's steps to `want`.
    fn edit_with_undo(&mut self, want: super::seq::Row) {
        let old = self.seq.row();
        if old != want {
            self.seq.clip.undo = Some((self.seq.voice, old.steps));
            self.edit_steps_to(want);
        }
    }
}
