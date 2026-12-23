//! One agent turn is one undo step. While a turn runs its commands are separate steps, so the
//! agent can take back its last one; when it ends they merge into a single step named after the
//! request. What the person changes in between stays a step of its own, and splits the turn there.

use crate::{Session, UNDO_LIMIT};
use coppercraft_model::Project;

/// Title, project and open parts before the change, and whether the running agent turn made it.
pub(crate) type Step = (String, Project, Vec<coppercraft_parts::Part>, bool);

#[derive(Clone, Default)]
pub(crate) struct Turn {
    title: Option<String>,
    /// A command of the turn is running now.
    pub(crate) running: bool,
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

    pub(crate) fn push_undo(&mut self, step: Step) {
        if self.undo.len() >= UNDO_LIMIT {
            // The turn's first step holds the design from before it: drop a later one instead.
            let own_start = self.undo.front().is_some_and(|u| u.3) && self.undo.get(1).is_some_and(|u| u.3);
            self.undo.remove(usize::from(own_start));
        }
        self.undo.push_back(step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn add(s: &mut Session, name: &str) {
        s.run("pcb.board.add", json!({"name": name})).unwrap();
    }
    fn titles(s: &Session) -> Vec<String> {
        s.history().0.into_iter().map(String::from).collect()
    }

    #[test]
    fn a_turn_undoes_as_one_step_and_redoes_as_one() {
        let mut s = Session::default();
        add(&mut s, "Mine");
        let before = s.project.clone();
        s.begin_turn("Agent: two boards");
        s.in_turn(|s| add(s, "A"));
        s.in_turn(|s| add(s, "B"));
        assert_eq!((s.history().0.len(), s.turn_steps()), (3, (2, 0)));
        s.in_turn(|s| s.undo());
        assert_eq!(s.turn_steps(), (1, 1));
        s.in_turn(|s| s.redo());
        s.end_turn();
        let after = s.project.clone();
        assert_eq!(titles(&s)[1..], ["Agent: two boards"]);
        assert_eq!(s.undo().as_deref(), Some("Agent: two boards"));
        assert_eq!(s.project.boards, before.boards);
        s.redo();
        assert_eq!(s.project.boards, after.boards);
    }

    #[test]
    fn a_change_the_person_makes_stays_its_own_step() {
        let mut s = Session::default();
        s.begin_turn("Agent: x");
        s.in_turn(|s| add(s, "A"));
        add(&mut s, "Mine");
        assert_eq!(s.turn_steps(), (0, 0));
        s.in_turn(|s| add(s, "B"));
        s.in_turn(|s| add(s, "C"));
        s.end_turn();
        let t = titles(&s);
        assert_eq!((t.len(), &*t[0], &*t[2]), (3, "Agent: x", "Agent: x"));
        assert_ne!(t[1], "Agent: x");
    }

    #[test]
    fn a_turn_longer_than_the_history_still_undoes_to_its_start() {
        let mut s = Session::default();
        add(&mut s, "Mine");
        let before = s.project.boards.clone();
        s.begin_turn("Agent: many");
        for i in 0..UNDO_LIMIT + 5 {
            s.in_turn(|s| add(s, &format!("B{i}")));
        }
        assert_eq!(s.history().0.len(), UNDO_LIMIT);
        s.end_turn();
        s.undo();
        assert_eq!(s.project.boards, before);
    }
}
