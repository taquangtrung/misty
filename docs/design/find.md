# Find Design

A proposal for searching what an area shows: the card a search is typed on, and the matches lit in rows. Kept for contributors.

Status: built. Section 7 records the owner's decisions, and section 8 where the build departed from the design.

## 1. The Problem

- **`FindCard` only shows a search.** The app keeps the query and its caret and edits them with its own keys, so every app writes text editing again, without selection, input methods, or a caret placed by the pointer. `TextField` has all of these.
- **Rows cannot show matches.** `CodeView` and the rich text view light theirs, through a helper that is private. An app with a list has only `fuzzy_highlight`, which colors letters for a fuzzy match and fills nothing behind them.
- **A span's background is lost on the cell grid.** `Span::background` is drawn by paragraphs, so a label in the proportional font shows it. `Frame::draw_text`, which draws rows in the cell font, drops it silently.
- **Case is a `bool`.** `set_find(query, case_sensitive)` has no smart case, which `fuzzy_score` already follows.

## 2. Recommendation

Make `FindCard` hold a `TextField`, rather than add a second widget beside it: one obvious way per task. Add one type for how case is matched, one public function that finds matches, and one that lights them. Draw span backgrounds on the cell grid.

### Why not something else

**A new find bar next to `FindCard`** breaks no app, but leaves two cards that look the same, one of them without an editor.

**Only documenting how to put a `TextField` in a popup** leaves the history, the case button, and what a press outside does to each app, which is the part that goes wrong.

## 3. The Card

The card hangs where it does now, in the top right corner of the area searched. From left to right it shows its label, the text field, the count, and the case button.

```rust
let mut card = FindCard::new("/");
card.open();

match card.handle(input, cx) {
    FindCardResponse::Changed => search(card.query(), card.case()),
    FindCardResponse::CaseChanged(case) => search(card.query(), case),
    // Or leave the card up, showing the query and the count.
    FindCardResponse::Submitted => card.close(),
    FindCardResponse::Cancelled => clear_matches(),
    FindCardResponse::Handled | FindCardResponse::Ignored => {}
}
```

- **Opening.** `open()` shows the card with an empty query, and `open_with(query)` with that query selected. Escape answers `Cancelled` and closes it.
- **Resting.** Enter answers `Submitted`, keeps the query in the history, and leaves the card resting: it shows the query and the count, with no caret, and takes no keys, so the app's next and previous keys work and the count follows them. The app closes the card there and then, or when the search ends. `submit()` does what Enter does, for an app that reads a press outside as Enter.
- **Another search.** `show(label, query)` rests the card on a search typed earlier, for an app where each page has its own. `set_label` changes the label alone, such as for the direction.
- **Keys.** While open it takes every key its field uses. Any other key answers `Ignored`, so the app's own commands (the next match, cycling the case) still work.
- **The pointer.** It takes only what lands on the card. A press outside answers `Ignored` and reaches what is under it. The card stays open, and the app decides what the press means: `submit()`, `close()`, or only taking the card's focus away with `set_focused(false)`.
- **Focus.** It is not a trap. An app with a `FocusTree` registers the card as it does any widget.
- **The count.** `set_count` stays: the app words it, since only the app knows whether a search is still running.
- **Case.** `cycle_case()` does what the button does, for an app's command, also while the card is closed. The mode lasts from one opening to the next. The button shows the mode, and its name and tooltip come from `theme.strings`.
- **History.** Up, Ctrl+P, and Alt+P recall an older query, Down, Ctrl+N, and Alt+N a newer one, and going past the newest gives back what was being typed. Typing in a recalled query makes it the live one. Only submitted queries are kept, each once, the latest first. `history()` and `set_history()` let an app save them, or share them with its other prompts.
- **Screen readers.** The field is a search input named by the label, the count is its description, and the case button is a button that says its mode.

`set_query(label, query, caret, caret_shown)` goes. An app that calls it hands the card its inputs while a search is typed, and calls `show` for one that is not.

In a view, `view::find_card` shows the same widget over the element it searches, with a callback for each response.

## 4. Matches

