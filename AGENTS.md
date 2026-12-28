# Misty: agent guide

Misty is a GPU-rendered, keyboard-first GUI framework for Rust desktop apps. Keep it generic, predictable, and testable.

## Vocabulary

Misty uses one set of words from the API to the code to the docs. Use them in everything you write: code, comments, docs, commit messages, and replies.

| Term            | Means                                                                |
| :-------------- | :------------------------------------------------------------------- |
| Window          | One desktop window managed by the runtime.                           |
| Frame           | One draw pass into a window, carrying fonts, clips, and overlay.     |
| Element         | One node in a declarative `view` tree built by `App::view`.          |
| Widget          | Stateful UI component implementing `Widget` (`handle` and `draw`).   |
| Control         | Form widget implementing `Control` (`measure`, `sync`, `changed`).   |
| Overlay         | Layer drawn over the window above the main tree (modal or modeless). |
| Popup           | Anchored floating box (`Popup`) for menus, tooltips, and cards.      |
| Floating window | Box moved by its header and sized by its edges (`view::floating`).   |
| Dialog          | Modal prompt (`Dialog`) asking a question with action buttons.       |
| Picker          | Popup widget (`widgets::Picker`, `view::picker`) over a session.     |
| Picker session  | Headless engine (`picker::PickerSession`): sources, matcher, rows.   |
| Gallery         | Modal popup (`Gallery`) of tiles, built on a floating window.        |
| Icon            | Small SVG picture: misty's `Icon`, or any icon given as `AnyIcon`.   |
| Icon set        | The app's icons by name (`IconSet`), one for the whole app.          |
| Row             | Entry in a list, table, tree, or picker (never a candidate or tile). |
| Tile            | Card in a `TileGrid` or `Gallery`: icon, title, lines, badge.        |
| Page            | Structured view surface (`view::page`), either scrolling or filled.  |
| Tab strip       | Bar of tabs (`TabStrip`), distinct from a title bar or status bar.   |
| Split           | Two areas separated by a draggable divider (`SplitView`, `split`).   |
| Focus tree      | Input router (`FocusTree`) for keyboard focus, traps, and hit order. |
| Theme           | Palette, `Shape`, `Emphasis`, `LabelFont`, and `Strings` bundle.     |

When a request or text uses a term loosely, work from what is meant and write the right term. If the difference matters, say once which term you used and why ("`PickerSession` is the headless engine; `Picker` is the popup widget"). Ask only when the meaning is unclear.

## Scope

- Add only generic widgets. Anything naming a terminal, an editor, or one app's command belongs in that app.
- Put desktop utilities (file dialogs, file pickers) behind an opt-in feature, built on the public API.
- Own key values (`Key`, `KeyCode`, `Mods`, `parse_key`) but resolve no key presses: keymaps are the app's.

## API

- One obvious way per task; make an item public only when an app needs it.
- Re-export every public item flat from `lib.rs`. Only `picker`, `layout`, `testing`, and `view` are namespaces.
- Document every public item for a newcomer (`missing_docs` is denied).
- Errors: `thiserror`, matched by variant, never by text; each message says how to fix its cause.
- No `unsafe`, except in `src/window/windows_backend/` and `src/window/macos_backend/`, whose systems need it, and in the few files `tests/layers.rs` lists. Every use has a `// SAFETY:` comment above it and a narrow `#[allow]`; keep it in small functions with safe signatures.

## Theme and text

- Colors, shapes, and emphasis come from the theme only (`Shape`, `Emphasis`, `Span::emphasized`); no color literals, no `Span::bold` in widget code.
- Icons are SVG documents only (`src/render/icons/`, the `Icon` enum), never characters of a font or shapes built from rectangles. Take new ones from the Frost pack's core symbols, and only generic ones most apps would use.
- Words misty shows or names for screen readers come from `theme.strings`.
- Measure and draw the labels of controls and bars through `widgets/label.rs`, so they follow `LabelFont`.
- Text that lines up in columns (list rows, code, hex, grids, typed text) stays on the cell grid. In the proportional font (the default; `with_monospace_font` puts a widget on the grid), place carets and selections through `ParagraphLayout`, never cell math.

## Interaction

- Every widget works from the keyboard and is described to screen readers.
- Placement (scroll offsets, column widths, dividers, panel places) works with no app state: misty keeps it, a callback reports it for saving, and `pinned()` fixes a divider or a panel. What the data means (text, checks, selection, sort order) stays the app's.
- Draw every state through `theme.look(role, interaction)` and `Frame::draw_look`: a control's fill, its hover and press light, its selection. Never a hover color or a mix of a widget's own; a part inside another gets its own `Interaction`, and its container `holds_hover` (see [`docs/design/interaction-states.md`](docs/design/interaction-states.md)). Redraw only when the state changes.
- Pointer shapes as the desktop: I-beam over editable text, resize over handles, hand over links, arrow elsewhere.
- Test each widget headlessly through `misty::testing`, also in its bare form: no callbacks, then drag it and press its keys.

## Layers

Lowest first: `base`, `window`, `platform`, `render`, `input`, `app`, `widgets`, `view`, `runtime`. Import only from your layer or below; `winit` only in `window`, which imports nothing from the other layers; no GPU or window crates in `base`. `make layers` checks it.

## Checks

- Cosmetic edit: nothing. Structural: `cargo check`. Behavioral: `cargo test -p misty`.
- Before done or a commit: `make check` and `make test`.

## Changelog and commits

- Leave `CHANGELOG.md` alone before 0.1.0. After, one line per user-visible change; breaking changes say what to use instead.
- Commit messages: one line, `<type>(<scope>): <description>` (`feat`, `fix`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`).
