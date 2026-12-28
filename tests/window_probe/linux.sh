# What the Linux drivers beside this file share: the probe's run, what it
# said, the checks, and the pointer. Sourced, with FOLDER set to where the
# pictures and the output go; a driver defines read_place, which reads where
# the window's content is into X, Y, WIDTH, and HEIGHT.
# shellcheck shell=bash
# shellcheck disable=SC2034 # The drivers use the constants.

# How long the probe has to say a line, and to draw its first frame on a
# software renderer, in seconds.
readonly STORM_STEPS=120
LINE_SECONDS=5
readonly OPEN_SECONDS=30
readonly USAGE_ERROR=2
# The buttons of the pointer, as xdotool counts them.
readonly LEFT=1
readonly RIGHT=3
readonly WHEEL_DOWN=5

BUS_PID=""
FAILURES=0
METHOD_HOME=""
METHOD_PID=""
PROBE_LOG=""
# What the environment of the probe has that the driver has not.
PROBE_ENV=()
PROBE_NAME=""
PROBE_PID=""
DESKTOP_LOG=""
DESKTOP_PID=""
# Stands in for other apps; built beside the probe.
PEER="${1:-}_peer"

# Starts the probe under a name its log and pictures get, with its arguments.
start_probe() {
  local binary="$1"
  PROBE_NAME="$2"
  shift 2
  PROBE_LOG="${FOLDER}/${PROBE_NAME}.log"
  # There to be read before the probe is.
  : >"${PROBE_LOG}"
  env "${PROBE_ENV[@]}" "${binary}" "$@" >"${PROBE_LOG}" 2>"${FOLDER}/${PROBE_NAME}.errors.log" &
  PROBE_PID=$!
}

# Says that something holds, by running the command after it.
check() {
  local what="$1"
  shift
  if "$@"; then
    echo "ok   ${PROBE_NAME}: ${what}"
  else
    echo "FAIL ${PROBE_NAME}: ${what}"
    FAILURES=$((FAILURES + 1))
  fi
}

# Runs a command until it holds, for so many seconds at most.
holds_within() {
  local end=$((SECONDS + $1))
  shift
  until "$@"; do
    ((SECONDS < end)) || return 1
    sleep 0.1
  done
}

# Checks that something comes to hold.
expect() {
  local what="$1"
  shift
  check "${what}" holds_within "${LINE_SECONDS}" "$@"
}

# How many lines the probe said so far.
said() {
  wc -l <"${PROBE_LOG}"
}

# Whether the probe said a line with this text, after so many lines.
has_said() {
  tail -n "+$((${2:-0} + 1))" "${PROBE_LOG}" | grep -F -- "$1" >/dev/null
}

# Checks that the probe says a line with this text, after so many lines.
expect_line() {
  expect "said \"$1\"" has_said "$1" "${2:-0}"
}

# shellcheck disable=SC2120 # Most runs open it at its usual size.
# Checks that the probe drew its first frame, of this size at this scale.
expect_open() {
  check "drew its first frame" holds_within "${OPEN_SECONDS}" has_said "drawn ${1:-360x200 at 1}"
}

