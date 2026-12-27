# Contributing to CopperCraft

Thanks for helping. **Bug reports and ideas are welcome now.** Code contributions open once the contributor agreement is ready, so please do not send pull requests yet.

CopperCraft is built by people and AI agents together, and it is built for both to use. Read [AGENTS.md](AGENTS.md) too: its rules apply to human contributors as much as to agents.

## Bug reports and ideas

Use the [issue forms](../../issues/new/choose).

- **Try a finished board.** Work on a copy. Open it, move something and export it, then tell us what broke.
- **Ask for a feature.** Say what you are trying to do, and how you do it today.
- **Do not post private designs.** Issues here are public. Describe the problem, or make a small file that shows it.

## Build it

```sh
git clone https://github.com/Impedance-Works/CopperCraft && cd CopperCraft
cargo build
cargo test --workspace
cargo run -p coppercraft -- examples/led-board/design.json
```

The [README](README.md#quick-start) lists what to install first. The app pulls SolidCraft's UI crates as a pinned git dependency; the first build takes a while.

## What a good change looks like

- **One idea per change**, with tests. Commit messages say what changed and why.
- **Everything through commands.** A new feature is a command in `coppercraft-engine` first (with title, help and a working example), then a button or menu item in the app that calls it, then a line in the agent skill guides.
- **Checks with features.** If it changes geometry or connectivity, a test proves the result (netlist, DRC, coordinates), and UI changes come with a screenshot.
- **Text formats stay diffable.** Do not introduce binary files or non-deterministic output in design files. Saving twice must give the same bytes.
- **Errors explain the fix.** See "Refuse with the fix" in AGENTS.md.
- `cargo clippy --workspace --all-targets` adds no new warnings.

## Adding a part to the starter library

Parts are generated from parameters in `crates/coppercraft-parts/src/generate.rs`, never drawn by hand. Give the manufacturer part number and datasheet link, and leave `verified` unset unless you have checked the land pattern and pinout against that datasheet. Tests check that every symbol pin has a pad and that pads do not overlap.

## Adding a command

1. Define it with `cmd!` in `crates/coppercraft-engine/src/commands.rs` or `commands/design.rs`, with an id like the command names in `apps/coppercraft/keymap/`, the same as there if it has a shortcut.
2. Parse params with `params::<T>()`; accept units through `Len` and points through `P`.
3. Return JSON with created ids; refuse with a message that names objects and the next step.
4. Add it to `BUILT` in `apps/coppercraft/src/shell/soon.rs` if the app exposes it, so its Soon badge goes away and releases show it. `COPPERCRAFT_RELEASE_VIEW=1` gives a development build the release's view, without anything marked Soon.
5. Add a test, and a line in `crates/coppercraft-mcp/skills/` if agents should know about it.

## Altium and KiCad compatibility

- Altium files must round-trip byte for byte when nothing was edited. Readers keep unknown fields; writers re-encode only edited records.
- Work out file formats from files and public write-ups. KiCad's importer is GPL and belongs to its authors: read it for understanding if you must, never copy from it.
- Never commit private design files. Use `COPPERCRAFT_CORPUS` to point the tests at a folder of your own designs.

## UI

The wording, layout and artwork are our own. Do not copy icons, logos, splash screens, menus or help text from another PCB program.

## License

CopperCraft is under the [GNU General Public License, version 3 or later](LICENSE). Before we take your first change, we will ask you to accept a short contributor agreement. It is not ready yet. You keep the copyright in your work. The agreement also lets us release it under other licences, including paid ones.

A new dependency needs a licence that `deny.toml` allows. Fonts, icons and example files need their licence beside them.
