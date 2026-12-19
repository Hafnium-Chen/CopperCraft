//! Clipboard and arrange commands: copy, paste, duplicate, align, mirror, and select connected copper.
//! The clipboard is plain JSON (`edit.copy` returns it, `edit.paste` takes it), so an agent can keep
//! several, edit one, or carry it between projects.

use super::{P, Targets, anchor, board_mut, sheet_mut, targets, transform};
use crate::{Command, Error, Result, Sel, Session, params};
use cf_model::geom::{Point, Rect, pt};
use cf_model::{Id, pcb, sch};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn all() -> Vec<&'static Command> {
    vec![&EDIT_COPY, &EDIT_PASTE, &EDIT_DUPLICATE, &EDIT_ALIGN, &EDIT_MIRROR, &PCB_SELECT_CONNECTED]
}

/// Copied objects. `at` is the middle of the copy: paste puts that point where you ask.
#[derive(Serialize, Deserialize)]
struct Clip {
    kind: String,
    at: Point,
    #[serde(default)]
    sheet_items: Vec<sch::Item>,
    #[serde(default)]
    board_items: Vec<pcb::Item>,
    #[serde(default)]
    components: Vec<pcb::Component>,
}

fn collect(s: &Session, items: &[Sel]) -> Result<Clip> {
    let mut clip = Clip { kind: String::new(), at: Point::ZERO, sheet_items: vec![], board_items: vec![], components: vec![] };
    let mut bounds = Rect::EMPTY;
    for &sel in items {
        let kind = match sel {
            Sel::Sheet { .. } => "sheet",
            Sel::Board { .. } => "board",
        };
        if clip.kind.is_empty() {
            clip.kind = kind.into();
        } else if clip.kind != kind {
            return Err(Error::Refused("the selection mixes schematic and board objects; copy them one editor at a time".into()));
        }
        match sel {
            Sel::Sheet { sheet, id } => {
                let sh = s.project.sheets.get(sheet).ok_or_else(|| Error::Refused(format!("no sheet {sheet}")))?;
                clip.sheet_items.push(sh.items.iter().find(|i| i.id == Id(id)).ok_or_else(|| Error::Refused(format!("no item {id} on sheet {sheet}")))?.clone());
            }
            Sel::Board { board, id } => {
                let b = s.project.boards.get(board).ok_or_else(|| Error::Refused(format!("no board {board}")))?;
                if let Some(c) = b.components.iter().find(|c| c.id == Id(id)) {
                    clip.components.push(c.clone());
                } else {
                    clip.board_items.push(b.items.iter().find(|i| i.id == Id(id)).ok_or_else(|| Error::Refused(format!("no item {id} on board {board}")))?.clone());
                }
            }
        }
        if let Some(r) = extent(s, sel) {
            bounds = bounds.union(r);
        }
    }
    if !bounds.is_empty() {
        clip.at = bounds.centre();
    }
    Ok(clip)
}

/// "R12" -> "R?": a pasted part gets a fresh designator when the design is annotated again.
fn unannotated(d: &str) -> String {
    format!("{}?", d.trim_end_matches('?').trim_end_matches(|c: char| c.is_ascii_digit()))
}

