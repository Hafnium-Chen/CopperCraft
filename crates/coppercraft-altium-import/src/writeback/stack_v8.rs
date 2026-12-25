//! The layer stack of a new board in Altium's `V8` keys. A current Altium reads the net of an
//! internal plane (`PLANEnNETNAME`) only when the file has them or the V9 ones; with the older
//! `LAYERn*` keys alone the plane has no net. All of it comes from those older keys, already in the
//! record, so the two can not disagree.

use coppercraft_altium::pcb::{Layer as AL, PropRecord};
use coppercraft_model::impedance::profile_guid;

/// The rows as public Altium files have them: the stack from top to bottom, then the layers that
/// are not in it.
struct Rows<'a> {
    rec: &'a mut PropRecord,
    sub: String,
    count: usize,
    gaps: u32,
}

impl Rows<'_> {
    fn old(&self, key: &str) -> Option<String> {
        self.rec.get(key).map(|v| v.trim().to_string())
    }

    fn row(&mut self, id: u32, name: &str, stacked: bool, more: &[(&str, Option<String>)]) {
        let k = format!("LAYER_V8_{}", self.count);
        self.count += 1;
        if stacked {
            self.rec.set(&format!("{k}_{}CONTEXT", self.sub), "0");
            self.rec.set(&format!("{k}_{}USEDBYPRIMS", self.sub), "FALSE");
        }
        self.rec.set(&format!("{k}ID"), &profile_guid(&format!("layer {id}")));
        self.rec.set(&format!("{k}NAME"), name);
        self.rec.set(&format!("{k}LAYERID"), &id.to_string());
        self.rec.set(&format!("{k}USEDBYPRIMS"), if id >> 16 == 0x0104 { "FALSE" } else { "TRUE" });
        for (key, v) in more {
            if let Some(v) = v {
                self.rec.set(&format!("{k}{key}"), v);
            }
        }
    }

    /// A layer by its one byte id, under the name the older keys give it.
    fn layer(&mut self, id: u8, stacked: bool, more: &[(&str, Option<String>)]) {
        let layer = AL::from_id(id);
        if let Some(v7) = layer.v7_id() {
            let name = self.old(&format!("LAYER{id}NAME")).unwrap_or_else(|| layer.name());
            self.row(v7, &name, stacked, more);
        }
    }

    /// What the older keys starting with `p` say of a dielectric or a solder mask.
    fn dielectric(&self, p: &str) -> [(&'static str, Option<String>); 4] {
        [("DIELTYPE", "TYPE"), ("DIELCONST", "CONST"), ("DIELHEIGHT", "HEIGHT"), ("DIELMATERIAL", "MATERIAL")].map(|(new, old)| (new, self.old(&format!("{p}{old}"))))
    }

    fn mask(&mut self, id: u8, p: &str) {
        let mut more = self.dielectric(p).to_vec();
        more.push(("COVERLAY_EXPANSION", Some("0mil".into())));
        self.layer(id, true, &more);
    }

    fn copper(&mut self, id: u8, last: bool) {
        let place = if let AL::Plane(k) = AL::from_id(id) {
            let at = (1..=16).find(|i| self.old(&format!("PLANE{i}PULLBACK.LAYER")) == Some(format!("PLANE{k}")));
            ("PULLBACKDISTANCE", at.and_then(|i| self.old(&format!("PLANE{i}PULLBACK"))).or(Some("20mil".into())))
        } else {
            ("COMPONENTPLACEMENT", Some(match id { 1 => "1", 32 => "2", _ => "0" }.into()))
        };
        let thick = self.old(&format!("LAYER{id}COPTHICK"));
        self.layer(id, true, &[("COPTHICK", thick), place]);
        if !last {
            self.gaps += 1;
            let more = self.dielectric(&format!("LAYER{id}DIEL"));
            self.row(0x0104_0000 + self.gaps, &format!("Dielectric {}", self.gaps), true, &more);
        }
    }
}

/// Add them to the Board6 record of a new file, once its other keys are there.
pub(super) fn write(rec: &mut PropRecord) {
    let copper: Vec<u8> = coppercraft_altium::pcb::stack::Stack::older_copper(rec).into_iter().filter_map(AL::id).collect();
    let Some(&last) = copper.last() else { return };
    let flag = |b: bool| if b { "TRUE" } else { "FALSE" };
    // Altium's style goes by the outermost gap: 0 for layer pairs, a core there, and 1 for
    // internal layer pairs, a prepreg.
    let style = if rec.get("LAYER1DIELTYPE").as_deref() == Some("2") { "1" } else { "0" };
    let (top, bottom) = (flag(rec.contains("TOPHEIGHT")), flag(rec.contains("BOTTOMHEIGHT")));
    let sub = profile_guid("board layer stack");
    for (k, v) in [("STYLE", style), ("ID", &profile_guid("master layer stack")), ("NAME", "Master layer stack"), ("SHOWTOPDIELECTRIC", top), ("SHOWBOTTOMDIELECTRIC", bottom), ("ISFLEX", "FALSE")] {
        rec.set(&format!("LAYERMASTERSTACK_V8{k}"), v);
    }
    let own = [("ID", sub.as_str()), ("NAME", "Board Layer Stack"), ("SHOWTOPDIELECTRIC", top), ("SHOWBOTTOMDIELECTRIC", bottom), ("ISFLEX", "FALSE"), ("SERVICE", "FALSE"), ("USEDBYPRIMS", "FALSE"), ("TYPE", "1")];
    for (k, v) in own {
        rec.set(&format!("LAYERSUBSTACK_V8_0{k}"), v);
    }
    let mut rows = Rows { rec, sub, count: 0, gaps: 0 };
    // Paste, overlay and solder mask, from the outside in.
    rows.layer(35, true, &[]);
    rows.layer(33, true, &[]);
    rows.mask(37, "TOP");
    for &id in &copper {
        rows.copper(id, id == last);
    }
    rows.mask(38, "BOTTOM");
    rows.layer(34, true, &[]);
    rows.layer(36, true, &[]);
    // Drill guide, keep-out, the mechanical layers, drill drawing and multi-layer.
    for id in 55..=74 {
        let on = rows.old(&format!("LAYER{id}MECHENABLED")).filter(|_| (57..=72).contains(&id));
        rows.layer(id, false, &[("MECHENABLED", on)]);
    }
}
