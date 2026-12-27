# Popup Windows Design

A proposal for letting misty's popups (menus, select lists, tooltips, pickers) extend past the edge of the window that opens them, kept for contributors.

Status: built in misty's own window layer, which is the default on Linux (Wayland and X11) and opt-in on Windows. On macOS it is still a proposal, and section 6 holds the decision for the owner.

What is built differs from the proposal below in six ways:

- A popup leaves the window only where the window would cut it or lay it over its own anchor. One that fits stays in the overlay, as before.
- A frame is still drawn once, in the window's coordinates, with popups allowed to lie outside it. Each popup window shows its part of that frame, so focus, traps, and screen reader nodes are untouched.
- Menus, their submenus, select lists, tooltips, cards, completion lists, and pickers hung from an anchor use it, and a date picker larger than its window. A picker or dialog centered in the window stays in it.
- A popup whose size changes, as a list being filtered does, is moved in place on X11 and Windows and opened anew on Wayland, where not every compositor can move one.
- A popup's window is larger than the popup by the reach of its shadow, and that margin leaves the pointer to what is under it. Of the overlay each spot shows on one window only, the parent first, so no shadow lies there twice. On X11 without a compositor, and on Windows, there is no margin and no shadow.
- A popup takes no grab, so a menu closes when its window loses the keyboard. On X11 a click anywhere outside the app closes it too; on Wayland a click on a bare desktop does so only where the desktop takes the keyboard for that.

## 1. The Problem

Misty draws every popup in the frame's overlay, inside the window. `Popup::new` moves a popup to stay inside the window and cuts it down when it is larger. In a small window, such as a dialog or a tool palette, a menu is squeezed or loses rows. Qt and GTK open popups as windows of their own, so theirs are never cut.

## 2. What the Window Systems Allow

| System | What a popup needs | winit 0.30 (used now) | winit 0.31 beta 5 |
| :--- | :--- | :--- | :--- |
| Wayland | An `xdg_popup` placed by the compositor | Not offered | `WindowType::Popup` |
| Windows, macOS | A window placed by the app | Possible by hand | `WindowType::Popup` |
| X11 | An override-redirect window placed by the app | Offered | Offered as before |

Wayland decides the design. An app cannot place an ordinary window there, or learn where its own windows are, so nothing built on winit 0.30 can work on it.

Winit 0.31 adds `WindowType::Popup` with a positioner: the popup is given an anchor rectangle, a side, and what to do at a screen edge. That is what `Popup::new` takes now. Its changelog names Wayland, Windows, and macOS, not X11.

Two things stand in the way of moving to 0.31 today: it is a beta, and `accesskit_winit`, which carries misty's screen reader support, has only an open pull request for it (AccessKit 656).

## 3. Recommendation

Wait for winit 0.31 and a matching `accesskit_winit`, then build popup windows on `WindowType::Popup`, with an override-redirect window on X11. Keep drawing in the overlay where the window system refuses a popup.

### Why not the others

**Build it on winit 0.30 for X11, Windows, and macOS now.** It leaves out Wayland, the default on most current Linux desktops, and its placing and dismissing code would be thrown away with the move to 0.31.

**Speak `xdg_popup` to the compositor directly.** Misty would need a second Wayland client beside winit's, sharing its connection and its input, with `unsafe` at the boundary.

**Move to the beta now.** Eighteen source files name winit, the API still changes between betas, and screen reader support would be lost until `accesskit_winit` follows.

## 4. The API

Nothing changes for an app: the same `select`, `menu`, `context_menu`, `picker`, and `tooltip` open past the window's edge where the system allows it. A dialog, a floating window, a gallery, and toasts belong to the window and stay in the overlay.

A widget draws a popup through one new call in place of `Popup::new` and `Frame::overlay`, taking the anchor, the wanted size, the side, and what draws the content. Misty decides whether that lands in a popup window or the overlay.

## 5. What It Takes

1. **Placement.** The runtime asks winit for a popup by anchor and side. The compositor may move it, so a popup learns its place after it opens, not while the frame is drawn.
2. **Drawing.** Each popup window has its own surface and frame, sharing the GPU device, the fonts, and the glyph cache with its parent. The first popup must not wait on a new pipeline.
3. **Input.** Pointer input arrives in the popup window's coordinates and is handed to the parent's store, so the focus tree, traps, and callbacks stay as they are. The keyboard stays with the parent window.
4. **Dismissal.** A press outside, in the app or on the desktop, closes the popup and its submenus. A press outside on Wayland arrives as the compositor closing the popup.
5. **Scale.** Winit does not yet say whether a popup's scale factor always matches its parent's (winit 4698). A popup is measured again when it differs.
6. **Screen readers.** The popup's nodes stay in the parent window's tree, as now, at rectangles that may lie outside it. This needs a check with a real screen reader on each system.
7. **Tests.** `TreeWindow` lays popups out against a screen larger than the window, so a test can assert that a menu is whole.

## 6. Decision

Whether to wait for winit 0.31, as recommended, or to build for X11, Windows, and macOS on 0.30 first and accept that Wayland keeps popups inside the window.
