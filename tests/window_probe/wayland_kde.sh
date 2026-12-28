# What drive_wayland.sh asks of KDE's KWin, whose window fills an X11
# display. Sourced by it.
# shellcheck shell=bash
# shellcheck disable=SC2034 # The driver uses them.

readonly HAS_WHEEL=true

SHELL_BUS=""
SHELL_BUS_PID=""
SHELL_PID=""

# shellcheck source=tests/window_probe/wayland_scripted.sh
source "$(dirname "${BASH_SOURCE[0]}")/wayland_scripted.sh"

# What KWin knows under other names. A window whose frame is its content
# alone has misty's title bar in it, if any.
readonly SCRIPT='
const named = title => workspace.windowList().filter(w => w.caption.match(title));
const bar = w => w.fullScreen || w.frameGeometry.height > w.clientGeometry.height ? 0 : BAR;
const place = w => {
  const {x, y, width, height} = w.clientGeometry;
  return [x, y + bar(w), width, height - bar(w)];
};
const size = (w, width, height) => {
  const {x, y} = w.frameGeometry;
  const around = w.frameGeometry.height - w.clientGeometry.height;
  w.frameGeometry = {x, y, width, height: height + bar(w) + around};
};
const focus = w => { workspace.activeWindow = w; };
const close = w => { w.closeWindow(); };
const isFocused = w => w.active;
const isUrgent = w => w.demandsAttention;
'

start_compositor() {
  start_shell_bus
  DBUS_SESSION_BUS_ADDRESS="${SHELL_BUS}" LANG=C.UTF-8 \
    QT_LOGGING_RULES="kwin_scripting.debug=true;js.debug=true" \
    kwin_wayland --x11-display "${DISPLAY}" --width 1024 --height 768 \
    --no-lockscreen --no-global-shortcuts --socket wayland-probe \
    >"${FOLDER}/kwin.log" 2>&1 &
  SHELL_PID=$!
  holds_within "${OPEN_SECONDS}" test -S "${RUNTIME}/wayland-probe"
  export WAYLAND_DISPLAY=wayland-probe
  holds_within "${OPEN_SECONDS}" has_kwin
  holds_within "${LINE_SECONDS}" focus_desktop
}

has_kwin() {
  [[ "$(ask "named('^\$').length >= 0" 2>/dev/null)" == true ]]
}

# KWin runs files, which can print to its log alone.
ask() {
  local file name id
  file="$(mktemp "${RUNTIME}/ask-XXXXXXXX")"
  name="$(basename "${file}")"
  {
    echo "${SCRIPT/BAR/$(title_bar)}"
    echo "print('${name} ' + JSON.stringify($1));"
  } >"${file}"
  id="$(call_shell org.kde.KWin /Scripting org.kde.kwin.Scripting.loadScript \
    "string:${file}" "string:${name}" | awk '{ print $2 }')"
  call_shell org.kde.KWin "/Scripting/Script${id}" org.kde.kwin.Script.run >/dev/null
  holds_within "${LINE_SECONDS}" grep -q "${name} " "${FOLDER}/kwin.log"
  sed -n "s/^.*${name} //p" "${FOLDER}/kwin.log"
  call_shell org.kde.KWin /Scripting org.kde.kwin.Scripting.unloadScript \
    "string:${name}" >/dev/null
}