fn insert(s: &mut Session, clip: Clip, delta: Point, target: usize) -> Result<Vec<Sel>> {
    let mut out = vec![];
    match clip.kind.as_str() {
        "sheet" => {
            for mut item in clip.sheet_items {
                item.id = s.project.new_id();
                item.origin = None;
                if let sch::Kind::Component(c) = &mut item.kind {
                    c.designator = unannotated(&c.designator);
                    c.unique_id.clear();
                }
                out.push(Sel::Sheet { sheet: target, id: item.id.0 });
                sheet_mut(s, target)?.items.push(item);
            }
        }
        "board" => {
            for mut item in clip.board_items {
                item.id = s.project.new_id();
                item.origin = None;
                out.push(Sel::Board { board: target, id: item.id.0 });
                board_mut(s, target)?.items.push(item);
            }
            for mut c in clip.components {
                c.id = s.project.new_id();
                c.origin = None;
                c.designator = unannotated(&c.designator);
                c.unique_id.clear();
                out.push(Sel::Board { board: target, id: c.id.0 });
                board_mut(s, target)?.components.push(c);
            }
        }
        k => return Err(Error::Refused(format!("this is not a Coppercraft clipboard (kind `{k}`); use the JSON edit.copy returned"))),
    }
    for &sel in &out {
        match transform(s, sel, &|p| p + delta, 0.0) {
            // Drawing shapes cannot move yet; they paste in place.
            Ok(()) | Err(Error::Soon(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

fn index_of(sels: &[Sel]) -> usize {
    match sels.first() {
        Some(Sel::Sheet { sheet, .. }) => *sheet,
        Some(Sel::Board { board, .. }) => *board,
        None => 0,
    }
}

cmd!(EDIT_COPY, "edit.copy", "Copy", "Copy `items` (or the selection) and return the clipboard JSON. Nothing in the design changes.", edits: false,
    example: json!({"items": [{"in": "sheet", "sheet": 0, "id": 12}]}),
    run: |s, v| {
        let items = targets(s, params("edit.copy", v)?)?;
        let clip = collect(s, &items)?;
        Ok(json!({"count": items.len(), "clipboard": clip}))
    });

cmd!(EDIT_PASTE, "edit.paste", "Paste", "Paste a clipboard from edit.copy so its middle lands on `at`. Everything gets a new id and the new objects become the selection. Schematic parts get the designator `R?` (annotate again); board footprints lose their schematic link; nets are kept. Goes to the sheet or board the objects came from unless `sheet` or `board` says otherwise.", edits: true,
    example: json!({"clipboard": {"kind": "sheet", "at": [0, 0], "sheet_items": []}, "at": ["2000mil", "1000mil"], "sheet": 0}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { clipboard: Value, at: P, sheet: Option<usize>, board: Option<usize> }
        let a: A = params("edit.paste", v)?;
        // `edit.copy`'s whole reply is accepted as well as its `clipboard` field.
        let raw = a.clipboard.get("clipboard").cloned().unwrap_or(a.clipboard);
        let clip: Clip = params("edit.paste", raw)?;
        let target = if clip.kind == "board" { a.board } else { a.sheet }.unwrap_or(0);
        let delta = a.at.pt() - clip.at;
        let new = insert(s, clip, delta, target)?;
        s.selection = new.clone();
        Ok(json!({"pasted": new.len(), "items": new}))
    });

cmd!(EDIT_DUPLICATE, "edit.duplicate", "Duplicate", "Copy `items` (or the selection) and paste the copy `offset` away (default 100mil right and down). The copies become the selection.", edits: true,
    example: json!({"offset": ["100mil", "-100mil"]}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(flatten)] t: Targets, offset: Option<P> }
        let a: A = params("edit.duplicate", v)?;
        let items = targets(s, a.t)?;
        let clip = collect(s, &items)?;
        let delta = a.offset.map(P::pt).unwrap_or(pt(25_400 * 100, -25_400 * 100));
        let new = insert(s, clip, delta, index_of(&items))?;
        s.selection = new.clone();
        Ok(json!({"duplicated": new.len(), "items": new}))
    });

/// The box an object fills, for aligning. Parts and text count as their anchor point.
fn extent(s: &Session, sel: Sel) -> Option<Rect> {
    let at = anchor(s, sel)?;
    let pts = |v: &[Point]| v.iter().copied().collect::<Rect>();
    match sel {
        Sel::Sheet { sheet, id } => {
            let item = s.project.sheets.get(sheet)?.items.iter().find(|i| i.id == Id(id))?;
            Some(match &item.kind {
                sch::Kind::Wire { points } | sch::Kind::Bus { points } => pts(points),
                sch::Kind::BusEntry { a, b } => pts(&[*a, *b]),
                _ => Rect::new(at, at),
            })
        }
        Sel::Board { board, id } => {
            let b = s.project.boards.get(board)?;
            let Some(item) = b.items.iter().find(|i| i.id == Id(id)) else { return Some(Rect::new(at, at)) };
            Some(match &item.kind {
                pcb::Kind::Track { a, b, width, .. } => pts(&[*a, *b]).inflate(width / 2),
                pcb::Kind::Arc { arc, width, .. } => arc.bbox().inflate(width / 2),
                pcb::Kind::Via(v) => Rect::new(v.at, v.at).inflate(v.diameter / 2),
                pcb::Kind::Pad(p) => Rect::new(p.at, p.at).inflate(p.size.x.max(p.size.y) / 2),
                pcb::Kind::Fill { a, b, .. } => pts(&[*a, *b]),
                pcb::Kind::Region { polygon, .. } => polygon.bbox(),
                pcb::Kind::Pour(p) => pts(&p.outline),
                pcb::Kind::Text(_) => Rect::new(at, at),
            })
        }
    }
}

#[derive(Deserialize, Clone, Copy, PartialEq)]
enum Mode {
    #[serde(rename = "left")]
    Left,
    #[serde(rename = "right")]
    Right,
    #[serde(rename = "top")]
    Top,
    #[serde(rename = "bottom")]
    Bottom,
    #[serde(rename = "hcenter")]
    HCentre,
    #[serde(rename = "vcenter")]
    VCentre,
    #[serde(rename = "distribute_h")]
    DistributeH,
    #[serde(rename = "distribute_v")]
    DistributeV,
}

cmd!(EDIT_ALIGN, "edit.align", "Align", "Line up `items` (or the selection). `mode` is left, right, top, bottom, hcenter (same vertical centre line), vcenter (same horizontal centre line), distribute_h or distribute_v (equal gaps between centres, ends stay put; needs 3 or more). Tracks, vias, pads and regions use their real extent; parts and text use their anchor point.", edits: true,
    example: json!({"mode": "left"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(flatten)] t: Targets, mode: Mode }
        let a: A = params("edit.align", v)?;
        let items = targets(s, a.t)?;
        let boxes: Vec<(Sel, Rect)> = items.iter().filter_map(|&sel| extent(s, sel).map(|r| (sel, r))).collect();
        if boxes.len() < 2 {
            return Err(Error::Refused("align needs two or more objects; select more first".into()));
        }
        let all = boxes.iter().fold(Rect::EMPTY, |acc, (_, r)| acc.union(*r));
        let mut moves: Vec<(Sel, Point)> = vec![];
        match a.mode {
            Mode::DistributeH | Mode::DistributeV => {
                if boxes.len() < 3 {
                    return Err(Error::Refused("distribute needs three or more objects".into()));
                }
                let horiz = a.mode == Mode::DistributeH;
                let c = |r: &Rect| if horiz { r.centre().x } else { r.centre().y };
                let mut b = boxes.clone();
                b.sort_by_key(|(_, r)| c(r));
                let (first, last) = (c(&b[0].1), c(&b[b.len() - 1].1));
                for (i, (sel, r)) in b.iter().enumerate() {
                    let want = first + (last - first) * i as i64 / (b.len() as i64 - 1);
                    let d = want - c(r);
                    moves.push((*sel, if horiz { pt(d, 0) } else { pt(0, d) }));
                }
            }
            m => {
                for (sel, r) in &boxes {
                    let d = match m {
                        Mode::Left => pt(all.min.x - r.min.x, 0),
                        Mode::Right => pt(all.max.x - r.max.x, 0),
                        Mode::Bottom => pt(0, all.min.y - r.min.y),
                        Mode::Top => pt(0, all.max.y - r.max.y),
                        Mode::HCentre => pt(all.centre().x - r.centre().x, 0),
                        _ => pt(0, all.centre().y - r.centre().y),
                    };
                    moves.push((*sel, d));
                }
            }
        }
        let mut n = 0;
        for (sel, d) in moves.into_iter().filter(|(_, d)| *d != Point::ZERO) {
            transform(s, sel, &|p| p + d, 0.0)?;
            n += 1;
        }
        Ok(json!({"moved": n}))
    });

cmd!(EDIT_MIRROR, "edit.mirror", "Mirror", "Flip `items` (or the selection) about `about`, or about the middle of the selection. `axis` \"x\" swaps left and right, \"y\" swaps top and bottom. Schematic parts also flip their symbol; board footprints only move (use the bottom side for a real flip).", edits: true,
    example: json!({"axis": "x"}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { #[serde(flatten)] t: Targets, axis: String, about: Option<P> }
        let a: A = params("edit.mirror", v)?;
        let horiz = match a.axis.as_str() {
            "x" => true,
            "y" => false,
            other => return Err(Error::Refused(format!("axis `{other}` is not x or y (x swaps left and right)"))),
        };
        let items = targets(s, a.t)?;
        let c = match a.about {
            Some(p) => p.pt(),
            None => items.iter().filter_map(|&i| extent(s, i)).fold(Rect::EMPTY, Rect::union).centre(),
        };
        let f = move |p: Point| if horiz { pt(2 * c.x - p.x, p.y) } else { pt(p.x, 2 * c.y - p.y) };
        for &sel in &items {
            transform(s, sel, &f, 0.0)?;
            if let Sel::Sheet { sheet, id } = sel {
                if let Some(sch::Item { kind: sch::Kind::Component(comp), .. }) = sheet_mut(s, sheet)?.items.iter_mut().find(|i| i.id == Id(id)) {
                    comp.placement.mirror = !comp.placement.mirror;
                    if !horiz {
                        comp.placement.rotation = (comp.placement.rotation + 180.0).rem_euclid(360.0);
                    }
                }
            }
        }
        Ok(json!({"mirrored": items.len()}))
    });

cmd!(PCB_SELECT_CONNECTED, "pcb.select_connected", "Select Connected Copper", "Select every track, arc, via, pad and pour on the same net as `item` (or the one selected object). The object must have a net.", edits: false,
    example: json!({"item": {"in": "board", "board": 0, "id": 40}}),
    run: |s, v| {
        #[derive(Deserialize)]
        struct A { item: Option<Sel> }
        let a: A = params("pcb.select_connected", v)?;
        let item = match a.item.or_else(|| s.selection.first().copied()) {
            Some(i) => i,
            None => return Err(Error::Refused("nothing to start from: pass `item` or select a track first".into())),
        };
        let Sel::Board { board, id } = item else { return Err(Error::Refused("select connected copper works on a board object".into())) };
        let b = s.project.boards.get(board).ok_or_else(|| Error::Refused(format!("no board {board}")))?;
        let net_of = |i: &pcb::Item| match &i.kind {
            pcb::Kind::Pad(p) => i.net.or(p.net),
            _ => i.net,
        };
        let net = b.items.iter().find(|i| i.id == Id(id)).and_then(net_of).ok_or_else(|| Error::Refused(format!("object {id} is not on a net (route it or assign a net first)")))?;
        let copper = |k: &pcb::Kind| matches!(k, pcb::Kind::Track { .. } | pcb::Kind::Arc { .. } | pcb::Kind::Via(_) | pcb::Kind::Pad(_) | pcb::Kind::Pour(_) | pcb::Kind::Region { .. } | pcb::Kind::Fill { .. });
        let sel: Vec<Sel> = b.items.iter().filter(|i| copper(&i.kind) && net_of(i) == Some(net)).map(|i| Sel::Board { board, id: i.id.0 }).collect();
        s.selection = sel.clone();
        Ok(json!({"selected": sel.len(), "items": sel}))
    });

#[cfg(test)]
mod tests {
    use crate::{Sel, Session};
    use cf_model::{Id, pcb, sch};
    use serde_json::{Value, json};

    fn sheet() -> (Session, Vec<Sel>) {
        let mut s = Session::default();
        s.run("sch.sheet.add", json!({"name": "S"})).unwrap();
        let mut ids = vec![];
        for (x, y) in [(1000, 1000), (1400, 2000), (2200, 1500)] {
            let r = s.run("sch.place.wire", json!({"sheet": 0, "points": [[format!("{x}mil"), format!("{y}mil")], [format!("{}mil", x + 100), format!("{y}mil")]]})).unwrap();
            let id = r["ids"][0].as_u64().or(r["id"].as_u64()).expect("a wire id");
            ids.push(Sel::Sheet { sheet: 0, id });
        }
        (s, ids)
    }

    fn wire_x(s: &Session, sel: Sel) -> i64 {
        let Sel::Sheet { id, .. } = sel else { unreachable!() };
        match &s.project.sheets[0].items.iter().find(|i| i.id == Id(id)).unwrap().kind {
            sch::Kind::Wire { points } => points[0].x,
            _ => panic!(),
        }
    }

    #[test]
    fn copy_paste_and_duplicate_make_fresh_objects() {
        let (mut s, ids) = sheet();
        s.run("edit.select", json!({"items": [ids[0]]})).unwrap();
        let copied = s.run("edit.copy", json!({})).unwrap();
        let n = s.project.sheets[0].items.len();
        let r = s.run("edit.paste", json!({"clipboard": copied["clipboard"], "at": ["3000mil", "3000mil"]})).unwrap();
        assert_eq!(r["pasted"], 1);
        assert_eq!(s.project.sheets[0].items.len(), n + 1);
        let new = s.selection[0];
        assert_ne!(new, ids[0]);
        // The wire was 1000..1100 mil wide: its middle (1050) moved to 3000.
        assert_eq!(wire_x(&s, new), 25_400 * 2950);
        let before = s.project.sheets[0].items.len();
        s.run("edit.duplicate", json!({"offset": ["100mil", 0]})).unwrap();
        assert_eq!(s.project.sheets[0].items.len(), before + 1);
        assert!(s.run("edit.paste", json!({"clipboard": {"kind": "nope", "at": [0, 0]}, "at": [0, 0]})).is_err());
        s.undo();
        assert_eq!(s.project.sheets[0].items.len(), before);
    }

    #[test]
    fn pasted_parts_lose_their_designator_and_link() {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        let r = s.run("pcb.place.footprint", json!({"part": "RES-0603", "at": [0, 0], "designator": "R7"})).unwrap();
        let sel = Sel::Board { board: 0, id: r["id"].as_u64().unwrap() };
        s.project.boards[0].components[0].unique_id = "LINKED".into();
        s.run("edit.select", json!({"items": [sel]})).unwrap();
        s.run("edit.duplicate", json!({})).unwrap();
        let c = &s.project.boards[0].components[1];
        assert_eq!((c.designator.as_str(), c.unique_id.as_str()), ("R?", ""));
    }

    #[test]
    fn align_and_distribute() {
        let (mut s, ids) = sheet();
        s.run("edit.align", json!({"items": ids, "mode": "left"})).unwrap();
        assert!(ids.iter().all(|&i| wire_x(&s, i) == 25_400 * 1000));
        let (mut s, ids) = sheet();
        s.run("edit.align", json!({"items": ids, "mode": "distribute_h"})).unwrap();
        let xs: Vec<i64> = ids.iter().map(|&i| wire_x(&s, i)).collect();
        assert_eq!(xs[1] - xs[0], xs[2] - xs[1]);
        assert!(s.run("edit.align", json!({"items": [ids[0]], "mode": "left"})).is_err());
        assert!(s.run("edit.align", json!({"items": ids, "mode": "sideways"})).is_err());
    }

    #[test]
    fn mirror_flips_about_the_selection_middle() {
        let (mut s, ids) = sheet();
        s.run("edit.mirror", json!({"items": [ids[0]], "axis": "x"})).unwrap();
        // A single wire mirrors about its own middle: its start swaps with its end.
        assert_eq!(wire_x(&s, ids[0]), 25_400 * 1100);
        assert!(s.run("edit.mirror", json!({"items": [ids[0]], "axis": "z"})).is_err());
    }

    #[test]
    fn select_connected_follows_the_net() {
        let mut s = Session::default();
        s.run("pcb.board.add", json!({"name": "B"})).unwrap();
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["1mm", "1mm"], ["5mm", "1mm"]], "width": "0.2mm", "net": "GND"})).unwrap();
        s.run("pcb.place.via", json!({"board": 0, "at": ["5mm", "1mm"], "diameter": "0.6mm", "hole": "0.3mm", "net": "GND"})).unwrap();
        s.run("pcb.place.line", json!({"board": 0, "layer": 0, "points": [["1mm", "3mm"], ["5mm", "3mm"]], "width": "0.2mm", "net": "VCC"})).unwrap();
        let first = s.project.boards[0].items[0].id.0;
        let r = s.run("pcb.select_connected", json!({"item": {"in": "board", "board": 0, "id": first}})).unwrap();
        assert_eq!(r["selected"], 2);
        let none = s.project.boards[0].items.iter().find(|i| matches!(i.kind, pcb::Kind::Via(_))).unwrap().id.0;
        assert!(none > 0);
        s.project.boards[0].items[0].net = None;
        assert!(s.run("pcb.select_connected", json!({"item": {"in": "board", "board": 0, "id": first}})).is_err());
        let _: Value = json!(null);
    }
}
