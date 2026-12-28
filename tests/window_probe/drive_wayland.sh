#!/usr/bin/env bash
# Presses, types, and clicks at the probe window on a Wayland desktop, a sway
# that fills an X11 display, and checks what the probe says it heard.
# Pictures and output go to a folder.
#
# Usage: xvfb-run -a -s "-screen 0 1024x768x24" drive_wayland.sh PROBE FOLDER
#
# Needs sway, xdotool, xwininfo, ImageMagick, jq, wl-clipboard, dbus-daemon, dbus-send, and fcitx5 with its pinyin. The X11 display gives sway a
# keyboard and a pointer, which a headless one lacks. Sway has no maximized windows, so filling
# the desktop is left to the drivers of the other systems.
set -euo pipefail

FOLDER="${2:-}"
SWAY_PID=""
RUNTIME=""
# The scale of the display the pointer is on.
SCALE=1

# shellcheck source=tests/window_probe/linux.sh
source "$(dirname "${BASH_SOURCE[0]}")/linux.sh"

clean_up() {
  local pid
  stop_input_method
  stop_desktop
  for pid in ${PROBE_PID} ${SWAY_PID}; do
    kill "${pid}" 2>/dev/null || true
  done
  if [[ -n "${SWAY_PID}" ]]; then
    wait "${SWAY_PID}" 2>/dev/null || true
  fi
  rm -rf "${RUNTIME}"
}

# The rectangle of the window with this title, as "x y width height" in
# pixels, its content without what sway draws around it.
place_of() {
  swaymsg -t get_tree | jq -r --arg title "$1" --argjson scale "${SCALE}" '
    .. | objects | select(.name? == $title and .pid? != null)
    | [.rect.x + .window_rect.x, .rect.y + .window_rect.y, .window_rect.width, .window_rect.height]
    | map(. * $scale | round | tostring) | join(" ")'
}

# Reads the probe's content into X, Y, WIDTH, and HEIGHT.
read_place() {
  read -r X Y WIDTH HEIGHT < <(place_of "misty probe")
}

has_second() {
  [[ -n "$(place_of "misty second")" ]]
}

start_sway() {
  RUNTIME="$(mktemp -d)"
  chmod 700 "${RUNTIME}"
  cat >"${RUNTIME}/config" <<'CONFIG'
output X11-1 resolution 1024x768 position 0 0
output X11-2 resolution 1024x768 position 1024 0 scale 1.5
output * background #404040 solid_color
for_window [title=".*"] floating enable
CONFIG
  export XDG_RUNTIME_DIR="${RUNTIME}"
  unset WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK
  # It draws in software, so a proprietary driver on the machine is no matter.
  WLR_BACKENDS=x11 WLR_X11_OUTPUTS=2 WLR_RENDERER=pixman \
    sway --unsupported-gpu --config "${RUNTIME}/config" >"${FOLDER}/sway.log" 2>&1 &
  SWAY_PID=$!
  holds_within "${LINE_SECONDS}" has_sway
  holds_within "${LINE_SECONDS}" focus_sway
}

# Puts the window of sway's first display in front, over that of the second,
# and gives it the keyboard, as no manager does.
focus_sway() {
  local window
  # They have no names to find them by, but the first was made first.
  window="$(xwininfo -root -children | grep -oE '^ +0x[0-9a-f]+' | sort | head -n 1)" || return 1
  xdotool windowraise "${window// /}" windowfocus "${window// /}"
}

