// SPDX-License-Identifier: GPL-3.0-or-later
//! The music of the help demo: the family's chiptune, synthesised in memory, started where the picture is.

use crate::app::App;
use std::time::Instant;
use zerocart_ui::demo::TIMELINE;
use zerostack_cardputer3d::chiptune::{self, Track};
use zerostack_cardputer3d::player::Player;

/// The player and the scene jump it was started after.
#[derive(Default)]
pub struct HelpSound(Option<(u32, Player)>);

impl HelpSound {
    /// Starts, restarts after a jump, or stops the music. `quiet`: the screen belongs to another app.
    pub fn follow(&mut self, app: &App, quiet: bool) {
        match app.help_time(Instant::now()).filter(|_| !app.help_muted() && !quiet) {
            Some(t) if self.0.as_ref().map(|s| s.0) != Some(app.help_jumps()) => {
                drop(self.0.take()); // the old player goes first
                let offset = t.rem_euclid(TIMELINE.length());
                self.0 = Some((app.help_jumps(), Player::lazy(|| chiptune::pcm(Track::Demo), chiptune::RATE, offset)));
            }
            Some(_) => {}
            None => self.0 = None,
        }
    }
}
