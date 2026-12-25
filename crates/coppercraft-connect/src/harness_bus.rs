//! Buses on harness entries: which nets of two buses are one because a signal harness joins them.
//!
//! An entry `D[0..7]` carries eight nets. On each sheet the bus drawn on the entry says which: its
//! net label, or a port or sheet entry on it, or with none of those the entry's own name. Buses of
//! one range are joined bit by bit, whatever each is called. What cannot be matched is said, and
//! left apart.

use crate::spelling::{fold, same};
use crate::{at_mm, bus_range};
use coppercraft_model::geom::Point;
use coppercraft_model::{Id, Project};
use std::collections::BTreeMap;

/// What is drawn on a harness entry.
pub(crate) enum Drawn {
    Wire,
    /// A bus, with the range names on it.
    Bus(Vec<String>),
}

/// A harness entry with something drawn on it.
pub(crate) struct End {
    pub sheet: usize,
    pub connector: Id,
    pub at: Point,
    pub entry: String,
    pub drawn: Drawn,
}

/// Something to say of one end.
pub(crate) struct Note {
    pub sheet: usize,
    pub at: Point,
    pub connector: Id,
    pub message: String,
}

/// A bus by its sheet and its range name.
pub(crate) type Named<'a> = (usize, &'a str);

/// The range name of the bus at `end`, or what is wrong.
fn name_of(end: &End) -> Result<&str, &'static str> {
    let Drawn::Bus(names) = &end.drawn else { return Err("what is drawn on it is not on a bus") };
    if let Some(own) = names.iter().find(|n| same(n, &end.entry)) {
        return Ok(own);
    }
    match &names[..] {
        [] if bus_range(&end.entry).is_some() => Ok(&end.entry),
        [] => Err("its bus has no net label with a range, as D[0..7]"),
        [first, rest @ ..] if rest.iter().all(|n| same(n, first)) => Ok(first),
        _ => Err("its bus has several names, and none is the entry's"),
    }
}

/// The bus names to join bit by bit, as (sheet, name) and (sheet, name), of the `ends` that one
/// signal of a harness joins; and what could not be joined.
pub(crate) fn join<'a>(project: &Project, ends: &'a [End]) -> (Vec<[Named<'a>; 2]>, Vec<Note>) {
    let (mut joined, mut notes) = (vec![], vec![]);
    if ends.len() < 2 || !ends.iter().any(|e| matches!(e.drawn, Drawn::Bus(_))) {
        return (joined, notes);
    }
    let mut note = |e: &End, why: String| {
        let sheet = &project.sheets[e.sheet].name;
        notes.push(Note { sheet: e.sheet, at: e.at, connector: e.connector, message: format!("harness entry {} at {} on {sheet}: {why}", e.entry, at_mm(e.at)) });
    };
    let mut ranges: BTreeMap<(i64, i64), Named> = BTreeMap::new();
    let mut first: Option<Named> = None;
    for e in ends {
        let name = match name_of(e) {
            Ok(name) => name,
            Err(why) => {
                note(e, format!("{why}, so its nets are not joined to the other end of the harness"));
                continue;
            }
        };
        let Some((_, a, b, _)) = bus_range(name) else { continue };
        let here = (e.sheet, name);
        if let Some(&there) = ranges.get(&(a, b)) {
            if there.0 != here.0 || fold(there.1) != fold(here.1) {
                joined.push([there, here]);
            }
            continue;
        }
        ranges.insert((a, b), here);
        match first {
            Some((sheet, other)) => note(e, format!("its bus is {name} here and {other} on {}, so their nets are not joined; give both the same range in the same order", project.sheets[sheet].name)),
            None => first = Some(here),
        }
    }
    (joined, notes)
}