```rust
pub enum FindCase { Insensitive, Sensitive, #[default] Smart }

pub fn find_matches(text: &str, query: &str, case: FindCase) -> Vec<Range<usize>>;

pub fn highlight_matches(text: StyledText, matches: &[Range<usize>], current: Option<usize>) -> StyledText;
```

- **`FindCase::Smart`** matches either case, unless the query has an uppercase letter.
- **`find_matches`** is today's private `find_all`, giving byte ranges that do not overlap. An empty query finds nothing.
- **`highlight_matches`** takes styled text and keeps its colors and emphasis, putting `ThemeToken::SearchMatch` behind each match. The current match is told apart by a new token, `ThemeToken::SearchCurrent`, not by bold, which would move the text after it.
- The result goes wherever a row takes a `StyledText`, by itself or in `RowContent::styled`.
- **`CodeView::set_find` and the rich text view's** take a `FindCase` in place of the `bool`.

## 5. Backgrounds on the Cell Grid

`Frame::draw_text` fills behind the cells of a span that has a background, before the glyphs, cut at the same clip. The fill goes over a selected or hovered row's own fill, so a match in the selected row still shows.

This changes what an app sees only where it already set a background that was not drawn.

## 6. Testing

- Typing, selecting, and composing in the card change its query, and each change is answered once.
- A press outside the card answers `Ignored` and leaves it open.
- `submit()` keeps the query in the history, as Enter does; one cancelled, closed, or only shown is not kept.
- A resting card answers `Ignored` to every key, and shows a new count. Going back and then forward returns the query being typed.
- The case button and `cycle_case()` go through the same three modes in the same order, and the mode is kept when the card closes and opens again.
- `find_matches` with `Smart` tells `error` from `Error`, and finds matches in text whose lowercase form has another length.
- `highlight_matches` keeps the colors of a span that a match begins or ends inside.
- A pixel test: a match's background is drawn on the grid and in the proportional font, in a plain row and a selected one.
- Both match colors stand out from the background and the selected row, in the dark and the light theme.

### Order of work

Each step builds and passes on its own:

1. Backgrounds on the cell grid.
2. `FindCase`, `find_matches`, `highlight_matches`, and `ThemeToken::SearchCurrent`.
3. `FindCard` with its field, history, and case button.
4. `view::find_card`, an example, and a mention in the guides.

## 7. Decisions

The owner decided:

1. **`FindCard` changes**, rather than a second widget beside it. An app using it today hands it inputs instead of a query, and gives up its own editing.
2. **Enter ends the typing and the card rests**, for the app to close or leave up. An app that wants the card gone calls `close()` on `Submitted`, so no setting is needed.
3. **The history's keys** are Up and Down, and Ctrl or Alt with P and N. While a search is typed, Ctrl+P and Ctrl+N never reach the app's own commands.
4. **The current match has a color of its own**, one more theme color, which a theme file may leave out.

## 8. As Built

- **`ThemeToken::SearchCurrent` was there already**, with `Theme::search_current`, so no color was added. `highlight_matches` sets the current match's text in the background's color, since the text's own color does not read on it.
- **`highlight_matches` takes `&StyledText`**, so a row can be lit again as the search changes.
- **The count is in the field**, as `TextField`'s status, so it shows only while there is a query.
- **The case button is a new icon**, `Icon::CaseSensitive`: in the accent for smart case, pressed in for match case, and muted for any case. Its name says which to screen readers and in its tooltip.
- **Tab goes to the case button** and Shift+Tab back, so the card works from the keyboard without a command of the app's. Tab from the button is left to the app.
- **`FindCardResponse::Resumed`** says a press on a resting card's query has it typed on again, so an app that hands out the keys itself gives them to the card.
- **`view::find_card`** keeps whether it rests, its case, and its history in misty unless the app gives them (`resting`, `case`, `history`). `on_rest` reports the first.
- **The case button can be hidden**, with `set_case_button(false)` or `view::FindCard::case_button(false)`, for a search the case is no choice in. The query takes its room, and `cycle_case` then changes nothing.
