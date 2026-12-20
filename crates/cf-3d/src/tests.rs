use super::*;

/// The USB-C LED board example, built from its script up to the first save.
fn usb_board() -> pcb::Board {
    let script: serde_json::Value = serde_json::from_str(include_str!("../../../examples/usb_led_board.json")).unwrap();
    let steps = script.as_array().unwrap();
    let at = steps.iter().position(|c| c["command"] == "project.save").unwrap_or(steps.len());
    let mut s = cf_engine::Session::default();
    s.run_script(&serde_json::Value::Array(steps[..at].to_vec())).unwrap();
    s.project.boards[0].clone()
}

fn tris(b: &Board3d, what: What) -> usize {
    b.pieces.iter().filter(|p| p.what == what).map(|p| p.mesh.triangles.len()).sum()
}

#[test]
fn the_usb_board_has_every_layer_and_a_body_for_every_component() {
    let board = usb_board();
    let b = build(&board, &NoModels);
    for m in [Material::Core, Material::Mask, Material::CoveredCopper, Material::Finish, Material::Plating, Material::Silk] {
        assert!(tris(&b, What::Board(m)) > 0, "no {m:?} triangles");
    }
    assert_eq!(b.bodies.len(), board.components.len());
    for (i, info) in b.bodies.iter().enumerate() {
        assert!(tris(&b, What::Body(i)) >= 12, "{} has no body", info.designator);
        assert!(matches!(info.source, Source::Generated { .. }), "{}: {:?}", info.designator, info.source);
    }
    for p in &b.pieces {
        assert_eq!(p.mesh.normals.len(), p.mesh.positions.len());
        assert_eq!(p.mesh.tri_face.len(), p.mesh.triangles.len());
        let n = p.mesh.positions.len() as u32;
        assert!(p.mesh.triangles.iter().flatten().all(|i| *i < n));
    }
    // The board is 1.58 mm of stack plus 0.02 mm of mask; the box spans the outline and the
    // tallest part (the USB-C receptacle, 3.2 mm) above the top copper.
    assert!((b.thickness - 1.6).abs() < 1e-6, "{}", b.thickness);
    let ext = cf_render::board_extent(&board);
    let (w, h) = (geo::mm(ext.width()), geo::mm(ext.height()));
    let size = b.bounds.max - b.bounds.min;
    assert!(size.x >= w - 1e-3 && size.x < w + 3.0, "{size:?} vs {w} x {h}");
    assert!(size.y >= h - 1e-3 && size.y < h + 3.0, "{size:?} vs {w} x {h}");
    assert!((b.bounds.max.z - (1.6 + board::COPPER + 4.3)).abs() < 0.01, "{:?}", b.bounds.max);
    assert!(b.bounds.min.z < -board::COPPER && b.bounds.min.z > -3.0, "{:?}", b.bounds.min);
}

#[test]
fn package_heights_follow_the_footprint() {
    let board = usb_board();
    let height = |d: &str| bodies::default_height(board.components.iter().find(|c| c.designator == d).unwrap());
    assert_eq!(height("R1"), 0.5);
    assert_eq!(height("U1"), 1.1);
    assert_eq!(height("J1"), 3.2);
    let b = build(&board, &NoModels);
    let r1 = b.bodies.iter().position(|i| i.designator == "R1").unwrap();
    let top = b.pieces.iter().filter(|p| p.what == What::Body(r1)).flat_map(|p| p.mesh.positions.iter().map(|v| v.z)).fold(f64::MIN, f64::max);
    assert!((top - (1.6 + board::COPPER + 0.5)).abs() < 1e-9, "{top}");
}

#[test]
fn a_bottom_side_part_hangs_below_the_board() {
    let mut board = usb_board();
    let c = board.components.iter_mut().find(|c| c.designator == "R1").unwrap();
    c.placement.mirror = true;
    let b = build(&board, &NoModels);
    let r1 = b.bodies.iter().position(|i| i.designator == "R1").unwrap();
    assert!(b.bodies[r1].bottom);
    let zs: Vec<f64> = b.pieces.iter().filter(|p| p.what == What::Body(r1)).flat_map(|p| p.mesh.positions.iter().map(|v| v.z)).collect();
    assert!(zs.iter().all(|z| *z <= -board::COPPER + 1e-9), "{zs:?}");
    assert!((zs.iter().copied().fold(f64::MAX, f64::min) + board::COPPER + 0.5).abs() < 1e-9);
}

#[test]
fn views_flip_and_render() {
    let b = build(&usb_board(), &NoModels);
    let top = camera(&b, "top", 1.5).unwrap();
    let mut twice = top;
    flip_board(&mut twice);
    assert!(twice.pitch < 0.0);
    flip_board(&mut twice);
    assert!((twice.pitch - top.pitch).abs() < 1e-12 && (twice.yaw - top.yaw).abs() < 1e-9);
    assert!(camera(&b, "sideways", 1.0).is_err());
    assert!(camera(&b, "30,45", 1.0).is_ok());
    let a = png(&b, "iso", 240, 160).unwrap();
    let f = png(&b, "flip", 240, 160).unwrap();
    assert!(a.starts_with(b"\x89PNG") && a != f);
    // A picture to look at: CF3D_SHOT=dir writes one per view there.
    if let Ok(dir) = std::env::var("CF3D_SHOT") {
        for v in ["iso", "top", "flip", "front", "flip iso"] {
            std::fs::write(std::path::Path::new(&dir).join(format!("usb-{}.png", v.replace(' ', "-"))), png(&b, v, 1200, 800).unwrap()).unwrap();
        }
    }
}

#[test]
fn a_click_from_above_picks_the_component_under_it_and_lights_only_it() {
    let board = usb_board();
    let b = build(&board, &NoModels);
    let i = board.components.iter().position(|c| c.designator == "U1").expect("U1");
    let at = board.components[i].placement.at;
    let (x, y) = (at.x as f64 / 1e6, at.y as f64 / 1e6);
    assert_eq!(pick(&b, Vec3::new(x, y, 50.0), Vec3::new(0.0, 0.0, -1.0)), Some(i));
    // A ray past the board's edge meets no body.
    assert_eq!(pick(&b, Vec3::new(-500.0, -500.0, 50.0), Vec3::new(0.0, 0.0, -1.0)), None);
    let lit = highlighted(&b, &[i]);
    for (p, q) in b.pieces.iter().zip(&lit.pieces) {
        assert_eq!(p.color != q.color, p.what == What::Body(i), "{:?}", p.what);
    }
}

#[test]
fn generated_bodies_stand_at_their_package_heights() {
    let board = usb_board();
    let b = build(&board, &NoModels);
    let top = b.thickness;
    for (des, h) in [("U1", 1.1), ("J1", 3.2), ("SW1", 4.3), ("C1", 0.5), ("R1", 0.5)] {
        let i = board.components.iter().position(|c| c.designator == des).unwrap_or_else(|| panic!("{des}"));
        let z = b.pieces.iter().filter(|p| p.what == What::Body(i)).flat_map(|p| p.mesh.positions.iter().map(|v| v.z)).fold(f64::MIN, f64::max);
        assert!((z - top - h).abs() < 0.06, "{des}: top at {z:.2} mm, expected {:.2}", top + h);
    }
}