# Whether two numbers are at most so far apart.
is_near() {
  local apart=$(($1 - $2))
  ((${apart#-} <= $3))
}

has_ended() {
  ! kill -0 "${PROBE_PID}" 2>/dev/null
}

# Checks that the probe, asked to close, ends by itself and well.
expect_end() {
  local status=0
  expect_line "asked to close"
  expect_line "ended"
  if ! holds_within "${LINE_SECONDS}" has_ended; then
    check "ended by itself" false
    kill -KILL "${PROBE_PID}"
  fi
  wait "${PROBE_PID}" || status=$?
  PROBE_PID=""
  check "ended well (${status})" test "${status}" -eq 0
}

# shellcheck disable=SC2120 # Not every driver has something come before.
# Starts an input method, fcitx5 composing pinyin, on a session bus and with
# settings of its own, given what comes before its command (env and the like).
start_input_method() {
  METHOD_HOME="$(mktemp -d)"
  mkdir -p "${METHOD_HOME}/fcitx5/conf"
  cat >"${METHOD_HOME}/fcitx5/profile" <<'PROFILE'
[Groups/0]
Name=Default
Default Layout=us
DefaultIM=pinyin

[Groups/0/Items/0]
Name=pinyin
Layout=

[GroupOrder]
0=Default
PROFILE
  # On X11 it would show what it composes in a window of its own.
  echo "UseOnTheSpot=True" >"${METHOD_HOME}/fcitx5/conf/xim.conf"
  # The bus ends with fcitx5, but not the other way round, so its number is
  # the one to keep.
  # shellcheck disable=SC2016 # The inner shell expands them.
  XDG_CONFIG_HOME="${METHOD_HOME}" XDG_DATA_HOME="${METHOD_HOME}/data" \
    dbus-run-session -- bash -c 'echo $$ >"$1"; shift; exec "$@" fcitx5' \
    input-method "${METHOD_HOME}/pid" "$@" >"${FOLDER}/fcitx5.log" 2>&1 &
  holds_within "${LINE_SECONDS}" test -s "${METHOD_HOME}/pid"
  METHOD_PID="$(<"${METHOD_HOME}/pid")"
  holds_within "${LINE_SECONDS}" has_pinyin
}

# Whether the input method is ready: pinyin is the last thing it loads that
# it needs.
has_pinyin() {
  grep -q "Loaded addon pinyin$" "${FOLDER}/fcitx5.log"
}

stop_input_method() {
  [[ -n "${METHOD_PID}" ]] || return 0
  kill "${METHOD_PID}" 2>/dev/null || true
  # Fcitx5 writes its settings as it ends.
  holds_within "${LINE_SECONDS}" has_no_input_method || true
  rm -rf "${METHOD_HOME}"
  METHOD_PID=""
}

has_no_input_method() {
  ! kill -0 "${METHOD_PID}" 2>/dev/null
}

# Checks that pinyin typed at the open probe shows as it is composed, and is
# text once chosen.
expect_composing() {
  expect_line "input Ime(Enabled)"
  xdotool type --delay 100 "ni"
  expect_line 'text: "ni"'
  save_picture 1-composing
  check "nothing is typed before it is chosen" has_not_said "text ni"
  xdotool key space
  expect_line 'Ime(Commit("你"))'
  expect_line "text 你"
}

has_not_said() {
  ! has_said "$1" "${2:-0}"
}

# Checks what the open probe says of itself and its other windows, the same on
# every desktop: a modal window that holds it back, the size the app gives it,
# and the displays. The driver has the modal window's place and closes it.
expect_family() {
  local told
  xdotool key F10
  expect_line "display 1024x768 at 0,0 scaled 1"
  expect_line "window buttons Left"
  xdotool key F5
  expect "sized by the app" is_sized 420 260
  expect_line "drawn 420x260"
  xdotool key F4
  expect "opens a modal window" has_modal
  expect "the modal window has its size" is_modal_sized
  save_picture 1-modal
  told="$(said)"
  click 20 80
  sleep 0.5
  check "a modal window holds back a press" has_not_said "pressed: true" "${told}"
  close_modal
  expect_line "closed another"
  expect "the modal window is gone" has_no_modal
  told="$(said)"
  click 20 80
  expect_line "pressed: true" "${told}"
}

# Starts a session bus with what a desktop has on it, which the stand-in for
# other apps serves; the login service is looked for on the system bus, which
# is the same one here.
start_desktop() {
  local about
  about="$(dbus-daemon --session --fork --print-address=1 --print-pid=1)"
  DBUS_SESSION_BUS_ADDRESS="$(head -n 1 <<<"${about}")"
  DBUS_SYSTEM_BUS_ADDRESS="${DBUS_SESSION_BUS_ADDRESS}"
  export DBUS_SESSION_BUS_ADDRESS DBUS_SYSTEM_BUS_ADDRESS
  BUS_PID="$(tail -n 1 <<<"${about}")"
  DESKTOP_LOG="${FOLDER}/desktop.log"
  "${PEER}" desktop >"${DESKTOP_LOG}" 2>&1 &
  DESKTOP_PID=$!
  holds_within "${LINE_SECONDS}" desktop_said "serves"
}

stop_desktop() {
  local pid
  for pid in ${DESKTOP_PID} ${BUS_PID}; do
    kill "${pid}" 2>/dev/null || true
  done
  DESKTOP_PID="" BUS_PID=""
  unset DBUS_SESSION_BUS_ADDRESS DBUS_SYSTEM_BUS_ADDRESS
}

desktop_said() {
  grep -F -- "$1" "${DESKTOP_LOG}" >/dev/null
}

# Checks that the probe has the screen kept awake, and lets it sleep, by the
# desktop's service and by what the driver names: a command given true while
# it is to be awake and false after.
expect_awake() {
  xdotool key F8
  expect "asks the desktop to keep the screen awake" desktop_said "waits for window_probe:"
  expect "keeps the screen awake" "$1" true
  xdotool key F8
  expect "tells the desktop it may sleep" desktop_said "waits no longer for 41"
  expect "lets the screen sleep" "$1" false
}

# Tells a service of the desktop something, with its arguments.
tell_desktop() {
  dbus-send --print-reply --dest="$1" "$2" "$3" "${@:4}" >/dev/null
}

# Whether the probe has heard so many times that the session ends.
has_heard_ends() {
  [[ "$(grep -c -F "the session ends" "${PROBE_LOG}")" == "$1" ]]
}

# Checks that the probe hears of the end of the session in time to save, as
# the user logs out and as the computer turns off.
expect_session_end() {
  local manager=org.gnome.SessionManager login=org.freedesktop.login1
  expect "is known to the session manager" desktop_said "knows window_probe"
  expect "has turning off wait" desktop_said "delays shutdown for window_probe"
  tell_desktop "${manager}" /org/gnome/SessionManager "${manager}.Logout" uint32:0
  expect "saves as the user logs out" has_heard_ends 1
  expect "lets the user log out" desktop_said "has saved: true"
  tell_desktop "${login}" /org/freedesktop/login1 "${login}.Manager.PowerOff" boolean:false
  expect "saves as the computer turns off" has_heard_ends 2
  expect "lets the computer turn off" desktop_said "turns off"
}

# Does things to the probe's windows at random, faster than they can follow,
# and checks that it lives, hears its keys after, and comes to rest. The
# driver has the commands that do it: resize_to, focus_probe, and
# close_others, and has_keyboard, whether the window has the keyboard.
# STORM_SEED repeats one run.
expect_storm() {
  local seed="${STORM_SEED:-${RANDOM}}" told step
  local keys=(F1 F1 F2 F2 F3 F4 F5 F6 F8 F9 Escape a)
  echo "     ${PROBE_NAME}: storm with STORM_SEED=${seed}"
  RANDOM="${seed}"
  for ((step = 0; step < STORM_STEPS; step++)); do
    case $((RANDOM % 8)) in
      0) resize_to "$((RANDOM % 900 + 1))" "$((RANDOM % 700 + 1))" ;;
      1) focus_probe ;;
      2) close_others ;;
      3) xdotool click "${RIGHT}" ;;
      *) xdotool key "${keys[RANDOM % ${#keys[@]}]}" ;;
    esac
  done
  # A key it has yet to hear may open another window.
  expect "catches up" is_at_rest
  # What a full screen window covers is reached only once it is none.
  expect "has its other windows closed" has_closed_others
  # A right press beside the window opens the desktop's own menu, which has
  # the keyboard until it closes.
  xdotool key Escape
  expect "has the keyboard back" has_keyboard_back
  told="$(said)"
  xdotool key b
  expect_line "input Key(Key { code: Char('b')" "${told}"
  xdotool key Escape
  expect "comes to rest" is_at_rest
}

