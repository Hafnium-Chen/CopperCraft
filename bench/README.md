# Spec-to-board benchmark

Can an agent turn a one-paragraph description into a board that is ready to order? Each spec here
is a plain-language paragraph. An agent builds the board through the CopperCraft MCP server, and
`coppercraft-bench` scores what it saved.

## Layout

```
bench/
  specs/<id>/spec.md         the paragraph the agent gets (designators and net names are fixed in it)
  specs/<id>/reference.json  the nets the board must have: {"nets": {"VIN": ["J1.1", "C1.2", ...]}}
  specs/<id>/golden.json     a known-good command script that builds the board (the scripted agent)
  src/lib.rs                 loading specs, the prompt, the scripted agent, the scorer
  src/main.rs                the coppercraft-bench runner
  tests/scorer.rs            proves the scorer: goldens score 100, broken boards lose the right points
```

Specs so far: `led` (powered LED), `led-button` (LED switched by a push button), `usbc-ldo`
(USB-C power in, 3.3 V LDO out) and `i2c-breakout` (temperature sensor on an I2C header).

## Scoring (100 points per spec)

| Part | Points | Passes when |
|---|---|---|
| Netlist | 40 | each reference net matches a board net with exactly the same pins (partial credit per net) |
| DRC | 20 | `pcb.drc` reports no violations |
| Ready | 20 | `design.check` says ready (no blocking checks) |
| Fab zip | 20 | a zip under the project folder holds copper Gerbers and a drill file |

Net names do not have to match, only the pin sets, so `NetD1_2` in a reference matches whatever the
agent's tool called that net. A miss records which net each pin ended up on, in `results.json`.

## Running

Build first (debug is fine): `cargo build -p coppercraft-cli -p coppercraft-bench`.

Scripted agent, no model: replays every `golden.json` through the MCP server and scores it. All
four score 100.

```sh
cargo run -p coppercraft-bench -- run                  # results in bench-out/
cargo run -p coppercraft-bench -- run --only usbc-ldo
```

A real agent: `--agent` is a shell command run once per spec in `bench-out/<id>/`, with

- `BENCH_PROMPT`: path of `prompt.md` (the spec plus where to save and what to finish with)
- `BENCH_MCP_CONFIG`: path of `mcp.json`, naming the server `coppercraft` (`coppercraft-cli mcp --project ...`)
- `BENCH_PROJECT`: the project path the board must be saved to
- `BENCH_DIR`: the spec's output folder

Its output goes to `agent.log`, and it is stopped after `--timeout` seconds (default 1800).

```sh
cargo run -p coppercraft-bench -- run --agent 'claude -p "$(cat "$BENCH_PROMPT")" --mcp-config "$BENCH_MCP_CONFIG" --allowedTools "mcp__coppercraft"'
cargo run -p coppercraft-bench -- run --agent 'opencode run "$(cat "$BENCH_PROMPT")"'   # opencode reads its own MCP config
```

Score one board by hand: `cargo run -p coppercraft-bench -- score bench/specs/led path/to/board.ccprj`.

The tests (`cargo test -p coppercraft-bench`) never call a model: they use the scripted agent, then break a
golden board on purpose (unrouted, a pin moved between nets, no project) and check the points lost.

## Adding a spec

1. Write `spec.md`: one paragraph, more than 30 words, naming the designators, pin numbers and net
   names, with footprints a hobbyist would pick. Write it for someone who has never used an EDA tool.
2. Build the board with commands into `golden.json` (a script like `examples/led-board/design.json`).
   Do not save it or add outputs: the runner appends `project.save`, the JLCPCB outjob and
   `outjob.run`.
3. Write `reference.json` from the intended circuit, not from the netlist the golden produced.
4. `cargo test -p coppercraft-bench` must score the new golden 100.

## Notes on the current specs

- `led-button`: the 4-pin tactile switch has two pads numbered 1 (and two numbered 2). They are
  one net in the part but two copper pads, so the golden routes a track between the two pin 1 pads
  so the board has no unrouted connection.
- `i2c-breakout`: the starter library has no LM75 part, so the golden uses the generic SOIC-8
  footprint and sets its MPN to LM75AD with `sch.set_param`. An agent may do the same.
