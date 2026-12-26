//! How long Properties takes with much selected. Run with `--nocapture` for the timings.

use crate::shell::{DocKind, Shell};
use coppercraft_engine::Sel;
use coppercraft_model::geom::pt;
use coppercraft_model::{Id, pcb, sch};
use std::time::Instant;

const MM: i64 = 1_000_000;

fn shell(kind: DocKind) -> (egui::Context, Shell) {
    let ctx = egui::Context::default();
    let mut s = Shell::new(&ctx, None);
    s.home.active = false;
    s.active = s.docs.iter().position(|d| d.kind == kind).unwrap();
    (ctx, s)
}

/// Properties alone, once.
fn draw(ctx: &egui::Context, s: &mut Shell) -> f64 {
    let screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(360.0, 1000.0)));
    let start = Instant::now();
    let mut out = ctx.run_ui(egui::RawInput { screen_rect, ..Default::default() }, |ui| s.properties(ui));
    out.textures_delta.clear();
    start.elapsed().as_secs_f64() * 1e3
}

/// The first frame after selecting and the middle one of 21 idle frames, in ms.
fn time(what: &str, ctx: &egui::Context, s: &mut Shell, selection: Vec<Sel>) {
    s.session.selection.clear();
    draw(ctx, s);
    s.session.selection = selection;
    let first = draw(ctx, s);
    let mut idle: Vec<f64> = (0..21).map(|_| draw(ctx, s)).collect();
    idle.sort_by(f64::total_cmp);
    // Without the drawing: the rows of the selection, read from the design.
    s.pn.props = None;
    let start = Instant::now();
    s.prop("");
    let read = start.elapsed().as_secs_f64() * 1e3;
    println!("properties: {what}: first {first:.2} ms ({read:.2} to read the selection), idle {:.3} ms", idle[10]);
}

/// 30,000 tracks and 10,000 vias, more than AFC v3 has.
#[test]
fn a_large_selection_on_a_board() {
    let (ctx, mut s) = shell(DocKind::Pcb);
    let b = &mut s.session.project.boards[0];
    let layer = |n| pcb::Layer::Copper(n);
    for n in 0..40_000_i64 {
        let at = pt(n % 200 * MM, n / 200 * MM);
        let kind = if n % 4 == 0 {
            pcb::Kind::Via(pcb::Via { at, diameter: 600_000, hole: 300_000, from: layer(0), to: layer(1), mask: Default::default() })
        } else {
            pcb::Kind::Track { layer: layer(0), a: at, b: pt(at.x + MM / 2, at.y), width: 150_000 + n % 3 * 50_000 }
        };
        b.items.push(pcb::Item { id: Id(1_000_000 + n as u64), origin: None, net: None, kind }.into());
    }
    s.session.edits += 1;
    let id = |n: u64| Sel::Board { board: 0, id: 1_000_000 + n };
    time("nothing selected", &ctx, &mut s, vec![]);
    time("one track", &ctx, &mut s, vec![id(39_999)]);
    time("5,000 tracks and vias", &ctx, &mut s, (0..5_000).map(id).collect());
    time("40,000 tracks and vias", &ctx, &mut s, (0..40_000).map(id).collect());
}

#[test]
fn a_large_selection_on_a_sheet() {
    let (ctx, mut s) = shell(DocKind::Schematic);
    s.session.run("sch.sheet.add", serde_json::json!({"name": "S"})).unwrap();
    let sheet = s.sheet_index().unwrap();
    for n in 0..3_000_u64 {
        let at = pt(n as i64 % 60 * MM, n as i64 / 60 * MM);
        let label = sch::Label { at, text: format!("N{n}"), angle: 0.0, size: 0, justify: Default::default(), font: Default::default() };
        s.session.project.sheets[sheet].items.push(sch::Item { id: Id(1_000_000 + n), origin: None, style: Default::default(), kind: sch::Kind::NetLabel(label) }.into());
    }
    s.session.edits += 1;
    let id = |n: u64| Sel::Sheet { sheet, id: 1_000_000 + n };
    time("one net label", &ctx, &mut s, vec![id(2_999)]);
    time("3,000 net labels", &ctx, &mut s, (0..3_000).map(id).collect());
}
