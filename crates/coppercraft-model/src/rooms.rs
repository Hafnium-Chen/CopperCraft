//! Placement rooms. A room is stored as a RoomDefinition rule and nowhere else, so the design
//! rule check, the Altium files and the commands that make rooms all read the same thing.

use crate::geom::{Point, pt};
use crate::pcb::{Board, Rule, RuleKind};
use crate::rules::units::format_length;

/// The corners of a RoomDefinition rule's room: modern polygon vertices (VX0, VY0, ...) or a
/// documented Protel rectangular room. Empty when the rule has no area.
pub fn ring(rule: &Rule) -> Vec<Point> {
    let points: Vec<_> = (0..)
        .map_while(|i| Some(pt(rule.length(&format!("VX{i}"))?.0, rule.length(&format!("VY{i}"))?.0)))
        .collect();
    if points.len() >= 3 {
        return points;
    }
    let coordinate = |name| rule.length(name).map(|length| length.0);
    let (Some(x1), Some(y1), Some(x2), Some(y2)) = (
        coordinate("REGION_X1"), coordinate("REGION_Y1"), coordinate("REGION_X2"), coordinate("REGION_Y2"),
    ) else { return vec![] };
    vec![pt(x1, y1), pt(x2, y1), pt(x2, y2), pt(x1, y2)]
}

/// A board's rooms, as name and corners, in rule order.
pub fn rooms(b: &Board) -> Vec<(String, Vec<Point>)> {
    b.rules.iter().filter(|r| r.kind() == RuleKind::RoomDefinition).map(|r| (r.name().to_string(), ring(r))).collect()
}

/// The scope that matches exactly these parts, by designator: `InComponent('U1') or InComponent('C1')`.
pub fn scope_of(parts: &[String]) -> String {
    parts.iter().map(|d| format!("InComponent('{}')", d.replace('\'', "''"))).collect::<Vec<_>>().join(" or ")
}

/// A rule stores lengths in steps of 0.0001 mil (2.54 nm). Round a corner coordinate away from the
/// room's centre (down on the low side, up on the high side) so the stored room contains the area
/// it was made from, and parts inside that area stay inside.
fn outward(nm: i64, low_side: bool) -> i64 {
    let scaled = i128::from(nm) * 100;
    let steps = if low_side { scaled.div_euclid(254) } else { -(-scaled).div_euclid(254) };
    (steps * 254 + 50).div_euclid(100) as i64
}

/// Add a room as a RoomDefinition rule that keeps its parts inside. Its scope is the component
/// class named after it, as Altium's is. Until the board has that class
/// ([`Board::component_classes`]) or the scope names parts ([`scope_of`]) the room holds none
/// and DRC says so. The error says what to change.
pub fn add(b: &mut Board, name: &str, bottom: bool, corners: &[Point]) -> Result<(), String> {
    // Rule names are unique on a board, whatever the kind.
    match b.rules.iter().find(|r| r.name() == name).map(Rule::kind) {
        Some(RuleKind::RoomDefinition) => return Err(format!("there is already a room called {name}: pick another name")),
        Some(kind) => return Err(format!("there is already a {kind} rule called {name}, and a room is a rule too: pick another name for the room")),
        None => {}
    }
    let priority = b.rules.iter().filter(|r| r.kind() == RuleKind::RoomDefinition).map(Rule::priority).max().unwrap_or(0) + 1;
    let mut rule = Rule::new(RuleKind::RoomDefinition, name, priority);
    rule.set_scope1(&format!("InComponentClass('{}')", name.replace('\'', "''")));
    rule.set("CONFINEMENTSTYLE", "ConfineIn");
    rule.set("LAYER", if bottom { "BOTTOM" } else { "TOP" });
    rule.set("LAYERKIND", "SameLayer");
    let (lo, hi) = corners.iter().fold((pt(i64::MAX, i64::MAX), pt(i64::MIN, i64::MIN)), |(lo, hi), p| (pt(lo.x.min(p.x), lo.y.min(p.y)), pt(hi.x.max(p.x), hi.y.max(p.y))));
    let centre = pt(lo.x / 2 + hi.x / 2, lo.y / 2 + hi.y / 2);
    for (i, p) in corners.iter().enumerate() {
        rule.set(&format!("VX{i}"), format_length(outward(p.x, p.x < centre.x)));
        rule.set(&format!("VY{i}"), format_length(outward(p.y, p.y < centre.y)));
    }
    b.rules.push(rule);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_room_contains_the_area_it_was_made_from() {
        let mut b = Board::default();
        // Corners that are not whole 2.54 nm steps, on both sides of zero.
        let (lo, hi) = (pt(-1_000_001, 2_000_001), pt(20_000_003, 15_000_007));
        add(&mut b, "Bob's", true, &[lo, pt(hi.x, lo.y), hi, pt(lo.x, hi.y)]).unwrap();
        let rule = &b.rules[0];
        assert_eq!((rule.get("LAYER"), rule.get("CONFINEMENTSTYLE"), rule.scope1()), (Some("BOTTOM"), Some("ConfineIn"), "InComponentClass('Bob''s')"));
        assert!(rule.warnings().is_empty(), "{:?}", rule.warnings());
        let (name, got) = rooms(&b).remove(0);
        assert_eq!((name.as_str(), got.len()), ("Bob's", 4));
        assert!(got[0].x <= lo.x && got[0].y <= lo.y && got[2].x >= hi.x && got[2].y >= hi.y, "{got:?}");
        assert!(lo.x - got[0].x <= 3 && got[2].y - hi.y <= 3, "{got:?}");
        assert!(add(&mut b, "Bob's", false, &got).unwrap_err().contains("already a room called Bob's"));
        add(&mut b, "Other", false, &got).unwrap();
        assert_eq!(b.rules[1].priority(), 2);
        assert_eq!(scope_of(&["U1".into(), "C'1".into()]), "InComponent('U1') or InComponent('C''1')");
        b.rules.push(Rule::new(RuleKind::Clearance, "Gap", 1));
        assert!(add(&mut b, "Gap", false, &got).unwrap_err().contains("already a Clearance rule called Gap"));
    }
}
