# Popup Windows Design

How misty's popups (menus, select lists, tooltips, pickers) extend past the edge of the window that opens them, kept for contributors.

Status: built in misty's own window layer, which is the default on Linux (Wayland and X11) and opt-in on Windows and macOS (`MISTY_WINDOW=own`). Under winit a popup stays inside its window.

## 1. The Problem

Drawn only in the frame's overlay, a popup is moved to stay inside the window and cut down when it is larger. In a small window, such as a dialog or a tool palette, a menu would be squeezed or lose rows. Qt and GTK open popups as windows of their own, so theirs are never cut.

Wayland decided the design. An app cannot place an ordinary window there, or learn where its own windows are: a popup has to be an `xdg_popup`, given an anchor and a side and placed by the compositor. Winit 0.30 offers none, so popup windows came with misty's own window layer.

## 2. What Opens One

- A popup leaves the window only where the window would cut it or lay it over its own anchor. One that fits stays in the overlay.
- Menus, their submenus, select lists, tooltips, cards, completion lists, and pickers hung from an anchor use it, and a date picker larger than its window.
- A picker or dialog centered in the window, a floating window, a gallery, and toasts stay in the overlay.

Nothing changes for an app: the same `select`, `menu`, `context_menu`, `picker`, and `tooltip` open past the window's edge where the system allows it.

## 3. How It Works

- **Drawing.** A frame is drawn once, in the window's coordinates, with popups allowed to lie outside it. Each popup window shows its part of that frame, so focus, traps, and screen reader nodes are untouched.
- **Input.** What the pointer does in a popup window is handed to the window it belongs to, in that window's coordinates. The keyboard stays with that window.
- **Moving.** A popup whose size changes, as a list being filtered does, is moved in place on X11, Windows, and macOS and opened anew on Wayland, where not every compositor can move one.
- **Shadow.** A popup's window is larger than the popup by the reach of its shadow, and that margin leaves the pointer to what is under it. Of the overlay each spot shows on one window only, the parent first, so no shadow lies there twice. On X11 without a compositor, and on Windows, there is no margin and no shadow.
- **Closing.** A popup takes no grab, so a menu closes when its window loses the keyboard. On X11 a click anywhere outside the app closes it too; on Wayland a click on a bare desktop does so only where the desktop takes the keyboard for that.

## 4. What Is Checked

`tests/window_probe` opens a menu taller than its window on a real desktop of each system in CI and chooses an item below the window's edge. How popups fare with a screen reader, and across displays of different scales, is still to be tried by hand.
