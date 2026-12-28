# What drive_wayland.sh asks of GNOME Shell, whose window fills an X11
# display. Sourced by it.
# shellcheck shell=bash
# shellcheck disable=SC2034 # The driver uses them.

# In a window it hands no app the wheel's turns.
readonly HAS_WHEEL=false

SHELL_BUS=""
SHELL_BUS_PID=""
SHELL_PID=""

# shellcheck source=tests/window_probe/wayland_scripted.sh
source "$(dirname "${BASH_SOURCE[0]}")/wayland_scripted.sh"

# What GNOME Shell knows under other names. It draws no title bars.
readonly SCRIPT='
const named = title => global.get_window_actors().map(actor => actor.meta_window)
  .filter(w => (w.title ?? "").match(title));
const bar = w => w.is_fullscreen() ? 0 : BAR;
const place = w => {
  const {x, y, width, height} = w.get_frame_rect();
  return [x, y + bar(w), width, height - bar(w)];
};
const size = (w, width, height) => {
  const {x, y} = w.get_frame_rect();
  w.move_resize_frame(true, x, y, width, height + bar(w));
};
const focus = w => { w.activate(global.get_current_time()); };
const close = w => { w.delete(global.get_current_time()); };
const isFocused = w => w.has_focus();
const isUrgent = w => w.demands_attention;
'

start_compositor() {
  start_shell_bus
  # It asks services of the system bus too, and does without them.
  DBUS_SESSION_BUS_ADDRESS="${SHELL_BUS}" DBUS_SYSTEM_BUS_ADDRESS="${SHELL_BUS}" \
    GSETTINGS_BACKEND=memory LANG=C.UTF-8 MUTTER_DEBUG_DUMMY_MODE_SPECS=1024x768 \
    gnome-shell --nested --wayland --wayland-display=wayland-probe --unsafe-mode \
    >"${FOLDER}/gnome-shell.log" 2>&1 &
  SHELL_PID=$!
  holds_within "${OPEN_SECONDS}" test -S "${RUNTIME}/wayland-probe"
  export WAYLAND_DISPLAY=wayland-probe
  # It starts in the overview, where no window has the keyboard.
  holds_within "${OPEN_SECONDS}" has_left_overview
  # Apps reach the clipboard by its X11 display: it offers them no other way
  # but with a window in front.
  PROBE_ENV=(
    "DISPLAY=$(sed -n 's/.*public X11 display \(:[0-9]*\).*/\1/p' "${FOLDER}/gnome-shell.log")"
    "XAUTHORITY=$(echo "${RUNTIME}"/.mutter-Xwaylandauth.*)"
  )
  holds_within "${LINE_SECONDS}" focus_desktop
}

# Asked to leave while it moves, it would start over.
has_left_overview() {
  [[ "$(ask "const {animationInProgress: moves, visible} = Main.overview;
    const starts = Main.layoutManager._startingUp;
    if (visible && !moves && !starts) Main.overview.hide();
    !visible && !moves && !starts" 2>/dev/null)" == true ]]
}

ask() {
  local answer
  answer="$(call_shell org.gnome.Shell /org/gnome/Shell org.gnome.Shell.Eval \
    "string:{ ${SCRIPT/BAR/$(title_bar)} $1; }")"
  [[ "${answer}" == *"boolean true"* ]] || return 1
  tr -d '\n' <<<"${answer}" | sed 's/^ *boolean true *//'
}
