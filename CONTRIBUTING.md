# Contributing to CopperCraft

Thanks for helping. CopperCraft is built by people and AI agents together, and it is built for both to use. Read [AGENTS.md](AGENTS.md) too: its rules apply to human contributors as much as to agents.

## Getting started

```sh
git clone <repo> && cd coppercraft
cargo build
cargo test --workspace
cargo run -p coppercraft -- examples/led-board/design.json
```

You need a recent stable Rust. The GUI pulls SolidCraft's UI crates as a pinned git dependency; the first build takes a while.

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

1. Define it with `cmd!` in `crates/coppercraft-engine/src/commands.rs` or `commands/design.rs`, with an id that follows the Altium-like namespace and matches `keymap/altium.toml` if it has a shortcut.
2. Parse params with `params::<T>()`; accept units through `Len` and points through `P`.
3. Return JSON with created ids; refuse with a message that names objects and the next step.
4. Add it to `BUILT` in `apps/coppercraft/src/shell/soon.rs` if the app exposes it, so its Soon badge goes away and releases show it. `COPPERCRAFT_RELEASE_VIEW=1` gives a development build the release's view, without anything marked Soon.
5. Add a test, and a line in `crates/coppercraft-mcp/skills/` if agents should know about it.

## Altium and KiCad compatibility

- Altium files must round-trip byte for byte when nothing was edited. Readers keep unknown fields; writers re-encode only edited records.
- Work out file formats from files and public write-ups. KiCad's importer is GPL and belongs to its authors: read it for understanding if you must, never copy from it. We could not offer CopperCraft under another licence with their code in it.
- Never commit customer design files. Use `COPPERCRAFT_CORPUS` to point tests at a local corpus.

## UI

The app follows Altium's menus, panels and shortcut chords so Altium users are productive straight away, but the artwork is ours: do not copy Altium icons, logos, splash screens or help text.

## License

CopperCraft is under the [GNU General Public License, version 3 or later](LICENSE). Contributions from outside the team need the [contributor agreement](CONTRIBUTOR-AGREEMENT.md), which is still a draft. Until it is in force we cannot merge them, but issues and ideas are welcome.

A new dependency needs a licence that `deny.toml` allows. Fonts, icons and example files need their licence beside them.
