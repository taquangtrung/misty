#!/usr/bin/env bash
# Presses, types, and clicks at the probe window on a Wayland desktop that
# fills an X11 display, and checks what the probe says it heard. Pictures and
# output go to a folder.
#
# Usage: xvfb-run -a -s "-screen 0 1024x768x24" \
#          drive_wayland.sh PROBE FOLDER [sway|kde|gnome]
#
# Needs the desktop (sway unless named, KDE's KWin, or GNOME Shell), xdotool,
# xwininfo, ImageMagick, jq, wl-clipboard, dbus-daemon, and dbus-send, and on
# sway fcitx5 with its pinyin. The X11 display gives the desktop a keyboard
# and a pointer, which a headless one lacks. What a test asks of the desktop
# is in a file of its own beside this one, wayland_DESKTOP.sh.
set -euo pipefail

FOLDER="${2:-}"
DESKTOP="${3:-sway}"
RUNTIME=""

# shellcheck source=tests/window_probe/linux.sh
source "$(dirname "${BASH_SOURCE[0]}")/linux.sh"
# shellcheck source=tests/window_probe/wayland_sway.sh
source "$(dirname "${BASH_SOURCE[0]}")/wayland_${DESKTOP}.sh"

clean_up() {
  stop_input_method
  stop_desktop
  [[ -z "${PROBE_PID}" ]] || kill "${PROBE_PID}" 2>/dev/null || true
  stop_compositor
  rm -rf "${RUNTIME}"
}

# Reads the probe's content into X, Y, WIDTH, and HEIGHT.
read_place() {
  read -r X Y WIDTH HEIGHT < <(place_of "misty probe")
}

has_second() {
  [[ -n "$(place_of "misty second")" ]]
}

# Puts the desktop's window, or that of its first display, in front and gives
# it the keyboard, as no manager does.
focus_desktop() {
  local window
  # They have no names to find them by, but the first was made first.
  window="$(xwininfo -root -children | grep -oE '^ +0x[0-9a-f]+' | sort | head -n 1)" || return 1
  xdotool windowraise "${window// /}" windowfocus "${window// /}"
}

open_probe() {
  start_probe "$@"
  expect_open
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
  if "${HAS_WHEEL}"; then
    xdotool click "${WHEEL_DOWN}"
    expect_line "input Wheel"
  fi

  # An item below the window's edge can be chosen only from a popup of its own.
  click 200 60 "${RIGHT}"
  sleep 0.5
  save_picture 3-menu
  click 220 260
  expect_line "chose "
  told="$(said)"
  click 200 60 "${RIGHT}"
  expect_line "input PointerButton" "${told}"
  xdotool key Escape
  expect_line "menu closed"

  read_place
  before_x="${X}" before_y="${Y}"
  drag 100 150 80 50
  expect "moved by its content" is_at "$((before_x + 80))" "$((before_y + 50))"
  told="$(said)"
  click 100 34
  expect_line "pressed: false" "${told}"

  width=$((WIDTH + 90)) height=$((HEIGHT + 60))
  grow_by 90 60
  expect "sized by the desktop" is_sized "${width}" "${height}"
  read_place
  width="${WIDTH}" height="${HEIGHT}"
  expect_line "drawn ${WIDTH}x${HEIGHT}"
  save_picture 4-resized

  if "${HAS_MAXIMIZED}"; then
    xdotool key F1
    expect "fills the desktop" is_wide 1000
    xdotool key F1
    expect "back from it" is_sized "${width}" "${height}"
  fi
  xdotool key F2
  expect "fills the screen" is_sized 1024 768
  save_picture 5-fullscreen
  xdotool key F2
  expect "back from full screen" is_sized "${width}" "${height}"
  xdotool key F3
  expect "opens a second window" has_second
  save_picture 6-second

  close_probe
  expect_end
}

try_frameless() {
  local before_x before_y width height
  open_probe "$1" frameless frameless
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
  close_probe
  expect_end
}

try_storm() {
  open_probe "$1" storm
  expect_storm
  close_probe
  expect_end
}

try_family() {
  open_probe "$1" family
  expect_family

  expect_awake is_inhibiting
  expect_session_end

  xdotool key F7 F3
  expect "asks for the user" is_urgent true
  focus_probe
  expect "asks no longer" is_urgent false
  expect_exchange
  close_probe
  expect_end
}

pasted() {
  wl-paste --no-newline --type "$1"
}

copy_as() {
  wl-copy --type "$1" >/dev/null 2>&1
}

has_modal() {
  [[ -n "$(place_of "misty modal")" ]]
}

is_modal_sized() {
  local width height
  read -r _ _ width height < <(place_of "misty modal")
  ((width == 220 && height == 90))
}

main() {
  if (($# < 2 || $# > 3)); then
    echo "usage: drive_wayland.sh PROBE FOLDER [sway|kde|gnome]" >&2
    exit "${USAGE_ERROR}"
  fi
  mkdir -p "${FOLDER}"
  trap clean_up EXIT
  RUNTIME="$(mktemp -d)"
  chmod 700 "${RUNTIME}"
  export XDG_RUNTIME_DIR="${RUNTIME}"
  echo "     ${DESKTOP}: starts"
  start_compositor
  try_framed "$1"
  try_frameless "$1"
  start_desktop
  try_family "$1"
  stop_desktop
  try_storm "$1"
  try_more "$1"
  report
}

main "$@"
