#!/bin/bash
# usage: scripts/gate/queue.sh [name...]
#
# Says, for every job waiting for the build lock — or for the names given — whether it still has a process, whether it
# has a pid and an end mark, and which one holds the lock. A waiting job cannot report for itself that it was killed:
# on 1 January a queued job disappeared when the program that had started it stopped, with no process, no end mark
# and an empty output file, and nobody noticed until its owner went looking.
#
#   waiting   a process is there and no end mark: it is in the queue or running
#   holding   it has the lock
#   finished  an end mark is there
#   LOST      no process, no end mark: it was killed, or it was never started
#
# The state comes from whether a process is there, never from the pid file: a job started before the pid file existed
# shows `-` in that column and is not in trouble.
#
# Reads only. Prints nothing to the logs and touches no job.
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); . "$here/env.sh"
logs=$SCION_GATE_HOME/logs

# Every `run.sh <name>` in the process tree, and the one whose parent is a lockf, which is the holder: `run.sh`
# re-invokes itself under `lockf` once it has the lock, and every other one is a waiter whose lockf times out.
tree=$(ps -eo pid,ppid,command)
live=$(printf '%s\n' "$tree" | grep -oE '/run\.sh [a-z0-9][a-z0-9-]*' | awk '{print $2}' | sort -u)
holder=$(printf '%s\n' "$tree" | awk '
  { cmd = ""; for (i = 3; i <= NF; i++) cmd = cmd $i " " }
  cmd ~ /lockf/ { lf[$1] = 1; next }
  { line[$1] = $2 "\t" cmd }
  END { for (p in line) { split(line[p], f, "\t")
          if (f[1] in lf && f[2] ~ /\/run\.sh /) { sub(/.*\/run\.sh /, "", f[2]); split(f[2], g, " "); print g[1] } } }')

names=${*:-}
[ -n "$names" ] || names=$live
[ -n "$names" ] || { echo "no job is waiting for the lock"; exit 0; }

printf '%-20s %-9s %-4s %-4s %s\n' JOB STATE PID LOG SINCE
for name in $names; do
  process=no; printf '%s\n' "$live" | grep -qx "$name" && process=yes
  ended=no; for mark in "$logs/$name.done" "$logs/$name-run.done" "$logs/$name-out.done"; do [ -f "$mark" ] && ended=yes; done
  pid=-; [ -s "$logs/$name.pid" ] && pid=$(cat "$logs/$name.pid")
  log=no; [ -f "$logs/$name.log" ] && log=yes
  since=-; [ -f "$logs/$name.log" ] && since=$(date -r "$logs/$name.log" '+%H:%M' 2>/dev/null || echo -)
  state=LOST
  [ "$ended" = yes ] && state=finished
  [ "$process" = yes ] && [ "$ended" = no ] && state=waiting
  [ "$name" = "$holder" ] && state=holding
  printf '%-20s %-9s %-4s %-4s %s\n' "$name" "$state" "$pid" "$log" "$since"
done
