# Changelog

Notable changes to misty are recorded here from 0.1.0 on, in the format of [Keep a Changelog](https://keepachangelog.com/en/1.1.0/): one line per change, saying what changed for an app author and linking to the docs for the rest, and every breaking change under **Changed** or **Removed** with what to use instead.

Before 0.1.0 the API changes freely and changes are not listed; the git history records them. A major version bump of `wgpu` or `accesskit`, which misty re-exports, is a misty breaking change.

## [0.1.0]

The first release whose changes are recorded here; the [README](README.md) says what misty has.

### Added

- Describe the texts of a view to screen readers.
- Add `Theme::with_high_contrast`, which `Appearance::theme` uses when the user asks for high contrast.
- Read high contrast and less motion from Windows and macOS.
- Take touch: tap, scroll, drag, hold, and pinch.
- Zoom with a touchpad's pinch on Linux.
- Let menus, select lists, tooltips, cards, completion lists, and anchored pickers extend past the window's edge on Linux, shadow included.
- Add `Element::drag_files`, to drag files out of a window into other apps on Linux.
- Add `Element::drag_text`, to drag text out the same way.
- Drag selected text out of text fields, text areas, code views, and rich text, and drop text into fields and areas, on Linux.
- Add `Input::TextDropped`, `EventCx::drag_text`, and `EventCx::is_text_dragged_over`, for a widget of your own to do the same.
- Edit code of any length in a `CodeView` with `CodeView::set_editable`, and change its text with `CodeView::replace`.
- Select a word or a line of a `CodeView` with a double or a triple press.
- Add `Widget::drags_at`, for a widget to say where a finger drags rather than scrolls.
- Open a window that belongs to another, stays above it, and closes with it, with `WindowOptions::with_parent`, or holds it back until it is answered, with `WindowOptions::with_modal_parent`.
- Limit a window's size with `WindowOptions::with_max_size` and `WindowOptions::with_resizable`.
- Size an open window, change its limits, and keep it above others with `EventCx::resize_window`, `set_min_size`, `set_max_size`, `set_resizable`, and `set_level`.
- Point the user to a window with `EventCx::request_attention`.
- Keep the screen awake with `EventCx::keep_awake`.
- List the displays with `EventCx::displays`.
- Copy and paste images with `SystemClipboard::write_image` and `SystemClipboard::read_image`.
- Tell other apps on Linux and Windows whether files on the clipboard were cut, and hear it from them.
- Drag images out with `Element::drag_image` and `EventCx::drag_image`, and take them with `Element::on_image_drop` and `Input::ImageDropped`.

### Changed

- Undo up to 1,000 changes in text fields and areas instead of 100.
- Open windows on Linux through misty's own Wayland and X11 code instead of winit; `MISTY_WINDOW=winit` goes back for this release.
- Try misty's own windows on Windows and macOS, in place of winit's, with `MISTY_WINDOW=own`; menus then open past the window's edge, and files and text drag out to other apps.
- Set the scale of an app's windows on X11 with `MISTY_X11_SCALE_FACTOR`: a number, or `randr` for each display's own.
- **Breaking:** Mark the responses of `ColorField`, `DatePicker`, `KeyCapture`, and `NamesField` non-exhaustive; match with a `_` arm.
- Fill a `TileGrid`'s cursor tile with `ThemeToken::SelectedRow`, as a list's selected row is, besides outlining it.

### Fixed

- Make the padding of a text or a control part of its box: its background covers it and its presses land there.
- Follow light and dark in the title bar misty draws on Wayland while the window is open.
- Hide the tooltip of what is behind an open menu or select list.
- Move the caret the way the arrow points in right-to-left text, and place it, selections, and clicks right in monospace fields and areas.
- Fill the macOS menu bar from the command registry with `App::menu_bar`, where misty opens its windows itself.
- Close an open `Menu` when its window loses the keyboard, as a `Select` does.
- Show the desktop through see-through windows on macOS.
- Show a window on macOS whose first frame the system lets nobody draw while it is hidden.

## [0.0.4]

A pre-release; see the git history.

## [0.0.3]

A pre-release; see the git history.

## [0.0.2]

A pre-release; see the git history.

## [0.0.1]

The first pre-release.
