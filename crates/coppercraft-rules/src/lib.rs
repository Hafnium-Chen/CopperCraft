//! Altium-compatible PCB design rules.
//!
//! - [`Rule`]: one rule, stored as its ordered `KEY=VALUE` pairs so it round-trips exactly, with
//!   typed accessors ([`Rule::values`]) for every Altium rule kind ([`RuleKind`]).
//! - [`RulFile`]: `.RUL` export files, lossless. PcbDoc Rules6 records convert with
//!   [`Rule::from_props`] / [`Rule::to_props`].
//! - [`Query`]: Altium scope expressions, evaluated against any [`ObjectInfo`].
//! - [`RuleSet`]: priority resolution ([`RuleSet::applicable`]) and Altium's default rules.

pub mod kind;
pub mod query;
pub mod rul;
pub mod rule;
pub mod serde_impl;
pub mod set;
pub mod units;
pub mod values;

pub use kind::{Category, RuleKind, SiKind};
pub use query::{Expr, Func, ObjectInfo, ObjectKind, ParseError, Query};
pub use rul::{RulFile, RulLine};
pub use rule::Rule;
pub use set::{RuleSet, applicable, board_wide, of_kind};
pub use units::{Length, format_length, parse_length};
pub use values::RuleValues;
