#!/bin/bash
# usage: scripts/gate/run.sh <log-name> <command...>
#
# Runs one heavy job at a time on this machine. Every checkout and worktree shares Cargo's build files, and eight
# gigabytes hold one build. It waits for the machine-wide lock, runs the command under the storage guard, keeps its
# output in $SCION_GATE_HOME/logs/<log-name>.log and prints one line that begins with "gate:".
#
# Exits as the command does, 75 when the disk was too full, or 124 when the job did nothing for ten minutes (idle.py): then it waits
# for somebody, and all the others for it. SCION_GATE_IDLE takes other seconds. Never pipe it: a pipe hides the exit status.
# When it leaves less than 25 GiB free, or the number in SCION_GATE_ROOM, it runs reclaim.sh for the next one.
# One job can be reserved to go next: `echo <a name or its beginning> > $SCION_GATE_HOME/reserved`. Every other waiter then gives
# the lock back until that one has had it, and the reservation lapses after fifteen minutes.
# `scripts/gate/setup.sh` prepares a machine for it, once.
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
[ $# -ge 2 ] || { sed -n '2p' "${BASH_SOURCE[0]}" | cut -c3-; exit 2; }
name=$1; shift
. "$here/env.sh"
dir=$SCION_GATE_HOME; log=$dir/logs/$name.log; mkdir -p "$dir/logs"
[ -x "$dir/bin/scion-guard" ] || { echo "no storage guard in $dir/bin: run scripts/gate/setup.sh once"; exit 2; }

# A job that cannot start should say so in its first second and not after an hour in the queue. A workstream lost its
# slot on 2 January to a script without its execute bit: the job took the lock, exited 127 a second later, and the only
# sign was a log of one line. Checked here, before a ticket is drawn. An interpreter named first is followed to its
# script, because `bash something.sh` is how most of these jobs are written.
starts=$1; read_only=
case $starts in
  # An interpreter reads its script, so the script needs no execute bit — only to be there and readable. An option
  # after it, as in `bash -c '...'`, means there is no script to look for and the interpreter itself is the command;
  # the selftest caught that this check refused every `bash -c` job before it was ever deployed.
  bash|sh|zsh|python3|python|perl|ruby|node)
    case ${2:-} in
      -*|'') ;;
      *) starts=$2; read_only=1 ;;
    esac ;;
