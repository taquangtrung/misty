#!/usr/bin/env bash
# Moves about in a window on an X11 desktop with the keyboard while Orca, the
# screen reader, is on, and checks what Orca says. It says it to no one: the
# words are read from its log.
#
# Usage: xvfb-run -a -s "-screen 0 1024x768x24" drive_reader.sh PROBE FOLDER
#
# PROBE is the window_probe_reader example. Needs orca, speech-dispatcher,
# at-spi2-core, openbox, xdotool, ImageMagick, and dbus-daemon. It starts a
# window manager and a session bus, so give it a display of its own.
set -euo pipefail

FOLDER="${2:-}"
HOME_FOLDER=""
MANAGER_PID=""
READER_LOG="${FOLDER}/orca.log"
READER_PID=""

# shellcheck source=tests/window_probe/linux.sh
source "$(dirname "${BASH_SOURCE[0]}")/linux.sh"

# Orca takes longer to say a thing than the window to do it.
LINE_SECONDS=10

clean_up() {
  local pid
  for pid in ${PROBE_PID} ${READER_PID} ${MANAGER_PID} ${BUS_PID}; do
    kill "${pid}" 2>/dev/null || true
  done
  rm -rf "${HOME_FOLDER}"
}

# Starts a session bus, which starts what screen readers need of it.
start_bus() {
  local about
  about="$(dbus-daemon --session --fork --print-address=1 --print-pid=1)"
  DBUS_SESSION_BUS_ADDRESS="$(head -n 1 <<<"${about}")"
  export DBUS_SESSION_BUS_ADDRESS
  BUS_PID="$(tail -n 1 <<<"${about}")"
}

start_reader() {
  local data="${HOME_FOLDER}/.local/share/orca"
  : >"${READER_LOG}"
  # Orca runs this as it starts. Without it, what it says reaches the log
  # only once there is much of it.
  mkdir -p "${data}"
  echo "import orca.debug; orca.debug.debugFile.reconfigure(line_buffering=True)" \
    >"${data}/orca-customizations.py"
  orca --debug-file "${READER_LOG}" >"${FOLDER}/orca.errors.log" 2>&1 &
  READER_PID=$!
  holds_within "${OPEN_SECONDS}" has_spoken "Screen reader on."
}

# What Orca said so far, a phrase to a line, keys it echoes among them.
spoken() {
  sed -n "s/.*SPEECH OUTPUT: '\(.*\)' .*/\1/p" "${READER_LOG}"
}

# Whether Orca said just this phrase, after so many.
has_spoken() {
  spoken | tail -n "+$((${2:-0} + 1))" | grep -Fx -- "$1" >/dev/null
}

# Presses a key and checks that Orca then says a phrase.
expect_spoken() {
  local key="$1" phrase="$2" before
  before="$(spoken | wc -l)"
  xdotool key "${key}"
  expect "says \"${phrase}\" after ${key}" has_spoken "${phrase}" "${before}"
}

# Whether Orca said a phrase just so many times in all.
is_spoken_times() {
  [[ "$(spoken | grep -c -Fx -- "$1")" == "$2" ]]
}

try_reading() {
  start_probe "$1" reader
  check "says where the window starts" holds_within "${OPEN_SECONDS}" has_spoken "apple.txt, 2 KB."
  save_picture 1-open
  expect_spoken Down "banana.png, 40 KB."
  expect_spoken Down "quince.pdf, 9 MB."
  expect_spoken Tab "Save button."
  xdotool key space
  expect_line "pressed Save"
  expect_spoken Tab "Shared check box not checked."
  expect_spoken space "checked"
  expect_spoken Tab "Owner entry."
  expect_spoken F1 "saved quietly"
  expect_spoken F2 "disk full"
  save_picture 2-toast
  # Drawn again and again, a message is still said once.
  xdotool type --delay 100 "abc"
  sleep 1
  check "says a message of the status bar once" is_spoken_times "saved quietly" 1
  check "says a toast once" is_spoken_times "disk full" 1
  check "keeps the status bar's own text to itself" is_spoken_times "ready" 0
  check "has not ended" kill -0 "${PROBE_PID}"
}

main() {
  if (($# != 2)); then
    echo "usage: drive_reader.sh PROBE FOLDER" >&2
    exit "${USAGE_ERROR}"
  fi
  mkdir -p "${FOLDER}"
  trap clean_up EXIT
  # Orca keeps settings, and asks for them, in these places.
  HOME_FOLDER="$(mktemp -d)"
  export HOME="${HOME_FOLDER}" XDG_RUNTIME_DIR="${HOME_FOLDER}" GSETTINGS_BACKEND=memory
  start_bus
  openbox >/dev/null 2>&1 &
  MANAGER_PID=$!
  start_reader
  try_reading "$1"
  report
}

main "$@"
