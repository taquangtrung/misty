# What drive_wayland.sh asks of a desktop that runs scripts, KWin or GNOME
# Shell. Sourced by the file of each, which defines ask: it runs a
# JavaScript expression in the desktop and prints its value as JSON. In it
# named(TITLE) gives the windows whose title matches, and place, size, focus,
# close, isFocused, and isUrgent do that with a window, or tell it.
# shellcheck shell=bash
# shellcheck disable=SC2034 # The driver uses them.

readonly HAS_MAXIMIZED=true
# How tall the title bar is that misty draws where the desktop draws none.
readonly TITLE_BAR=35
readonly PROBE="named('^misty probe\$')"

# The rectangle of the window with this title, as "x y width height" in
# pixels, its content without the title bar.
place_of() {
  ask "named('^$1\$').map(place)" \
    | jq -r '.[] | map(round | tostring) | join(" ")'
}

# How tall the probe's own title bar is in this run.
title_bar() {
  [[ "${PROBE_NAME}" == frameless ]] && echo 0 || echo "${TITLE_BAR}"
}

grow_by() {
  read_place
  resize_to "$((WIDTH + $1))" "$((HEIGHT + $2))"
}

resize_to() {
  ask "${PROBE}.map(w => size(w, $1, $2))" >/dev/null
}

focus_probe() {
  ask "${PROBE}.map(focus)" >/dev/null
}

has_keyboard() {
  [[ "$(ask "${PROBE}.map(isFocused)")" == "[true]" ]]
}

is_urgent() {
  [[ "$(ask "${PROBE}.map(isUrgent)")" == "[$1]" ]]
}

# Neither says which windows keep the screen awake.
is_inhibiting() {
  true
}

close_probe() {
  ask "${PROBE}.map(close)" >/dev/null
}

close_others() {
  ask "named('^misty (second|modal)\$').map(close)" >/dev/null
}

close_modal() {
  ask "named('^misty modal\$').map(close)" >/dev/null
}

# Starts a session bus for the desktop alone: the probe has none, or that of
# start_desktop, whose stand-ins would confuse a real one.
start_shell_bus() {
  local about
  about="$(dbus-daemon --session --fork --print-address=1 --print-pid=1)"
  SHELL_BUS="$(head -n 1 <<<"${about}")"
  SHELL_BUS_PID="$(tail -n 1 <<<"${about}")"
}

# Sends the desktop a call and prints the answer.
call_shell() {
  DBUS_SESSION_BUS_ADDRESS="${SHELL_BUS}" \
    dbus-send --session --print-reply=literal --dest="$1" "${@:2}"
}

stop_compositor() {
  local pid
  for pid in ${SHELL_PID} ${SHELL_BUS_PID}; do
    kill "${pid}" 2>/dev/null || true
  done
  [[ -z "${SHELL_PID}" ]] || wait "${SHELL_PID}" 2>/dev/null || true
}

# It has one display, and its own way of input methods.
try_more() {
  true
}
