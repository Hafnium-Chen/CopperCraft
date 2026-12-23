use super::*;

fn rpc(s: &mut Server<CoppercraftTools>, id: i64, method: &str, params: Value) -> Value {
    let reply = s.handle(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})).expect("a request gets a reply");
    assert!(reply.get("error").is_none(), "{method}: {reply}");
    reply["result"].clone()
}

fn call(s: &mut Server<CoppercraftTools>, id: i64, name: &str, args: Value) -> Value {
    let r = rpc(s, id, "tools/call", json!({"name": name, "arguments": args}));
    assert!(r.get("isError").is_none(), "{name}: {r}");
    r
}

fn text(r: &Value) -> Value {
    let t = r["content"].as_array().and_then(|c| c.iter().find(|b| b["type"] == "text")).and_then(|b| b["text"].as_str()).unwrap_or("null");
    serde_json::from_str(t).unwrap_or(Value::String(t.into()))
}

#[test]
fn round_trip_builds_the_led_board() {
    let mut s = server(None, false).unwrap();
    let init = rpc(&mut s, 1, "initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}));
    assert_eq!(init["serverInfo"]["name"], "coppercraft");
    assert!(s.handle(json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
    assert!(s.is_initialized());
    rpc(&mut s, 2, "ping", json!({}));

    let tools = rpc(&mut s, 3, "tools/list", json!({}));
    let names: Vec<&str> = tools["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    for n in ["pcb_route", "call_command", "find_commands", "screenshot", "skill_reference", "pcb_drc"] {
        assert!(names.contains(&n), "missing {n}");
    }

    let found = text(&call(&mut s, 4, "find_commands", json!({"query": "route"})));
    assert_eq!(found["matches"][0]["id"], "pcb.route");

    let steps: Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/led-board/design.json")).unwrap()).unwrap();
    for (i, step) in steps.as_array().unwrap().iter().enumerate() {
        call(&mut s, 10 + i as i64, "call_command", json!({"id": step["command"], "params": step["params"]}));
    }
    let drc = text(&call(&mut s, 100, "pcb_drc", json!({"board": 0})));
    assert_eq!(drc["count"], 0, "{drc}");

    for (id, doc) in [(101, "board:0"), (102, "sheet:0")] {
        let shot = call(&mut s, id, "screenshot", json!({"doc": doc}));
        let img = &shot["content"][0];
        assert_eq!(img["type"], "image");
        assert_eq!(img["mimeType"], "image/png");
        assert!(img["data"].as_str().unwrap().len() > 1000);
    }
    let shot = call(&mut s, 103, "screenshot", json!({"doc": "board:0", "view3d": "iso", "size": 300}));
    assert_eq!(shot["content"][0]["type"], "image", "{shot}");
    assert!(shot.to_string().contains("in 3D"), "{shot}");
    let bad = rpc(&mut s, 104, "tools/call", json!({"name": "screenshot", "arguments": {"doc": "board:0", "view3d": "sideways"}}));
    assert_eq!(bad["isError"], true, "{bad}");
    let png = render::board_png(&s.tools().session.project.boards[0], None, 1200).unwrap();
    assert_eq!(&png[1..4], b"PNG");
    let sheet = render::sheet_png(&s.tools().session.project, 0, 1200).unwrap();
    if let Ok(dir) = std::env::var("COPPERCRAFT_MCP_SHOT_DIR") {
        std::fs::write(Path::new(&dir).join("mcp_board.png"), &png).unwrap();
        std::fs::write(Path::new(&dir).join("mcp_sheet.png"), &sheet).unwrap();
    }
}

#[test]
fn errors_are_results_that_say_what_to_do() {
    let mut s = server(None, false).unwrap();
    let r = rpc(&mut s, 1, "tools/call", json!({"name": "screenshot", "arguments": {"doc": "board:3"}}));
    assert_eq!(r["isError"], true);
    assert!(text(&r).as_str().unwrap().contains("pcb_board_add"));
    let r = rpc(&mut s, 2, "tools/call", json!({"name": "call_command", "arguments": {"id": "no.such"}}));
    assert_eq!(r["isError"], true);
    let r = rpc(&mut s, 3, "tools/call", json!({"name": "run_script", "arguments": {"steps": [{"command": "pcb.drc", "params": {"board": 5}}]}}));
    assert_eq!(r["isError"], true);
}

/// A script runs on past a check step that finds problems, so the reply lists what each found.
#[test]
fn a_script_reply_lists_what_its_check_steps_found() {
    let mut s = server(None, false).unwrap();
    let steps = json!([
        {"command": "pcb.board.add", "params": {"name": "B"}},
        {"command": "pcb.outline.rect", "params": {"board": 0, "a": [0, 0], "b": ["30mm", "20mm"]}},
        {"command": "pcb.drc", "params": {"board": 0}},
        {"command": "pcb.place.line", "params": {"board": 0, "layer": 0, "net": "A", "points": [["5mm", "5mm"], ["15mm", "5mm"]], "width": "0.2mm"}},
        {"command": "pcb.place.line", "params": {"board": 0, "layer": 0, "net": "B", "points": [["10mm", "2mm"], ["10mm", "8mm"]], "width": "0.2mm"}},
        {"command": "pcb.drc", "params": {"board": 0}},
    ]);
    let r = rpc(&mut s, 1, "tools/call", json!({"name": "run_script", "arguments": {"steps": steps}}));
    assert_ne!(r["isError"], true, "{r}");
    let reply: Value = serde_json::from_str(text(&r).as_str().unwrap()).unwrap();
    let checks = reply["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 1, "{checks:?}");
    assert_eq!((&checks[0]["step"], &checks[0]["command"]), (&json!(6), &json!("pcb.drc")), "{checks:?}");
    assert!(checks[0]["errors"].as_u64().unwrap() > 0, "{checks:?}");
}

/// A panel that cannot be drawn with its boards says why, instead of a picture without them.
#[test]
fn a_screenshot_of_a_panel_with_the_wrong_layers_says_so() {
    let mut s = server(None, false).unwrap();
    let steps = json!([
        {"command": "pcb.board.add", "params": {"name": "R"}},
        {"command": "pcb.outline.rect", "params": {"board": 0, "a": [0, 0], "b": ["30mm", "20mm"]}},
        {"command": "pcb.panel.new", "params": {"board": 0, "cols": 2}},
        {"command": "pcb.stackup", "params": {"board": 0, "layers": 4}},
    ]);
    let r = rpc(&mut s, 1, "tools/call", json!({"name": "run_script", "arguments": {"steps": steps}}));
    assert_ne!(r["isError"], true, "{r}");
    for (n, extra) in [json!({}), json!({"view3d": "iso", "size": 300})].into_iter().enumerate() {
        let mut a = extra;
        a["doc"] = json!("board:1");
        let r = rpc(&mut s, 2 + n as i64, "tools/call", json!({"name": "screenshot", "arguments": a}));
        assert_eq!(r["isError"], true, "a picture came back");
        assert!(text(&r).as_str().unwrap().contains("4 copper layers"), "{r}");
    }
}

#[test]
fn every_command_example_passes_its_own_schema() {
    let mut t = CoppercraftTools::new(coppercraft_engine::session());
    let defs = t.list();
    for c in coppercraft_engine::session().commands() {
        solidcraft_mcp_server::check_arguments(&defs, &tool_name(c.id), &(c.example)()).unwrap();
    }
}

#[test]
fn core_mode_lists_five_tools_and_skills_load() {
    let mut t = CoppercraftTools::new(coppercraft_engine::session());
    t.core_only = true;
    assert_eq!(t.list().len(), CORE_TOOLS.len());
    assert!(text(&t.call("skill_reference", &json!({"topic": "units"}))).as_str().unwrap().contains("nanometres"));
    assert!(text(&t.call("skill_reference", &json!({}))).as_str().unwrap().contains("workflow"));
}

#[test]
fn project_flag_saves_where_it_points() {
    let dir = std::env::temp_dir().join(format!("coppercraft-mcp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.ccprj");
    let mut s = server(Some(&path), true).unwrap();
    call(&mut s, 1, "call_command", json!({"id": "sch.sheet.add", "params": {"name": "Main"}}));
    call(&mut s, 2, "call_command", json!({"id": "project.save"}));
    let mut again = server(Some(&path), true).unwrap();
    assert_eq!(again.tools().session.project.sheets.len(), 1);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_sheet_picture_keeps_lower_case() {
    let picture = |value: &str| {
        let mut s = server(None, false).unwrap();
        call(&mut s, 1, "call_command", json!({"id": "sch.sheet.add", "params": {"name": "Main"}}));
        call(&mut s, 2, "call_command", json!({"id": "sch.place.text", "params": {"sheet": 0, "at": ["1000mil", "1000mil"], "text": value}}));
        render::sheet_png(&s.tools().session.project, 0, 600).unwrap()
    };
    for (lower, upper) in [("1m", "1M"), ("R\n4k7", "R\n4K7")] {
        assert!(picture(lower) != picture(upper), "{lower:?} draws as {upper:?}");
    }
}
