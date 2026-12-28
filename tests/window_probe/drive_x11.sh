#!/usr/bin/env bash
# Presses, types, and clicks at the probe window on an X11 desktop, and checks
# what the probe says it heard. Pictures and output go to a folder.
#
# Usage: xvfb-run -a -s "-screen 0 1024x768x24" drive_x11.sh PROBE FOLDER
#
# Needs openbox, xdotool, xwininfo, ImageMagick, xclip, dbus-daemon, dbus-send, and fcitx5 with its pinyin. It moves the pointer and
# starts a window manager, so give it a display of its own.
set -euo pipefail

FOLDER="${2:-}"
MANAGER_PID=""
MODAL=""
WINDOW=""

# shellcheck source=tests/window_probe/linux.sh
source "$(dirname "${BASH_SOURCE[0]}")/linux.sh"

clean_up() {
  local pid
  stop_input_method
  stop_desktop
  for pid in ${PROBE_PID} ${MANAGER_PID}; do
    kill "${pid}" 2>/dev/null || true
  done
}

# The probe's own windows with this title.
windows_named() {
  xdotool search --onlyvisible --name "^$1\$" 2>/dev/null || true
}

find_window() {
  WINDOW="$(windows_named "misty probe")"
  [[ -n "${WINDOW}" ]]
}

