//! The undo history as data, and undoing or redoing several steps at once.

use crate::{Command, Error, Result, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&EDIT_HISTORY]
}

/// How many steps `edit.undo` or `edit.redo` should take (default 1), refused when more `steps` are asked for than there are.
pub(super) fn steps(command: &str, v: Value, available: usize) -> Result<usize> {
    #[derive(Deserialize)]
    struct A { steps: Option<usize> }
    let Some(n) = params::<A>(command, if v.is_null() { json!({}) } else { v })?.steps else {
        // A plain undo with nothing to undo does nothing, quietly.
        return Ok(available.min(1));
    };
    if n > available {
        let what = if command == "edit.undo" { "undone" } else { "redone" };
        return Err(Error::Refused(format!("only {available} change{} can be {what}; edit.history lists them", if available == 1 { "" } else { "s" })));
    }
    Ok(n)
}

cmd!(EDIT_HISTORY, "edit.history", "Undo History", "List the changes that can be undone (oldest first, the last one is undone first) and those that can be redone (next first). `edit.undo {\"steps\": 3}` goes back three.", edits: false,
    example: json!({}),
    run: |s, _| {
        let (undo, redo) = s.history();
        Ok(json!({"undo": undo, "redo": redo}))
    });
