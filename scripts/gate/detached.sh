#!/bin/bash
# usage: scripts/gate/detached.sh <name> <command...>
#
# Runs a long command in a session of its own, so that closing the terminal, or the program that started it, does not end
# it. Its output is in $SCION_GATE_HOME/logs/<name>.out, its pid in <name>.pid from the moment it starts, and its exit
# status in <name>.done, written when it has ended: as long as that file is missing the command has not finished.
#
# A pid that no longer runs while <name>.done is missing means the job was killed rather than finished, which is the one
# state a waiting job cannot report for itself.
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); . "$here/env.sh"
[ $# -ge 2 ] || { sed -n '2p' "${BASH_SOURCE[0]}" | cut -c3-; exit 2; }
name=$1; shift; at=$SCION_GATE_HOME/logs/$name; mkdir -p "$SCION_GATE_HOME/logs"
for file in "$at.out" "$at.done"; do [ -e "$file" ] && { echo "$file exists: use a new name"; exit 2; }; done
awake=; [ -x /usr/bin/caffeinate ] && awake="/usr/bin/caffeinate -i -s"
# The inner shell writes its own pid before it runs anything. A job that is gone with no <name>.done leaves that pid
# behind, which is how a waiting job that vanished can be told from one that is still waiting: a workstream reported on
# 2 January that a job of theirs disappeared with no process, no end mark and an empty output file when their session
# ended, while every other waiting job survived. setsid puts the job in a session of its own, so a terminal closing
# cannot reach it, but nothing here can stop something that kills a whole tree of processes deliberately.
perl -MPOSIX -e 'fork and exit; POSIX::setsid(); open STDIN, "<", "/dev/null"; open STDOUT, ">", shift; open STDERR, ">&", \*STDOUT; exec @ARGV' \
  "$at.out" /bin/bash -c 'at=$1; shift; echo $$ > "$at.pid"; began=$(date +%s); "$@"; code=$?; echo "exit=$code secs=$(( $(date +%s) - began ))" > "$at.done"' _ "$at" $awake "$@"

# Do not report a job as started that is already gone. Half a second is enough for the fork, the setsid and the pid.
for _ in 1 2 3 4 5 6 7 8 9 10; do [ -s "$at.pid" ] && break; sleep 0.1; done
if [ ! -s "$at.pid" ]; then
  echo "started nothing: no pid after a second, and no $at.done. Look at $at.out" >&2
  exit 1
fi
echo "started: pid $(cat "$at.pid"), output $at.out, and $at.done when it has ended"