esac
case $starts in
  */*|.*)
    # Say which of the two it is. The first version named both and left the reader to find out, which a workstream
    # asked about within the hour: "is not there, or has no execute bit" costs a look that the script already took.
    [ -e "$starts" ] || { echo "cannot start: $starts is not there"; exit 2; }
    if [ -n "$read_only" ]; then
      [ -r "$starts" ] || { echo "cannot start: $starts cannot be read"; exit 2; }
    else
      [ -x "$starts" ] || { echo "cannot start: $starts has no execute bit: chmod +x it, or run it with bash"; exit 2; }
    fi ;;
  *) command -v "$starts" >/dev/null || { echo "cannot start: $starts is not a command on this machine"; exit 2; } ;;
esac
gave_way=99
if [ "${SCION_GATE_HELD:-}" != 1 ]; then
  if [ -x /usr/bin/lockf ]; then lock=(/usr/bin/lockf -k -s -t 10)  # macOS
  elif command -v flock >/dev/null; then lock=(flock -w 10)         # Linux
  else echo "neither lockf nor flock is here, so nothing would keep two builds apart"; exit 2; fi
  # macOS keeps the order of those who wait, and still never woke one that waited for an hour while others ran. So each draws
  # a ticket that sorts by its arrival, asks again every ten seconds, and gives the lock back while an older one waits.
  mkdir -p "$dir/queue"
  export SCION_GATE_HELD=1 SCION_GATE_TICKET=$dir/queue/$(date +%s).$(printf %07d $$)
  : > "$SCION_GATE_TICKET"; trap 'rm -f "$SCION_GATE_TICKET"' EXIT
  child=; trap '[ -z "$child" ] || python3 "$here/idle.py" --end $child; exit 143' TERM INT HUP  # Who stops this stops the job.
  while :; do
    # Say so on every attempt. A ticket nobody has touched for a minute is one that is not asking, and the scan below
    # steps over it: that is what keeps an older job which is alive but silent from holding up everybody behind it.
    touch "$SCION_GATE_TICKET"
    "${lock[@]}" "$dir/cargo.lock" "$here/run.sh" "$name" "$@" & child=$!
    wait $child; code=$?; child=
    [ -e "$SCION_GATE_TICKET" ] || exit $code  # Its turn had come.
    [ $code = $gave_way ] && /bin/sleep 1
  done
fi
if [ -n "${SCION_GATE_TICKET:-}" ]; then
  waits(){ [ -e "$1" ] && kill -0 "$((10#${1##*.}))" 2>/dev/null; }  # Its caller has not gone.
  waits "$SCION_GATE_TICKET" || exit $gave_way
  # One job may be reserved to go next: every other waiter gives the lock back until that one has had it. The file holds a job's
  # name or the beginning of one (`echo so3- > $SCION_GATE_HOME/reserved`), and it lapses after fifteen minutes, so a job that
  # never comes cannot starve the machine. With the order below holding on its own the reservation is a tool for the coordinator
  # to put one job in front, not a cure for a queue that had become a lottery.
  reserved=
  if [ -s "$dir/reserved" ] && [ -n "$(find "$dir/reserved" -mmin -15 2>/dev/null)" ]; then
    case $name in "$(cat "$dir/reserved" 2>/dev/null)"*) reserved=1; SCION_GATE_FIRST=1;; *) exit $gave_way;; esac
  fi
  # Arrival decides, and nothing else: the names sort by the second they were drawn. An older ticket is waited for when its
  # caller is alive AND it has asked within the minute. One that is alive but silent is stepped over rather than waited for --
  # a job can hold its ticket while it does something else, and before this it could stop the whole machine by doing so.
  # SCION_GATE_FIRST stays as what is set by hand; what is gone is a job calling ITSELF first after ten minutes, which made
  # every job in a deep queue first and told none of them apart (one job waited over an hour behind it, another an hour fifty).
  for older in "$dir"/queue/*; do
    [ "$older" = "$SCION_GATE_TICKET" ] && break
    waits "$older" || { rm -f "$older"; continue; }
    [ -n "$(find "$older" -mmin -1 2>/dev/null)" ] || continue  # Alive, and not asking.
    [ "${SCION_GATE_FIRST:-}" = 1 ] || exit $gave_way
  done
  [ -n "$reserved" ] && rm -f "$dir/reserved"  # It has the lock; the reservation is spent.
  rm -f "$SCION_GATE_TICKET"; unset SCION_GATE_TICKET SCION_GATE_FIRST
fi
# Two gigabytes for each job: a machine that swaps is slower than one that waits.
memory=$( { sysctl -n hw.memsize || awk '/MemTotal/{print $2 * 1024}' /proc/meminfo; } 2>/dev/null)
cores=$(getconf _NPROCESSORS_ONLN); jobs=$(( ${memory:-8589934592} / 2147483648 )); [ "$jobs" -gt "$cores" ] && jobs=$cores; [ "$jobs" -lt 1 ] && jobs=1
unset CARGO_TARGET_DIR RUSTC_WRAPPER
export CARGO_BUILD_JOBS=${SCION_GATE_JOBS:-$jobs} SCION_LOCAL_TARGET=1 CARGO_FORK_AUTO_UPDATE=0
export SCION_STORAGE_GUARDED=1 PATH="$here/bin:$PATH" SCION_STORAGE_MARK="$dir/logs/$name.storage"
start=$(date +%s); rm -f "$SCION_STORAGE_MARK"; . "$here/storage.sh"
idle=$dir/logs/$name.idle; rm -f "$idle"
/bin/bash -c 'export SCION_STORAGE_GUARD_PID=$$; exec "$@"' _ "$storage_guard" storage guard --log "$dir/logs/guard.jsonl" -- "$@" >"$log" 2>&1 & job=$!
trap 'python3 "$here/idle.py" --end $job; exit 143' TERM INT HUP
python3 "$here/idle.py" $job "${SCION_GATE_IDLE:-600}" "$idle" >>"$log" 2>&1 & watch=$!
wait $job; code=$?
[ -e "$idle" ] && { wait $watch; rm -f "$idle"; code=124; }
kill $watch 2>/dev/null; trap - TERM INT HUP
note=; storage_hit $code "$log" && { code=75; note=$(storage_note "$log"); echo "$note" >> "$log"; }
echo "gate: exit=$code secs=$(( $(date +%s) - start )) free=$(df -k "$HOME" | awk 'NR==2{printf "%d", $4 / 1048576}')GiB log=$log"
if [ -n "$note" ]; then echo "$note"; elif [ $code -ne 0 ]; then tail -40 "$log"; fi
# The next one shall not find a full disk: an hour of a few checkouts writes some twenty gigabytes. The lock is still held.
[ "$(df -k "$HOME" | awk 'NR==2{printf "%d", $4 / 1048576}')" -lt "${SCION_GATE_ROOM:-25}" ] && "$here/reclaim.sh" --locked 60
exit $code
