#!/bin/bash
# usage: scripts/gate/run.sh <log-name> <command...>
#
# Runs one heavy job at a time on this machine. Every checkout and worktree shares Cargo's build files, and eight
# gigabytes hold one build. It waits for the machine-wide lock, runs the command under the storage guard, keeps its
# output in $SCION_GATE_HOME/logs/<log-name>.log and prints one line that begins with "gate:".
#
# Exits as the command does, or 75 when the disk was too full. Never pipe it: a pipe hides the exit status.
# `scripts/gate/setup.sh` prepares a machine for it, once.
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
[ $# -ge 2 ] || { sed -n '2p' "${BASH_SOURCE[0]}" | cut -c3-; exit 2; }
name=$1; shift
. "$here/env.sh"
dir=$SCION_GATE_HOME; log=$dir/logs/$name.log; mkdir -p "$dir/logs"
[ -x "$dir/bin/scion-guard" ] || { echo "no storage guard in $dir/bin: run scripts/gate/setup.sh once"; exit 2; }
if [ "${SCION_GATE_HELD:-}" != 1 ]; then
  export SCION_GATE_HELD=1
  if [ -x /usr/bin/lockf ]; then exec /usr/bin/lockf -k "$dir/cargo.lock" "$here/run.sh" "$name" "$@"; fi  # macOS
  if command -v flock >/dev/null; then exec flock "$dir/cargo.lock" "$here/run.sh" "$name" "$@"; fi        # Linux
  echo "neither lockf nor flock is here, so nothing would keep two builds apart"; exit 2
fi
# Two gigabytes for each job: a machine that swaps is slower than one that waits.
memory=$( { sysctl -n hw.memsize || awk '/MemTotal/{print $2 * 1024}' /proc/meminfo; } 2>/dev/null)
cores=$(getconf _NPROCESSORS_ONLN); jobs=$(( ${memory:-8589934592} / 2147483648 )); [ "$jobs" -gt "$cores" ] && jobs=$cores; [ "$jobs" -lt 1 ] && jobs=1
unset CARGO_TARGET_DIR RUSTC_WRAPPER
export CARGO_BUILD_JOBS=${SCION_GATE_JOBS:-$jobs} SCION_LOCAL_TARGET=1 CARGO_FORK_AUTO_UPDATE=0
export SCION_STORAGE_GUARDED=1 PATH="$here/bin:$PATH" SCION_STORAGE_MARK="$dir/logs/$name.storage"
start=$(date +%s); rm -f "$SCION_STORAGE_MARK"; . "$here/storage.sh"
/bin/bash -c 'export SCION_STORAGE_GUARD_PID=$$; exec "$@"' _ "$storage_guard" storage guard --log "$dir/logs/guard.jsonl" -- "$@" >"$log" 2>&1; code=$?
note=; storage_hit $code "$log" && { code=75; note=$(storage_note "$log"); echo "$note" >> "$log"; }
echo "gate: exit=$code secs=$(( $(date +%s) - start )) free=$(df -k "$HOME" | awk 'NR==2{printf "%d", $4 / 1048576}')GiB log=$log"
if [ -n "$note" ]; then echo "$note"; elif [ $code -ne 0 ]; then tail -40 "$log"; fi
exit $code
