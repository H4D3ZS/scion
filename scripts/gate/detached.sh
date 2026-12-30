#!/bin/bash
# usage: scripts/gate/detached.sh <name> <command...>
#
# Runs a long command in a session of its own, so that closing the terminal, or the program that started it, does not end
# it. Its output is in $SCION_GATE_HOME/logs/<name>.out and its exit status in <name>.done, written when it has ended:
# as long as that file is missing the command has not finished.
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); . "$here/env.sh"
[ $# -ge 2 ] || { sed -n '2p' "${BASH_SOURCE[0]}" | cut -c3-; exit 2; }
name=$1; shift; at=$SCION_GATE_HOME/logs/$name; mkdir -p "$SCION_GATE_HOME/logs"
for file in "$at.out" "$at.done"; do [ -e "$file" ] && { echo "$file exists: use a new name"; exit 2; }; done
awake=; [ -x /usr/bin/caffeinate ] && awake="/usr/bin/caffeinate -i -s"
perl -MPOSIX -e 'fork and exit; POSIX::setsid(); open STDIN, "<", "/dev/null"; open STDOUT, ">", shift; open STDERR, ">&", \*STDOUT; exec @ARGV' \
  "$at.out" /bin/bash -c 'at=$1; shift; began=$(date +%s); "$@"; code=$?; echo "exit=$code secs=$(( $(date +%s) - began ))" > "$at.done"' _ "$at" $awake "$@"
echo "started: $at.out, and $at.done when it has ended"
