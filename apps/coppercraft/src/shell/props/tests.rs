//! Properties of what is selected.

use std::cell::Cell;

thread_local! {
    /// How many times a view was worked out.
    pub static BUILT: Cell<usize> = const { Cell::new(0) };
}
