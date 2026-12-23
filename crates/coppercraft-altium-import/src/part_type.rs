//! Altium's component Type in its files. The numbers are the order of `TComponentKind` in
//! Altium's scripting reference. Altium writes types it added later under a second field name, so
//! older versions still open the file: Standard (No BOM) is `COMPONENTKINDVERSION2=5`.

use coppercraft_model::sch::PartType;

/// The types by their Altium number.
const TYPES: [PartType; 6] = [PartType::Standard, PartType::Mechanical, PartType::Graphical, PartType::NetTieInBom, PartType::NetTie, PartType::StandardNoBom];

/// Every field a record may name its type in, the newest last.
pub(crate) const FIELDS: [&str; 3] = ["COMPONENTKIND", "COMPONENTKINDVERSION2", "COMPONENTKINDVERSION3"];

/// The type a record gives, from a lookup of its fields; the number when it is not a known one.
pub(crate) fn read(field: impl Fn(&str) -> Option<i64>) -> Result<PartType, i64> {
    let n = FIELDS.iter().rev().find_map(|k| field(k).filter(|v| *v != 0)).unwrap_or(0);
    usize::try_from(n).ok().and_then(|i| TYPES.get(i)).copied().ok_or(n)
}

/// The field and number that say `kind`. None for Standard, which has no field, and an error for
/// a type whose number is not known (Jumper).
pub(crate) fn field(kind: PartType) -> Result<Option<(&'static str, usize)>, &'static str> {
    match TYPES.iter().position(|t| *t == kind) {
        Some(0) => Ok(None),
        Some(n) => Ok(Some((FIELDS[usize::from(n > 4)], n))),
        None => Err("the part Type Jumper (Altium's number for it is not known: set the Type in Altium)"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_type_reads_back_from_the_field_it_is_written_to() {
        for kind in TYPES {
            let f = field(kind).unwrap();
            assert_eq!(read(|k| f.filter(|f| f.0 == k).map(|f| f.1 as i64)), Ok(kind));
        }
        assert_eq!(field(PartType::StandardNoBom), Ok(Some(("COMPONENTKINDVERSION2", 5))));
        assert!(field(PartType::Jumper).is_err());
        assert_eq!(read(|k| (k == "COMPONENTKINDVERSION3").then_some(6)), Err(6), "an unknown number is reported, not guessed");
    }
}
