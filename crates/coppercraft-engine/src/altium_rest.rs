//! What two designs differ in that [`coppercraft_vcs::diff`] has no line for.

use coppercraft_model::Project;
use coppercraft_vcs::Change;

/// A line for everything that differs from `a` to `b` and that no line of `said` is about.
pub fn rest(_a: &Project, _b: &Project, _said: &[Change]) -> Vec<Change> {
    vec![]
}

#[cfg(test)]
mod tests {
    use crate::altium_merge::rows;
    use coppercraft_model::dimension::Dimension;
    use coppercraft_model::geom::{BoardPlacement, Point, pt};
    use coppercraft_model::impedance::ImpedanceProfile;
    use coppercraft_model::pcb::{self, Board, Layer};
    use coppercraft_model::sch::{self, Sheet};
    use coppercraft_model::variant::StoredVariant;
    use coppercraft_model::{Id, LibraryPin, Model, Param, Project};
    use serde::{Serialize, de::DeserializeOwned};
    use serde_json::{Value, json};

    fn one<T: DeserializeOwned>(v: Value) -> Vec<T> {
        vec![serde_json::from_value(v).unwrap()]
    }

    fn param() -> Vec<Param> {
        vec![Param { name: "A".into(), value: "1".into() }]
    }

    fn pad(id: u64) -> pcb::Item {
        let track = pcb::Kind::Track { layer: Layer::Copper(0), a: pt(0, 0), b: pt(9_000_000, 0), width: 200_000 };
        pcb::Item { id: Id(id), origin: None, net: None, kind: track }
    }

    fn wire(id: u64) -> sch::Item {
        sch::Item { id: Id(id), origin: None, style: Default::default(), kind: sch::Kind::Junction { at: pt(0, 0) } }
    }

    fn part() -> pcb::Component {
        let footprint = pcb::Footprint { name: "F".into(), description: String::new(), items: vec![pad(11)], bodies: vec![] };
        pcb::Component { id: Id(10), origin: None, designator: "R1".into(), placement: BoardPlacement::default(), footprint, params: vec![], unique_id: "U".into(), locked: false, part: "7".into() }
    }

    /// The fields of `full` that can be changed in `base` without a word. The structs below are
    /// written out without `..`, so that a new field stops the build here: give it a value that is
    /// not its default.
    fn unsaid<T: Serialize + DeserializeOwned>(base: &T, full: &T, but: &[&str], project: impl Fn(T) -> Project) -> Vec<String> {
        let (was, full) = (serde_json::to_value(base).unwrap(), serde_json::to_value(full).unwrap());
        let read = |v: &Value| project(serde_json::from_value(v.clone()).unwrap());
        assert_eq!(rows(&read(&was), &read(&was)).1, [""; 0]);
        let mut out = vec![];
        for (k, v) in full.as_object().unwrap().iter().filter(|(k, _)| !but.contains(&k.as_str())) {
            let mut now = was.clone();
            assert_ne!(now.get(k), Some(v), "{k} is the same in both");
            now[k] = v.clone();
            for (a, b) in [(&was, &now), (&now, &was)] {
                if rows(&read(a), &read(b)).1.is_empty() {
                    out.push(k.clone());
                }
            }
        }
        out
    }

    #[test]
    fn every_field_of_a_board_is_told_of() {
        let base = Board { id: Id(1), name: "B".into(), components: vec![part().into()], items: vec![pad(20).into()], ..Default::default() };
        let mut stack = pcb::LayerStack::default();
        stack.layers = one(json!({"layer": null, "name": "Core", "kind": "dielectric", "thickness": 1}));
        let full = Board {
            id: Id(1),
            name: "C".into(),
            file: "C.PcbDoc".into(),
            stack,
            stackup: Some(pcb::ChosenStackup { id: "x".into(), ..Default::default() }),
            outline: vec![pcb::Edge::Line { a: pt(0, 0), b: pt(1, 0) }],
            cutouts: vec![vec![pcb::Edge::Line { a: pt(0, 0), b: pt(1, 0) }]],
            nets: one(json!({"name": "N"})),
            classes: one(json!({"name": "N", "nets": []})),
            component_classes: one(json!({"name": "N", "components": []})),
            pairs: one(json!({"name": "N", "positive": "P", "negative": "N"})),
            pair_classes: one(json!({"name": "N", "pairs": []})),
            schematic_constraints: pcb::SchematicConstraints { pairs: one(json!({"name": "N", "positive": "P", "negative": "N"})), members: vec![] },
            options: Some(pcb::BoardOptions { origin: pt(1, 1), ..Default::default() }),
            rules: vec![pcb::Rule::default()],
            components: vec![pcb::Component { id: Id(12), ..part() }.into()],
            items: vec![pad(21).into()],
            fab: Some(pcb::FabSpec::default()),
            arrays: one(json!({"id": 30, "child": "D", "at": pt(0, 0), "rows": 1, "cols": 1, "spacing": pt(1, 1)})),
            unions: vec![pcb::Union { id: Id(31), members: vec![Id(10), Id(20)] }],
            stripped: vec![pcb::Stripped { id: Id(20), pad: None, layers: vec![Layer::Copper(1)] }],
            shelved: vec![pad(22).into()],
            tables: vec![pcb::FabTable { id: Id(32), kind: pcb::TableKind::Drill, layer: Layer::Mechanical(1), at: pt(0, 0), height: 1 }],
            impedance: vec![ImpedanceProfile::default()],
            imported: 1,
        };
        // `file` is where it is saved. A design read by another importer is refused before this.
        assert_eq!(unsaid(&base, &full, &["id", "file", "imported"], |b| Project { boards: vec![b.into()], ..Default::default() }), [""; 0]);
    }