has_closed_others() {
  close_others
  sleep 0.2
  ! has_second && ! has_modal
}

# Whether the probe takes the keyboard, asked to.
has_keyboard_back() {
  focus_probe
  sleep 0.1
  has_keyboard && [[ "$(grep "^input Focus" "${PROBE_LOG}" | tail -n 1)" == "input FocusGained" ]]
}

# Whether the probe says nothing for a while.
is_at_rest() {
  local told
  told="$(said)"
  sleep 1
  [[ "$(said)" == "${told}" ]]
}

# Checks that images and cut files go to other apps and come from them, by
# the clipboard and by a drag. The driver has the tools that stand in for
# another app: pasted gives what the clipboard holds as a kind, and copy_as
# puts what it reads there as one.
expect_exchange() {
  local told
  xdotool key F11
  expect_line "copied an image: Ok"
  expect "another app pastes the image" is_picture_pasted 300x300
  xdotool key F12
  expect_line "cut a file: Ok"
  expect "another app is told of the cut" is_pasted x-special/gnome-copied-files \
    $'cut\nfile:///tmp/cut%20me'
  expect "in the words of KDE as well" is_pasted application/x-kde-cutselection 1
  xdotool key Next
  expect_line 'clipboard files ["/tmp/cut me"] Cut'
  copy_as text/uri-list <<<"file:///tmp/cut%20me"
  expect "another app copies a file" is_pasted text/uri-list "file:///tmp/cut%20me"
  xdotool key Next
  expect_line 'clipboard files ["/tmp/cut me"] Copy'
  convert -size 5x4 xc:red png:- | copy_as image/png
  expect "another app copies an image" is_picture_pasted 5x4
  xdotool key Next
  expect_line "clipboard image 5x4"

  told="$(said)"
  xdotool key Prior
  drag 100 150 60 20
  expect_line "drags an image: true" "${told}"
  expect_line "input ImageDropped(ImageInput { image: Image { height: 300" "${told}"
}

