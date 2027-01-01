#!/bin/bash
# usage: scripts/gate/detached.sh <name> <command...>
#
# Runs a long command detached from the terminal that started it, so that closing that terminal, or the program behind
# it, does not end the command. Its output is in $SCION_GATE_HOME/logs/<name>.out, its pid in <name>.pid from the moment it starts, and its exit
# status in <name>.done, written when it has ended: as long as that file is missing the command has not finished.
#
# A pid that no longer runs while <name>.done is missing means the job was killed rather than finished, which is the one
# state a waiting job cannot report for itself.
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); . "$here/env.sh"
[ $# -ge 2 ] || { sed -n '2p' "${BASH_SOURCE[0]}" | cut -c3-; exit 2; }
name=$1; shift; at=$SCION_GATE_HOME/logs/$name; mkdir -p "$SCION_GATE_HOME/logs"
# The pid file belongs in this check too: one left behind by a job that was killed would otherwise make a start that
# failed look like a start that worked.
for file in "$at.out" "$at.done" "$at.pid"; do [ -e "$file" ] && { echo "$file exists: use a new name"; exit 2; }; done
awake=; [ -x /usr/bin/caffeinate ] && awake="/usr/bin/caffeinate -i -s"
# The inner shell writes its own pid before it runs anything. A job that is gone with no <name>.done leaves that pid
# behind, which is how a waiting job that vanished can be told from one that is still waiting: on 1 January a queued job
# disappeared with no process, no end mark and an empty output file when the program that had started it stopped, while
# every other waiting job survived. setsid detaches the job from its terminal, so a terminal closing cannot reach it,
# but nothing here can stop something that kills a whole tree of processes deliberately.
perl -MPOSIX -e 'fork and exit; POSIX::setsid(); open STDIN, "<", "/dev/null"; open STDOUT, ">", shift; open STDERR, ">&", \*STDOUT; exec @ARGV' \
  "$at.out" /bin/bash -c 'at=$1; shift; echo $$ > "$at.pid"; began=$(date +%s); "$@"; code=$?; echo "exit=$code secs=$(( $(date +%s) - began ))" > "$at.done"' _ "$at" $awake "$@"

# Do not report a job as started that is already gone. Ten seconds, not one: under a full queue a fork can wait, and a
# message that says nothing started would have somebody queue the same job a second time.
for _ in $(seq 1 100); do [ -s "$at.pid" ] && break; sleep 0.1; done
if [ ! -s "$at.pid" ]; then
  echo "no pid after ten seconds. It may still be starting: look for $at.pid and $at.done before starting it again" >&2
  exit 1
fi
echo "started: pid $(cat "$at.pid"), output $at.out, and $at.done when it has ended"
