# What drive_wayland.sh asks of sway, two displays of which fill an X11 one.
# Sourced by it.
# shellcheck shell=bash
# shellcheck disable=SC2034 # The driver uses them.

readonly HAS_MAXIMIZED=false
readonly HAS_WHEEL=true
SWAY_PID=""
# The scale of the display the pointer is on.
SCALE=1

# The rectangle of the window with this title, as "x y width height" in
# pixels, its content without what sway draws around it.
place_of() {
  swaymsg -t get_tree | jq -r --arg title "$1" --argjson scale "${SCALE}" '
    .. | objects | select(.name? == $title and .pid? != null)
    | [.rect.x + .window_rect.x, .rect.y + .window_rect.y, .window_rect.width, .window_rect.height]
    | map(. * $scale | round | tostring) | join(" ")'
}

start_compositor() {
  cat >"${RUNTIME}/config" <<'CONFIG'
output X11-1 resolution 1024x768 position 0 0
output X11-2 resolution 1024x768 position 1024 0 scale 1.5
output * background #404040 solid_color
for_window [title=".*"] floating enable
CONFIG
  unset WAYLAND_DISPLAY WAYLAND_SOCKET SWAYSOCK
  # It draws in software, so a proprietary driver on the machine is no matter.
  WLR_BACKENDS=x11 WLR_X11_OUTPUTS=2 WLR_RENDERER=pixman \
    sway --unsupported-gpu --config "${RUNTIME}/config" >"${FOLDER}/sway.log" 2>&1 &
  SWAY_PID=$!
  holds_within "${LINE_SECONDS}" has_sway
  holds_within "${LINE_SECONDS}" focus_desktop
  # New windows open on the display it last had the pointer on.
  swaymsg -q "focus output X11-1"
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

stop_compositor() {
  [[ -n "${SWAY_PID}" ]] || return 0
  kill "${SWAY_PID}" 2>/dev/null || true
  wait "${SWAY_PID}" 2>/dev/null || true
}

# Sizes the probe's window by so much, as the user does.
grow_by() {
  swaymsg -q "[title=\"misty probe\"] resize grow width $1 px, resize grow height $2 px"
}

resize_to() {
  # Refused while the window fills the screen.
  swaymsg -q "[title=\"misty probe\"] resize set width $1 px height $2 px" || true
}

focus_probe() {
  swaymsg -q '[title="misty probe"] focus'
}

has_keyboard() {
  is_told "misty probe" .focused true
}

# Closes the probe's windows but the first; there may be none.
close_others() {
  swaymsg -q '[title="misty (second|modal)"] kill' || true
}

is_inhibiting() {
  is_told "misty probe" .inhibit_idle "$1"
}

is_urgent() {
  is_told "misty probe" .urgent "$1"
}

close_probe() {
  swaymsg -q '[title="misty probe"] kill'
}

close_modal() {
  swaymsg -q '[title="misty modal"] kill'
}

# Whether sway says this of the window with this title.
is_told() {
  swaymsg -t get_tree | jq -e --arg title "$1" --argjson told "$3" "
    [.. | objects | select(.name? == \$title and .pid? != null) | $2] == [\$told]" >/dev/null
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
  close_probe
  expect_end
  swaymsg -q 'output X11-1 scale 1'
  SCALE=1
}

try_more() {
  try_scaled "$1"
  try_composing "$1"
}

try_composing() {
  start_input_method env -u DISPLAY
  open_probe "$1" composing
  expect_composing
  close_probe
  expect_end
  stop_input_method
}
