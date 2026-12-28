#!/usr/bin/env bash
# Times the benchmarks of the commit checked out against those of an older
# one, on the same machine in the same run, and fails when a view draws much
# slower than it did. Both are built in release and draw each view one right
# after the other, so a busy machine slows both alike. A view is much slower
# only when both its best time and the median of its rounds say so: one is
# thrown off by a lucky round, the other by several unlucky ones.
#
# Usage: xvfb-run -a compare_benches.sh BASE
#
#   BASE  The commit to compare with (HEAD^).
#
# Needs a display and Mesa, as `make bench` does, and jq. MESA_EGL_VENDOR names Mesa's
# EGL where it is not in the usual place.
set -euo pipefail

# How often each view is timed in each build; odd, for a median.
readonly ROUNDS=5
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

# Adds the timings of one benchmark in a build to a file, as
# "side<tab>round<tab>view<tab>milliseconds".
time_bench() {
  local side="$1" round="$2" bench="$3"
  "${WORK_DIR}/${side}-benches" --ignored --nocapture --exact --test-threads=1 "${bench}" \
    | sed -nE "s/.*bench (.+): mean ([0-9.]+) ms.*/${side}\t${round}\t\1\t\2/p" \
    >>"${WORK_DIR}/times.tsv"
}

# Times every benchmark in both builds, which take turns at going first.
time_all() {
  local round bench side sides benches
  benches="$("${WORK_DIR}/now-benches" --ignored --list bench_ | sed -n 's/: test$//p')"
  for ((round = 1; round <= ROUNDS; round++)); do
    log "round ${round} of ${ROUNDS}"
    sides=(base now)
    ((round % 2)) || sides=(now base)
    for bench in ${benches}; do
      for side in "${sides[@]}"; do
        time_bench "${side}" "${round}" "${bench}"
      done
    done
  done
}

# Prints each view's best time in both builds and how many times slower its
# median round is; fails if a view got much slower, or if nothing was timed.
compare() {
  awk -F '\t' -v times="${SLOWER_TIMES}" -v ms="${SLOWER_MS}" '
    !(($1, $3) in best) || $4 < best[$1, $3] { best[$1, $3] = $4 }
    $1 == "now" && !($3 in seen) { seen[$3]; order[++count] = $3 }
    { time[$1, $2, $3] = $4; if ($2 > rounds) rounds = $2 }

    # The middle one of how many times slower each round of a view was.
    function median_of(name,    i, j, n, ratio, ratios) {
      for (i = 1; i <= rounds; i++) {
        if (!(("base", i, name) in time) || !(("now", i, name) in time)) continue
        ratio = time["now", i, name] / time["base", i, name]
        for (j = n++; j > 0 && ratios[j] > ratio; j--) ratios[j + 1] = ratios[j]
        ratios[j + 1] = ratio
      }
      return ratios[int((n + 1) / 2)]
    }

    END {
      for (i = 1; i <= count; i++) {
        name = order[i]
        now = best["now", name]
        if (!(("base", name) in best)) { printf "new   %-24s %8.2f ms\n", name, now; continue }
        was = best["base", name]
        median = median_of(name)
        slow = now > was * times && now - was > ms && median > times
        printf "%-5s %-24s %8.2f ms, was %.2f (median round %.2f times)\n", \
          slow ? "SLOW" : "ok", name, now, was, median
        failed += slow
      }
      if (count == 0) print "nothing was timed"
      exit (failed > 0 || count == 0)
    }' "$1"
}

main() {
  if (($# != 1)); then
    log "usage: xvfb-run -a compare_benches.sh BASE"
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
  time_all
  compare "${WORK_DIR}/times.tsv"
}

main "$@"
