# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## Project

A Rust terminal (TUI) Klondike Solitaire game using `ratatui` + `crossterm`, single binary crate `solitaire` (edition 2021). One source file: `src/main.rs`.

## Commands

- `cargo run` — build and launch the game in the terminal.
- `cargo build` / `cargo build --release` — compile.
- `cargo test` — run tests (none currently exist in the repo).
- `cargo test <name>` — run a single test by name/substring.
- `cargo clippy` — lints; `cargo fmt` — formatting (rustfmt default).
- `cargo clean` — remove `target/`.

Important runtime note: the game enters the terminal alternate screen and reads raw input/mouse events. Do not run it in a non-interactive/CI context (except `--help`/build checks).

## Architecture

`src/main.rs` is the entire program. Key pieces:

- **Constants**: `PALETTE` (fireworks colors), `DOUBLE_CLICK_WINDOW` (400ms) for double-click auto-move.
- **Terminal guard**: `TerminalGuard` RAII struct enables raw mode + alternate screen + mouse capture; restores on drop.
- **Domain** (`SolitaireState`, `Suit`, `Card`, `PileId`, `GameMode`, `DragState`, `HitRegion`):
  - `SolitaireState` holds `stock`, `waste`, `foundations: [Vec<Card>; 4]`, `tableau: [Vec<Card>; 7]`, plus `drag`, `hit_regions`, `moves`, `last_click`.
  - `new_deal` builds and shuffles a 52-card deck, deals 7 tableau columns.
  - Rules: `can_drop` (foundation asc same-suit / tableau desc alternating color), `draw_from_stock`, `reveal_exposed_tableau_tops`, `is_won`.
  - `try_auto_move_to_foundation` moves a single card to an eligible foundation (used by double-click); otherwise returns it.
  - `handle_mouse` dispatches `Down`/`Drag`/`Up`: click stock to draw, grab card(s) to drag, drop onto target if legal, double-click to auto-move to foundation.
  - Dragged tableau slices are split off from the clicked index; face-up constraint enforced.
- **Finale**: `Firework` / `FireworksShow` particle engine rendered in `GameMode::Victory`; launched automatically on win, `[Space]` adds more.
- **Layout/UI**: `compute_layout` computes `BoardLayout` (HUD, stock, waste, 4 foundations, 7 tableau columns, card size); `CardWidget` draws face-up/face-down cards; `EmptySlotWidget` draws slots. `App::render_board` rebuilds `hit_regions` each frame and draws dragged cards on top.
- **Application** (`App`): holds `mode: GameMode`, `solitaire`, `fireworks`. `trigger_victory`, `restart`.
- **Main loop**: enables terminal, creates `App`; on each frame renders based on mode; polls events with ~33ms tick; keys `q`/Esc quit, `n` new game, `w` win demo (while playing), Space extra fireworks (victory); mouse events go to `handle_mouse`, which can trigger victory; victory mode ticks fireworks.

## Notes

- No tests, no persistence, and no config files beyond `Cargo.toml`.
- Hit regions are recomputed on every render; mouse handling depends on the last rendered layout.
