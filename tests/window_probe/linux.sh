# What the Linux drivers beside this file share: the probe's run, what it
# said, the checks, and the pointer. Sourced, with FOLDER set to where the
# pictures and the output go; a driver defines read_place, which reads where
# the window's content is into X, Y, WIDTH, and HEIGHT.
# shellcheck shell=bash
# shellcheck disable=SC2034 # The drivers use the constants.

# How long the probe has to say a line, and to draw its first frame on a
# software renderer, in seconds.
readonly LINE_SECONDS=5
readonly OPEN_SECONDS=30
readonly USAGE_ERROR=2
# The buttons of the pointer, as xdotool counts them.
readonly LEFT=1
readonly RIGHT=3
readonly WHEEL_DOWN=5

FAILURES=0
METHOD_HOME=""
METHOD_PID=""
PROBE_LOG=""
PROBE_NAME=""
PROBE_PID=""

# Starts the probe under a name its log and pictures get, with its arguments.
start_probe() {
  local binary="$1"
  PROBE_NAME="$2"
  shift 2
  PROBE_LOG="${FOLDER}/${PROBE_NAME}.log"
  "${binary}" "$@" >"${PROBE_LOG}" 2>"${FOLDER}/${PROBE_NAME}.errors.log" &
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
  ! has_said "$1"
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