    #[test]
    fn every_field_of_a_sheet_is_told_of() {
        let base = Sheet { id: Id(1), name: "S".into(), items: vec![wire(20).into(), wire(21).into()], ..Default::default() };
        let full = Sheet {
            id: Id(1),
            name: "T".into(),
            file: "T.SchDoc".into(),
            size: Point { x: 1, y: 1 },
            items: vec![wire(21).into(), wire(20).into()],
            params: param(),
            template: "A".into(),
            system_font: sch::Font { size: 5, face: Default::default() },
            port_xrefs: true,
            frame: sch::SheetFrame { x_zones: 9, ..Default::default() },
            imported: 1,
            guides: vec![sch::Guide { vertical: true, at: 5 }],
            device_items: [(Id(20), sch::DeviceItem::default())].into(),
        };
        assert_eq!(unsaid(&base, &full, &["id", "file", "imported"], |s| Project { sheets: vec![s.into()], ..Default::default() }), [""; 0]);
    }

    #[test]
    fn every_field_of_an_object_is_told_of() {
        let mut footprint = part().footprint;
        footprint.description = "D".into();
        let full = pcb::Component { id: Id(10), origin: None, designator: "R2".into(), placement: BoardPlacement { at: pt(1, 1), ..Default::default() }, footprint, params: param(), unique_id: "V".into(), locked: true, part: "8".into() };
        assert_eq!(unsaid(&part(), &full, &["id"], |c| Project { boards: vec![Board { components: vec![c.into()], ..Default::default() }.into()], ..Default::default() }), [""; 0]);

        let nets: Vec<pcb::Net> = one(json!({"name": "N"}));
        let on = |shelf: bool| {
            let nets = nets.clone();
            move |i: pcb::Item| {
                let (items, shelved) = if shelf { (vec![], vec![i.into()]) } else { (vec![i.into()], vec![]) };
                Project { boards: vec![Board { items, shelved, nets: nets.clone(), ..Default::default() }.into()], ..Default::default() }
            }
        };
        let full = pcb::Item { id: Id(20), origin: None, net: Some(pcb::NetId(0)), kind: pcb::Kind::Dimension(Dimension::default()) };
        for shelf in [false, true] {
            assert_eq!(unsaid(&pad(20), &full, &["id"], on(shelf)), [""; 0]);
        }

        let full = sch::Item { id: Id(20), origin: None, style: sch::Style { color: Some(1), ..Default::default() }, kind: sch::Kind::Junction { at: pt(1, 1) } };
        assert_eq!(unsaid(&wire(20), &full, &["id"], |i| Project { sheets: vec![Sheet { items: vec![i.into()], ..Default::default() }.into()], ..Default::default() }), [""; 0]);
    }

    #[test]
    fn every_field_of_a_project_is_told_of() {
        let full = Project {
            name: "P".into(),
            params: param(),
            sheets: vec![Sheet::default().into()],
            boards: vec![Board::default().into()],
            variants: vec![StoredVariant { name: "V".into(), ..Default::default() }],
            libraries: vec![LibraryPin { name: "L".into(), url: String::new(), rev: String::new(), path: String::new() }],
            harness_types: vec![sch::HarnessType { name: "H".into(), signals: vec![] }],
            models: vec![Model::new(Id(40), "M".into(), vec![])].into(),
            // These four are not in the `.ccprj`: a load keeps ours, and a picture shown on a
            // sheet is told of by the object that shows it.
            logo: Default::default(),
            images: Default::default(),
            templates: Default::default(),
            stamp: Default::default(),
            next_id: 9,
            altium: Some(Default::default()),
        };
        assert_eq!(unsaid(&Project::default(), &full, &["next_id", "altium"], |p| p), [""; 0]);
    }
}