# Reads the window's content into X, Y, WIDTH, and HEIGHT. Xdotool would count
# the frame around it twice.
read_place() {
  read -r X Y WIDTH HEIGHT < <(xwininfo -id "${WINDOW}" | awk '
    /Absolute upper-left X:/ { x = $NF }
    /Absolute upper-left Y:/ { y = $NF }
    /^ *Width:/ { width = $NF }
    /^ *Height:/ { print x, y, width, $NF }')
}

# Whether a window no manager touches reaches below the probe's.
has_popup_below() {
  local id about top height
  read_place
  while read -r id; do
    about="$(xwininfo -id "${id}" 2>/dev/null)" || continue
    grep -q "Map State: IsViewable" <<<"${about}" || continue
    grep -q "Override Redirect State: yes" <<<"${about}" || continue
    top="$(sed -n 's/.*Absolute upper-left Y: *//p' <<<"${about}")"
    height="$(sed -n 's/^ *Height: *//p' <<<"${about}")"
    ((height > 100 && top + height > Y + HEIGHT)) && return 0
  done < <(xwininfo -root -children | grep -oE '^ +0x[0-9a-f]+')
  return 1
}

has_no_popup_below() {
  ! has_popup_below
}

open_probe() {
  start_probe "$@"
  expect_open
  expect "is on the desktop" find_window
  expect_line "input FocusGained"
}

try_framed() {
  local before_x before_y width height told
  open_probe "$1" framed
  save_picture 1-open

  click 100 34
  xdotool type "Hello 1"
  expect_line "text Hello 1"
  xdotool key ctrl+a ctrl+c End ctrl+v
  expect_line "text Hello 1Hello 1"
  save_picture 2-typed
  xdotool click "${WHEEL_DOWN}"
  expect_line "input Wheel"

  click 200 60 "${RIGHT}"
  expect "the menu goes past the window" has_popup_below
  move_to 220 260
  save_picture 3-menu
  xdotool click "${LEFT}"
  expect_line "chose "
  expect "the menu is gone" has_no_popup_below
  click 200 60 "${RIGHT}"
  expect "the menu opens again" has_popup_below
  xdotool mousemove 1000 740 click "${LEFT}"
  expect_line "menu closed"

  xdotool windowactivate --sync "${WINDOW}"
  read_place
  before_x="${X}" before_y="${Y}"
  drag 100 150 80 50
  expect "moved by its content" is_at "$((before_x + 80))" "$((before_y + 50))"
  told="$(said)"
  click 100 34
  expect_line "pressed: false" "${told}"

  read_place
  width=$((WIDTH + 90)) height=$((HEIGHT + 60))
  # Openbox sizes from anywhere on the window with this press.
  xdotool keydown alt
  drag "$((WIDTH - 10))" "$((HEIGHT - 10))" 90 60 "${RIGHT}"
  xdotool keyup alt
  expect "sized by the desktop" is_sized "${width}" "${height}"
  read_place
  width="${WIDTH}" height="${HEIGHT}"
  expect_line "drawn ${WIDTH}x${HEIGHT}"
  save_picture 4-resized

  xdotool key F1
  expect "fills the desktop" is_wide 1000
  save_picture 5-maximized
  xdotool key F1
  expect "back from it" is_sized "${width}" "${height}"
  xdotool key F2
  expect "fills the screen" is_sized 1024 768
  save_picture 6-fullscreen
  xdotool key F2
  expect "back from full screen" is_sized "${width}" "${height}"
  xdotool key F3
  expect "opens a second window" has_second
  save_picture 7-second

  xdotool windowactivate --sync "${WINDOW}" key alt+F4
  expect_end
}

has_second() {
  [[ -n "$(windows_named "misty second")" ]]
}

try_frameless() {
  local before_x before_y width height
  open_probe "$1" frameless frameless
  check "has no frame" has_no_frame
  save_picture 1-open
  xdotool type "Hello"
  expect_line "text Hello"
  read_place
  before_x="${X}" before_y="${Y}"
  drag 100 150 80 50
  expect "moved by its content" is_at "$((before_x + 80))" "$((before_y + 50))"
  read_place
  width=$((WIDTH + 90)) height="${HEIGHT}"
  drag "$((WIDTH - 2))" 100 90 0
  expect "sized by its edge" is_sized "${width}" "${height}"
  save_picture 2-resized
  xdotool key alt+F4
  expect_end
}

# Everything half as large again, as a user of a dense display has it.
try_scaled() {
  MISTY_X11_SCALE_FACTOR=1.5 start_probe "$1" scaled
  expect_open "540x300 at 1.5"
  expect "is on the desktop" find_window
  expect_line "input FocusGained"
  check "is as large as it is drawn" is_sized 540 300
  click 100 34
  xdotool type "Hello"
  expect_line "text Hello"
  click 200 60 "${RIGHT}"
  expect "the menu goes past the window" has_popup_below
  move_to 220 360
  save_picture 1-menu
  xdotool click "${LEFT}"
  expect_line "chose "
  xdotool key alt+F4
  expect_end
}

try_composing() {
  start_input_method
  XMODIFIERS=@im=fcitx open_probe "$1" composing
  expect_composing
  xdotool key alt+F4
  expect_end
  stop_input_method
}

try_storm() {
  open_probe "$1" storm
  expect_storm
  "${PEER}" close "${WINDOW}"
  expect_end
}

resize_to() {
  xdotool windowsize "${WINDOW}" "$@"
}

focus_probe() {
  xdotool windowactivate "${WINDOW}"
}

has_keyboard() {
  [[ "$(xdotool getwindowfocus)" == "${WINDOW}" ]]
}

has_second() {
  [[ -n "$(windows_named "misty second")" ]]
}

# Closes the probe's windows but the first, as their buttons do.
close_others() {
  local id
  for id in $(windows_named "misty (second|modal)"); do
    # It may be gone by now.
    "${PEER}" close "${id}" 2>/dev/null || true
  done
}

try_family() {
  open_probe "$1" family
  expect_family

  xdotool key F6
  expect "one size only" has_property "${WINDOW}" WM_NORMAL_HINTS "maximum size: 420 by 260"
  xdotool key F6
  expect "any size again" lacks_property "${WINDOW}" WM_NORMAL_HINTS "maximum size"
  xdotool key F9
  expect "above others" has_property "${WINDOW}" _NET_WM_STATE _NET_WM_STATE_ABOVE
  xdotool key F9
  expect "no longer above" lacks_property "${WINDOW}" _NET_WM_STATE _NET_WM_STATE_ABOVE

  expect_awake is_unblanked
  expect_session_end

  xdotool key F7 F3
  expect "asks for the user" has_property "${WINDOW}" WM_HINTS "urgency hint bit is set"
  xdotool windowactivate --sync "${WINDOW}"
  expect "asks no longer" lacks_property "${WINDOW}" WM_HINTS "urgency hint bit is set"
  expect_exchange
  expect_pieces
  xdotool key alt+F4
  expect_end
}

# Whether the X server's own screen saver stays off, or comes on.
is_unblanked() {
  local comes_on=false
  [[ "$1" == true ]] || comes_on=true
  "${PEER}" blank | grep -F "comes on: ${comes_on}" >/dev/null
}

# Checks that a large image, which X11 apps give in pieces, comes whole when
# it is dropped before the last of them.
expect_pieces() {
  local told
  told="$(said)"
  read_place
  check "another app drags an image in" \
    "${PEER}" drag "${WINDOW}" "$((X + 100))" "$((Y + 150))"
  expect_line "input ImageDropped(ImageInput { image: Image { height: 250" "${told}"
}

pasted() {
  xclip -selection clipboard -t "$1" -o
}

copy_as() {
  # It stays to give it, and would hold the output open.
  xclip -selection clipboard -t "$1" -i >/dev/null 2>&1
}

has_modal() {
  MODAL="$(windows_named "misty modal")"
  [[ -n "${MODAL}" ]]
}

is_modal_sized() {
  xwininfo -id "${MODAL}" | grep -q -- "-geometry 220x90"
}

# Checks what the manager is told of the modal window, and closes it.
close_modal() {
  local parent
  parent="$(printf '0x%x' "${WINDOW}")"
  check "belongs to the probe" has_property "${MODAL}" WM_TRANSIENT_FOR "${parent}"
  check "is a dialog" has_property "${MODAL}" _NET_WM_WINDOW_TYPE _NET_WM_WINDOW_TYPE_DIALOG
  check "is modal" has_property "${MODAL}" _NET_WM_STATE _NET_WM_STATE_MODAL
  xdotool windowactivate --sync "${MODAL}" key alt+F4
}

# Whether a window's property says this.
has_property() {
  xprop -id "$1" "$2" | grep -F -- "$3" >/dev/null
}

lacks_property() {
  ! has_property "$@"
}

# Whether the manager put nothing around the window.
has_no_frame() {
  xprop -id "${WINDOW}" _NET_FRAME_EXTENTS | grep -q "= 0, 0, 0, 0"
}

has_manager() {
  xprop -root _NET_SUPPORTING_WM_CHECK | grep -q "window id"
}

main() {
  if (($# != 2)); then
    echo "usage: drive_x11.sh PROBE FOLDER" >&2
    exit "${USAGE_ERROR}"
  fi
  mkdir -p "${FOLDER}"
  trap clean_up EXIT
  unset WAYLAND_DISPLAY WAYLAND_SOCKET
  openbox --sm-disable >"${FOLDER}/openbox.log" 2>&1 &
  MANAGER_PID=$!
  holds_within "${LINE_SECONDS}" has_manager
  try_framed "$1"
  try_frameless "$1"
  try_scaled "$1"
  start_desktop
  try_family "$1"
  stop_desktop
  try_storm "$1"
  try_composing "$1"
  report
}

main "$@"
