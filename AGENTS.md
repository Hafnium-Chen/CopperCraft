# AGENTS.md

Guidance for AI agents working in this repository, and the rules that keep CopperCraft good for AI agents that use it. CopperCraft aims to be the default PCB tool for agents: someone who does not know how to design a board should be able to describe one and get fab files. Every change here should make that easier, or at least not harder.

## Two kinds of agent

1. **Agents that develop CopperCraft** (you, editing this repo): read "Working in this repo".
2. **Agents that design boards with CopperCraft** (through `coppercraft-cli` or the MCP server): their guides live in `crates/coppercraft-mcp/skills/`. When you add or change a command, update those guides in the same change.

## Working in this repo

Use a separate worktree and branch per task, merged into `staging`. `staging` goes to `main` in one merge request with an independent review and passing CI checks. See [the agent workflow](docs/agent-workflow.md). Skills for landing a branch, cutting a beta and the release audit are in `.claude/skills/`.

```sh
cargo build                       # whole workspace
cargo test --workspace            # all tests
cargo clippy --workspace --all-targets
./target/debug/coppercraft-cli commands --json   # every command, with example params
./target/debug/coppercraft-cli run examples/led-board/design.json --strict   # exit 1 if its ERC, DRC or design.check steps find errors
```

- Rust 2024, `unsafe_code = "forbid"`, workspace lints. Keep code compact and match the style around it.
- Units are integer nanometres, Y up, angles in degrees counter-clockwise. Never store floats for positions.
- The desktop app takes headless screenshots for checking UI work: `COPPERCRAFT_SHOT=out.png [COPPERCRAFT_DOC=1] [COPPERCRAFT_KEYS="P,W"] [COPPERCRAFT_CLICKS="x,y;r"] ./target/debug/coppercraft <project or script>`. Look at the picture before saying a UI change works. A `COPPERCRAFT_CLICKS` step the runner cannot read stops the run before any step, prints the fix and exits with status 2. Automated runs (any of those variables, or `COPPERCRAFT_NO_PROMPT=1`) skip autosave, crash recovery and the unsaved-changes prompt.
- To build, test and picture a branch on a real Windows PC, use `scripts/agents/windows.sh`: see [Windows](docs/agent-workflow.md#windows).
- Commit messages describe the change. Do not add AI attribution lines.
- Look for an existing function before writing one, and share code instead of copying it. CI checks size, copies, structure and Clippy: see [code health](docs/code-health.md).
- Customer design files used as a test corpus (`COPPERCRAFT_CORPUS`) never go into the repo, and tests print only counts and pass/fail, never their contents.

## The rules that make CopperCraft agent-friendly

### 1. Everything is a command
Every change to a design goes through `coppercraft_engine::Session::run(id, params)`. The GUI, the CLI, scripts and the MCP server all call the same commands. Never mutate the project from the app directly: add a command instead.

A command has:
- an id in the Altium-like namespace (`sch.place.wire`, `pcb.route`, `export.gerbers`), matching the keymap id when the app has a menu item for it;
- a title (the menu text) and one or two sentences of help written for someone who has never used an EDA tool;
- an example params object that actually runs (a test checks every example parses);
- `edits: true` if it changes the design, so it is undoable and snapshotted.

### 2. Inputs are forgiving, outputs are exact
- Lengths accept nanometre numbers or strings with units: `"0.25mm"`, `"10mil"`, `"2.54mm"`.
- Points are `[x, y]`; pins are `"R1.2"`; layers and nets by name.
- Sensible defaults for everything optional (designator `R?` then annotate, board 0, layer from the pad).
- Results are JSON with the ids that were created, so the next step can refer to them.

### 3. Refuse with the fix
An error must say what is wrong and what to do next, in plain words, naming the objects:
`R1.1 is on VIN and D1.1 is on GND`, `no component R3 on the board (update the PCB first)`, `the board has no outline (Design > Board Shape first)`.
A failed command changes nothing (the session restores its snapshot). Never leave a half-applied change.

### 4. Check, don't trust
Agents cannot see the board the way a person does, so give them checks:
- `pcb.drc`, `sch.erc` and `design.check` return violations as JSON with locations and object references.
- `screenshot` renders any sheet or board to PNG for vision-capable models.
- Netlists and diffs are available as data.
When you add a feature, add the check that proves it worked.

### 5. Text files, stable ids
Design files are text: one header line, then one canonical JSON line per object sorted by its stable `Id`, keys in a fixed order. Saving twice gives identical bytes; changing one object changes one line. Keep it that way: it is what makes agent edits reviewable in git and lets two people (or agents) merge their work.

### 6. Never guess hardware
A footprint or symbol drawn from memory is unverified. Parts carry their datasheet and verification status, and unverified parts are flagged in checks and the BOM. Do not mark a part verified unless it was checked against the manufacturer datasheet named in the part. [Verifying parts](docs/verifying-parts.md) says how.

### 7. The UI matches Altium in function, not in artwork
Menus, panels, shortcut chords and command names follow Altium so its users feel at home. Icons, colours of the chrome, logos and help text are our own. Altium appears only as a file format we read and write. Release builds hide unbuilt features; dev and beta builds show them with a **Soon** badge (`apps/coppercraft/src/shell/soon.rs` lists the built ones).

## Where things live

- `crates/coppercraft-engine/src/commands.rs`, `commands/design.rs`: command definitions (`cmd!` macro).
- `crates/coppercraft-model`: the design model and file formats.
- `crates/coppercraft-shapes`: where a board object lands, on which copper layers and what it covers there, plus board text and fonts. Gerbers, DRC, pours and views all start from it; do not work out a pad's or hole's shape anywhere else.
- `crates/coppercraft-parts/src/cclib.rs`: the `.cclib` single-file library format (parts with shared symbols and footprints); `<project>.cclib` beside each `.ccprj` is the project's own library.
- `crates/coppercraft-parts`: components and the parametric starter library (`generate.rs`).
- `apps/coppercraft/ui/*.txt`: menus, Active Bar and panels as data.
- `apps/coppercraft/keymap/altium.toml`: shortcut chords to command ids.
- `crates/coppercraft-mcp/skills/*.md`: guides for agents that use CopperCraft.
- `examples/`: scripts that build complete boards; each one is also a test.
