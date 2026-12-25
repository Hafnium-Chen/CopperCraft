//! Fills6: rectangular copper fills.
//!
//! Main subrecord: header (13), x1, y1, x2, y2 (i32), rotation (f64 degrees).

use super::prim::{Primitive, f64_field, i32_field, prim_type};

prim_type!(Fill, super::prim::kind::FILL, 0, Some(42));

impl Fill {
    i32_field!(x1, set_x1, 13);
    i32_field!(y1, set_y1, 17);
    i32_field!(x2, set_x2, 21);
    i32_field!(y2, set_y2, 25);
    f64_field!(rotation, set_rotation, 29);
}
