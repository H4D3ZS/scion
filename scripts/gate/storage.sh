# Sourced by run.sh and full-gate.sh, after env.sh. The guard refuses builds when the disk is nearly full, and a refusal
# inside a suite used to end the session with 143 and read as a failed test. It is exit 75 now.
#
#   storage_hit <exit status> [log]    whether the disk, not the code, ended the last command
#   storage_note [log]                 says so, with the figures and what to remove, cheapest first
storage_guard=$SCION_GATE_HOME/bin/scion-guard
storage_said(){ { [ -s "${SCION_STORAGE_MARK:-}" ] && cat "$SCION_STORAGE_MARK"; [ -f "${1:-}" ] && grep -a '^scion storage guard: \(refused\|ended\)' "$1"; } | tail -1; }
storage_hit(){ [ -s "${SCION_STORAGE_MARK:-}" ] || { [ "$1" = 75 ] && { [ -z "${2:-}" ] || [ -n "$(storage_said "$2")" ]; }; }; }
storage_note(){
  local now=$("$storage_guard" storage guard --json 2>/dev/null) T=$HOME/.cargo/targets
  gib(){ printf '%s' "$now" | sed -n "s/.*\"$1\": \([0-9]*\).*/\1/p" | awk -v by="$2" '{printf "%.1f", $1 * by / 1073741824}'; }
  size(){ du -scm "$@" 2>/dev/null | awk 'END{printf "%.1f", $1 / 1024}'; }
  cat <<NOTE
=== STORAGE EXHAUSTED (exit 75). The disk ended this run: it says nothing about the tests or the code.
===   the guard said:  $(storage_said "${1:-}" | sed 's/^scion storage guard: //')
===   free now $(gib free_before 1) GiB. No build starts below $(gib reserve_bytes 1.5) GiB, and a running one is ended below $(gib reserve_bytes 1) GiB.
===   Remove these while nothing is building, cheapest first, then run it again:
===   1. $(size "$T"/*/debug/incremental) GiB of incremental caches. No result depends on them.
===        rm -rf ~/.cargo/targets/*/debug/incremental
===   2. $(size "$T"/scion-verify-harness-*) GiB of \`scion verify\` harnesses, made again when needed.
===        rm -rf ~/.cargo/targets/scion-verify-harness-*
===   3. Build units of earlier sources. Safe, but a later build may have to compile them again.
===        $storage_guard storage clean --build
===   All three, with the lock held:  scripts/gate/reclaim.sh
NOTE
}
