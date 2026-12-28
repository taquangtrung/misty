#!/usr/bin/env bash
# Times the benchmarks of the commit checked out against those of an older
# one, on the same machine in the same run, and fails when a view draws much
# slower than it did. Both are built in release and take turns, and the best
# of each one's rounds counts, so a busy machine slows neither for good.
#
# Usage: compare_benches.sh BASE
#
#   BASE  The commit to compare with (HEAD^).
#
# Needs xvfb-run and Mesa, as `make bench` does. MESA_EGL_VENDOR names Mesa's
# EGL where it is not in the usual place.
set -euo pipefail

# How often each build is timed.
readonly ROUNDS=3
# How many times slower a view may get, and by how many milliseconds a frame
# at least, before it is more than noise.
readonly SLOWER_TIMES=1.5
readonly SLOWER_MS=0.3
readonly USAGE_ERROR=2

export __EGL_VENDOR_LIBRARY_FILENAMES="${MESA_EGL_VENDOR:-/usr/share/glvnd/egl_vendor.d/50_mesa.json}"
export LIBGL_ALWAYS_SOFTWARE=1
export WGPU_BACKEND=gl

WORK_DIR=""

# Prints a line prefixed with the script's purpose, to stderr.
log() {
  echo "benches: $*" >&2
}

# Takes the older checkout away again.
clean_up() {
  git worktree remove --force "${WORK_DIR}/base" >/dev/null 2>&1 || true
  rm -rf "${WORK_DIR}"
}

# Builds the benchmarks of the checkout in a folder and copies them to a file.
build() {
  local folder="$1" copy="$2" binary
  # Cargo takes the two checkouts for one, and would keep the other's build.
  (cd "${folder}" && cargo clean --quiet --release -p misty)
  binary="$(cd "${folder}" && cargo test --release --all-features --lib --no-run \
    --message-format json \
    | jq -r 'select(.executable != null and .target.name == "misty") | .executable')"
  cp "${binary}" "${copy}"
}

# Adds one round of a build's timings to a file, as "name<tab>milliseconds".
time_round() {
  local binary="$1" results="$2"
  xvfb-run -a "${binary}" --ignored --nocapture --test-threads=1 bench_ \
    | sed -nE 's/.*bench (.+): mean ([0-9.]+) ms.*/\1\t\2/p' >>"${results}"
}

# Prints each view's best time in both files; fails if one got much slower,
# or if nothing was timed.
compare() {
  awk -F '\t' -v times="${SLOWER_TIMES}" -v ms="${SLOWER_MS}" '
    NR == FNR { if (!($1 in base) || $2 < base[$1]) base[$1] = $2; next }
    { if (!($1 in now)) order[++count] = $1 }
    !($1 in now) || $2 < now[$1] { now[$1] = $2 }
    END {
      for (i = 1; i <= count; i++) {
        name = order[i]
        if (!(name in base)) { printf "new   %-34s %8.2f ms\n", name, now[name]; continue }
        slow = now[name] > base[name] * times && now[name] - base[name] > ms
        printf "%-5s %-34s %8.2f ms, was %.2f\n", slow ? "SLOW" : "ok", name, now[name], base[name]
        failed += slow
      }
      if (count == 0) print "nothing was timed"
      exit (failed > 0 || count == 0)
    }' "$1" "$2"
}

main() {
  if (($# != 1)); then
    log "usage: compare_benches.sh BASE"
    exit "${USAGE_ERROR}"
  fi
  WORK_DIR="$(mktemp -d)"
  trap clean_up EXIT
  # Both checkouts build into one folder, so what misty depends on is built
  # once.
  export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-${PWD}/target}"
  git worktree add --detach "${WORK_DIR}/base" "$1" >/dev/null
  log "building"
  build "${WORK_DIR}/base" "${WORK_DIR}/base-benches"
  build . "${WORK_DIR}/now-benches"
  if cmp -s "${WORK_DIR}/base-benches" "${WORK_DIR}/now-benches"; then
    log "both builds are the same"
  fi
  local round
  for ((round = 1; round <= ROUNDS; round++)); do
    log "round ${round} of ${ROUNDS}"
    time_round "${WORK_DIR}/base-benches" "${WORK_DIR}/base.tsv"
    time_round "${WORK_DIR}/now-benches" "${WORK_DIR}/now.tsv"
  done
  compare "${WORK_DIR}/base.tsv" "${WORK_DIR}/now.tsv"
}

main "$@"