# Whether sway listens, its sockets then in the environment.
has_sway() {
  local socket
  for socket in "${RUNTIME}"/sway-ipc.*.sock; do
    [[ -S "${socket}" ]] || return 1
    export SWAYSOCK="${socket}"
  done
  for socket in "${RUNTIME}"/wayland-?; do
    [[ -S "${socket}" ]] || return 1
    WAYLAND_DISPLAY="$(basename "${socket}")"
    export WAYLAND_DISPLAY
  done
  swaymsg -q -t get_version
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
  xdotool click "${WHEEL_DOWN}"
  expect_line "input Wheel"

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
  swaymsg -q '[title="misty probe"] resize grow width 90 px, resize grow height 60 px'
  expect "sized by the desktop" is_sized "${width}" "${height}"
  read_place
  width="${WIDTH}" height="${HEIGHT}"
  expect_line "drawn ${WIDTH}x${HEIGHT}"
  save_picture 4-resized

  xdotool key F2
  expect "fills the screen" is_sized 1024 768
  save_picture 5-fullscreen
  xdotool key F2
  expect "back from full screen" is_sized "${width}" "${height}"
  xdotool key F3
  expect "opens a second window" has_second
  save_picture 6-second

  swaymsg -q '[title="misty probe"] kill'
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
  swaymsg -q '[title="misty probe"] kill'
  expect_end
}

# Between displays of different scales, and on one whose scale changes.
try_scaled() {
  local told
  open_probe "$1" scaled
  swaymsg -q '[title="misty probe"] move to output X11-2'
  expect_line "drawn 540x300 at 1.5"
  swaymsg -q 'output X11-2 scale 2'
  expect_line "drawn 720x400 at 2"
  told="$(said)"
  swaymsg -q '[title="misty probe"] move to output X11-1'
  expect_line "drawn 360x200 at 1" "${told}"

  told="$(said)"
  swaymsg -q 'output X11-1 scale 1.5'
  SCALE=1.5
  expect_line "drawn 540x300 at 1.5" "${told}"
  # With room under it for the menu.
  swaymsg -q '[title="misty probe"] move absolute position 40 40'
  click 100 34
  xdotool type "Hello"
  expect_line "text Hello"
  click 200 60 "${RIGHT}"
  sleep 0.5
  move_to 220 360
  save_picture 1-menu
  xdotool click "${LEFT}"
  expect_line "chose "
  swaymsg -q '[title="misty probe"] kill'
  expect_end
  swaymsg -q 'output X11-1 scale 1'
  SCALE=1
}

try_storm() {
  open_probe "$1" storm
  expect_storm
  swaymsg -q '[title="misty probe"] kill'
  expect_end
}

resize_to() {
  # Refused while the window fills the screen.
  swaymsg -q "[title=\"misty probe\"] resize set width $1 px height $2 px" || true
}

focus_probe() {
  swaymsg -q '[title="misty probe"] focus'
}

# Closes the probe's windows but the first; there may be none.
close_others() {
  swaymsg -q '[title="misty (second|modal)"] kill' || true
}

try_family() {
  open_probe "$1" family
  expect_family

  expect_awake is_inhibiting
  expect_session_end

  xdotool key F7 F3
  expect "asks for the user" is_told "misty probe" .urgent true
  swaymsg -q '[title="misty probe"] focus'
  expect "asks no longer" is_told "misty probe" .urgent false
  expect_exchange
  swaymsg -q '[title="misty probe"] kill'
  expect_end
}

is_inhibiting() {
  is_told "misty probe" .inhibit_idle "$1"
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

close_modal() {
  swaymsg -q '[title="misty modal"] kill'
}

# Whether sway says this of the window with this title.
is_told() {
  swaymsg -t get_tree | jq -e --arg title "$1" --argjson told "$3" "
    [.. | objects | select(.name? == \$title and .pid? != null) | $2] == [\$told]" >/dev/null
}

try_composing() {
  start_input_method env -u DISPLAY
  open_probe "$1" composing
  expect_composing
  swaymsg -q '[title="misty probe"] kill'
  expect_end
  stop_input_method
}

main() {
  if (($# != 2)); then
    echo "usage: drive_wayland.sh PROBE FOLDER" >&2
    exit "${USAGE_ERROR}"
  fi
  mkdir -p "${FOLDER}"
  trap clean_up EXIT
  start_sway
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
