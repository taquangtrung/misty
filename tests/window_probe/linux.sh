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

# Checks that the probe drew its first frame.
expect_open() {
  check "drew its first frame" holds_within "${OPEN_SECONDS}" has_said "drawn 360x200"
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
