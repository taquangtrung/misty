#!/usr/bin/env bash
# Runs an app of the cargo workspace it is called in, then rebuilds and
# restarts it whenever a source file of the app or of a crate built from a
# local checkout (misty itself, say) changes. A failed build leaves the
# running window up; closing the window ends the watch. A restarted app opens
# where its window was, and leaves the keyboard to the window the user is in.
#
# Usage: watch.sh [--no-restart] PACKAGE [CARGO_FLAG...] [-- BUILD_FLAG...]
#
#   --no-restart  Only rebuild, for an app that loads its new build itself or
#                 holds what a restart would lose.
#   CARGO_FLAG    Given to every cargo command (--config FILE).
#   BUILD_FLAG    Given to the build alone (--features NAME).
#
# Without inotifywait (inotify-tools) or jq it runs the app once.
set -euo pipefail

# Paths whose changes never call for a rebuild.
readonly IGNORED='/(target|\.git|testdata|docs|node_modules)/|~$|\.sw.$|/\.#'
# How long a burst of saves is waited out before rebuilding, in whole
# seconds, as inotifywait takes them.
readonly SETTLE_SECONDS=1
readonly USAGE_ERROR=2

APP_PID=""
WATCH_PID=""
PACKAGE=""
RESTART_FILE=""
RESTARTS=true
CARGO_FLAGS=()
BUILD_FLAGS=()

# Prints a line prefixed with the script's purpose, to stderr.
log() {
  echo "dev: $*" >&2
}

# Reads the command line into the globals above.
parse_args() {
  if [[ "${1:-}" == "--no-restart" ]]; then
    RESTARTS=false
    shift
  fi
  if [[ -z "${1:-}" || "$1" == -* ]]; then
    log "usage: watch.sh [--no-restart] PACKAGE [CARGO_FLAG...] [-- BUILD_FLAG...]"
    exit "${USAGE_ERROR}"
  fi
  PACKAGE="$1"
  shift
  while (($# > 0)); do
    if [[ "$1" == "--" ]]; then
      shift
      BUILD_FLAGS=("$@")
      return
    fi
    CARGO_FLAGS+=("$1")
    shift
  done
}

# Whether what watching needs is installed, saying what is not.
can_watch() {
  local tool
  for tool in inotifywait jq; do
    if ! command -v "${tool}" >/dev/null 2>&1; then
      log "${tool} not found; running ${PACKAGE} without watching"
      return 1
    fi
  done
}

# Stops the app and the watcher, if running, and forgets the window's place.
stop_all() {
  local pid
  for pid in "${APP_PID}" "${WATCH_PID}"; do
    if [[ -n "${pid}" ]]; then
      kill "${pid}" 2>/dev/null || true
      wait "${pid}" 2>/dev/null || true
    fi
  done
  rm -f "${RESTART_FILE}"
}

# Prints the folders of every package built from a path: the workspace's
# own and the local checkouts the cargo flags patch in.
source_dirs() {
  cargo "${CARGO_FLAGS[@]}" metadata --format-version 1 \
    | jq -r '.packages[] | select(.source == null) | .manifest_path' \
    | xargs -n 1 dirname \
    | sort -u
}

# Prints where cargo puts the app's debug binary: its default one, else its
# first.
binary_path() {
  cargo "${CARGO_FLAGS[@]}" metadata --format-version 1 --no-deps \
    | jq -er --arg package "${PACKAGE}" '
        .target_directory as $target
        | .packages[] | select(.name == $package)
        | .default_run // (first(.targets[] | select(.kind | index("bin"))).name)
        | "\($target)/debug/\(.)"'
}

# Builds the app; whether it built.
build() {
  cargo "${CARGO_FLAGS[@]}" build -p "${PACKAGE}" "${BUILD_FLAGS[@]}"
}

# Puts the build just made to use: starts the app, in place of the running
# one unless that is to be left alone. The app keeps
# its window's place in the restart file, for the next one to open there.
run_build() {
  local binary="$1"
  if [[ -n "${APP_PID}" ]]; then
    if [[ "${RESTARTS}" == false ]]; then
      log "built; reload the running app to use it"
      return
    fi
    kill "${APP_PID}" 2>/dev/null || true
    wait "${APP_PID}" 2>/dev/null || true
  fi
  MISTY_RESTART_FILE="${RESTART_FILE}" "${binary}" &
  APP_PID=$!
}

main() {
  parse_args "$@"
  if ! can_watch; then
    # The `+` forms keep an empty list from being an error in macOS's bash 3.
    exec cargo ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"} run -p "${PACKAGE}" \
      ${BUILD_FLAGS[@]+"${BUILD_FLAGS[@]}"}
  fi
  local binary
  if ! binary="$(binary_path)"; then
    log "no package ${PACKAGE} with a binary in this workspace"
    exit "${USAGE_ERROR}"
  fi
  local -a dirs
  mapfile -t dirs < <(source_dirs)
  RESTART_FILE="$(mktemp)"
  trap stop_all EXIT
  trap 'exit 130' INT
  trap 'exit 143' TERM
  log "watching ${#dirs[@]} folders; close the window or press Ctrl+C to stop"
  if build; then
    run_build "${binary}"
  fi
  local finished status
  while true; do
    inotifywait -qq -r -e close_write,create,delete,move --exclude "${IGNORED}" "${dirs[@]}" &
    WATCH_PID=$!
    finished=""
    status=0
    wait -n -p finished "${WATCH_PID}" ${APP_PID:+"${APP_PID}"} || status=$?
    if [[ "${finished}" == "${APP_PID}" ]]; then
      APP_PID=""
      if ((status == 0)); then
        log "the window closed"
        exit 0
      fi
      log "the app exited with ${status}; waiting for a change"
      status=0
      wait "${WATCH_PID}" || status=$?
      finished="${WATCH_PID}"
    fi
    if [[ "${finished}" == "${WATCH_PID}" ]] && ((status != 0)); then
      log "watching the sources failed with ${status}"
      exit "${status}"
    fi
    WATCH_PID=""
    # Waits out the rest of the burst of saves.
    while inotifywait -qq -r -t "${SETTLE_SECONDS}" -e close_write,create,delete,move \
      --exclude "${IGNORED}" "${dirs[@]}"; do
      :
    done
    log "rebuilding"
    if build; then
      run_build "${binary}"
    else
      log "the build failed; any running app is kept"
    fi
  done
}

main "$@"
