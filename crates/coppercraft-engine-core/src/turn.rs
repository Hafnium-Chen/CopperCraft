//! One agent turn is one undo step. While a turn runs its commands are separate steps, so the
//! agent can take back its last one; when it ends they merge into a single step named after the
//! request. What the person changes in between stays a step of its own, and splits the turn there.

use crate::{Session, UNDO_LIMIT};
use coppercraft_model::Project;

/// Title, project and open parts before the change, and whether the running agent turn made it.
pub type Step = (String, Project, Vec<coppercraft_parts::Part>, bool);

#[derive(Clone, Default)]
pub struct Turn {
    title: Option<String>,
    /// A command of the turn is running now.
    pub running: bool,
}

impl Session {
    /// Start an agent turn; its changes will undo together as `title`.
    pub fn begin_turn(&mut self, title: &str) {
        self.end_turn();
        self.turn.title = Some(title.to_string());
    }

    /// Run commands as part of the turn (outside a turn: as usual).
    pub fn in_turn<T>(&mut self, f: impl FnOnce(&mut Session) -> T) -> T {
        self.turn.running = self.turn.title.is_some();
        let out = f(self);
        self.turn.running = false;
        out
    }

    /// End the turn: each unbroken run of its steps becomes one.
    pub fn end_turn(&mut self) {
        let Some(title) = self.turn.title.take() else { return };
        let mut after_own = false;
        for (name, before, parts, own) in std::mem::take(&mut self.undo) {
            if !(own && after_own) {
                self.undo.push_back((if own { title.clone() } else { name }, before, parts, false));
            }
            after_own = own;
        }
        self.redo.iter_mut().for_each(|r| r.3 = false);
    }

    /// How many of the latest steps the running turn made, and how many it can redo.
    pub fn turn_steps(&self) -> (usize, usize) {
        (self.undo.iter().rev().take_while(|u| u.3).count(), self.redo.iter().rev().take_while(|r| r.3).count())
    }

    pub fn push_undo(&mut self, step: Step) {
        if self.undo.len() >= UNDO_LIMIT {
            // The turn's first step holds the design from before it: drop a later one instead.
            let own_start = self.undo.front().is_some_and(|u| u.3) && self.undo.get(1).is_some_and(|u| u.3);
            self.undo.remove(usize::from(own_start));
        }
        self.undo.push_back(step);
    }
}
