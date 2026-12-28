#!/usr/bin/env bash
# Tries misty's window probe on Linux desktops, each in a container with a
# virtual display, all at once: a script presses, types, and clicks at a real
# window and checks what it says it heard. Pictures and output go to
# target/window-probe.
#
# Usage: test_windows.sh [x11|sway|kde|gnome|orca]...
#
# Tries every one when none is named; orca is the screen reader, on X11. STORM_SEED repeats the random part
# of a run that printed it. Needs Docker, and the network the first time, for
# the image. The probe is built here and runs on the image's Debian, so this
# system's C library must be no newer than that one's.
set -euo pipefail

readonly DESKTOPS=(x11 sway kde gnome orca)
readonly IMAGE=misty-window-probe
readonly OUTPUT=target/window-probe
readonly PROBES=target/debug/examples
readonly SCREEN="-screen 0 1024x768x24"
# How long one desktop may take, in seconds.
readonly RUN_SECONDS=240
readonly USAGE_ERROR=2

RUN="misty-window-probe-$$"

# Prints a line prefixed with the script's purpose, to stderr.
log() {
  echo "windows: $*" >&2
}

clean_up() {
  local desktop
  for desktop in "${DESKTOPS[@]}"; do
    docker rm --force "${RUN}-${desktop}" >/dev/null 2>&1 || true
  done
}

check_args() {
  local desktop
  for desktop in "$@"; do
    if [[ " ${DESKTOPS[*]} " != *" ${desktop} "* ]]; then
      log "usage: test_windows.sh [x11|sway|kde|gnome|orca]..."
      exit "${USAGE_ERROR}"
    fi
  done
}

# Runs one desktop's driver. Its files are copied in and out, as Docker may
# not see the folder this is in.
try_desktop() {
  local desktop="$1" container="${RUN}-$1" probe status=0
  local driver=(./drive_wayland.sh ./window_probe /tmp/out "${desktop}")
  case "${desktop}" in
    x11) driver=(./drive_x11.sh ./window_probe /tmp/out) ;;
    orca) driver=(./drive_reader.sh ./window_probe_reader /tmp/out) ;;
  esac
  rm -rf "${OUTPUT:?}/${desktop}"
  mkdir -p "${OUTPUT}/${desktop}"
  docker create --name "${container}" --network none --memory 6g \
    --env HOME=/tmp --env LIBGL_ALWAYS_SOFTWARE=1 --env RUST_BACKTRACE=1 \
    --env "STORM_SEED=${STORM_SEED:-}" "${IMAGE}" \
    timeout "${RUN_SECONDS}" xvfb-run -a -s "${SCREEN}" "${driver[@]}" >/dev/null
  docker cp --quiet tests/window_probe/. "${container}:/probe"
  for probe in window_probe window_probe_peer window_probe_reader; do
    docker cp --quiet "${PROBES}/${probe}" "${container}:/probe/${probe}"
  done
  docker start --attach "${container}" >"${OUTPUT}/${desktop}.txt" 2>&1 || status=$?
  docker cp --quiet "${container}:/tmp/out/." "${OUTPUT}/${desktop}" || true
  return "${status}"
}

# Says how a desktop went, and what it said where it failed.
report() {
  local desktop="$1" status="$2" output="${OUTPUT}/$1.txt"
  if ((status == 0)); then
    log "${desktop}: all well, $(grep -c '^ok' "${output}") checks"
    return
  fi
  log "${desktop}: failed (${status}); see ${output} and ${OUTPUT}/${desktop}"
  # A run cut short has no failed check, but its last lines say where.
  grep -E '^FAIL|STORM_SEED' "${output}" >&2 || tail -n 10 "${output}" >&2
}

main() {
  local desktop status failed=0
  local -A runs=()
  check_args "$@"
  (($# > 0)) || set -- "${DESKTOPS[@]}"
  cargo build --all-features --example window_probe --example window_probe_peer \
    --example window_probe_reader
  docker build --quiet --tag "${IMAGE}" --file tests/window_probe/Containerfile \
    tests/window_probe >/dev/null
  mkdir -p "${OUTPUT}"
  trap clean_up EXIT
  for desktop in "$@"; do
    try_desktop "${desktop}" &
    runs["${desktop}"]=$!
  done
  for desktop in "$@"; do
    status=0
    wait "${runs[${desktop}]}" || status=$?
    ((status == 0)) || failed=1
    report "${desktop}" "${status}"
  done
  return "${failed}"
}

main "$@"