is_pasted() {
  [[ "$(pasted "$1" 2>/dev/null)" == "$2" ]]
}

is_picture_pasted() {
  [[ "$(pasted image/png 2>/dev/null | identify -format %wx%h - 2>/dev/null)" == "$1" ]]
}

has_no_modal() {
  ! has_modal
}

# Says how it went, and fails if a check did.
report() {
  if ((FAILURES > 0)); then
    echo "${FAILURES} failed"
    return 1
  fi
  echo "all well"
}

save_picture() {
  import -window root "${FOLDER}/${PROBE_NAME}-$1.png"
}

is_at() {
  read_place
  is_near "${X}" "$1" 12 && is_near "${Y}" "$2" 12
}

is_sized() {
  read_place
  is_near "${WIDTH}" "$1" 12 && is_near "${HEIGHT}" "$2" 12
}

is_wide() {
  read_place
  ((WIDTH > $1))
}

# Moves the pointer to a place in the window's content.
move_to() {
  read_place
  xdotool mousemove "$((X + $1))" "$((Y + $2))"
  sleep 0.1
}

click() {
  move_to "$1" "$2"
  xdotool click "${3:-${LEFT}}"
}

# Drags from a place in the window's content by so much, in steps.
drag() {
  local button="${5:-${LEFT}}"
  move_to "$1" "$2"
  xdotool mousedown "${button}"
  sleep 0.2
  for _ in {1..10}; do
    xdotool mousemove_relative -- "$(($3 / 10))" "$(($4 / 10))"
    sleep 0.03
  done
  xdotool mouseup "${button}"
}
