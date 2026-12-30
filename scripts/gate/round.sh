#!/bin/bash
# usage: scripts/gate/round.sh <name> <worktree> <commit>   One round of the gate, watched from outside.
#
# For the independent rounds of a candidate (docs/TESTING.md). watch.py decides whether the round counts, from what else
# happened on the machine, and never reads an exit status; this prints that verdict only. The result is in result.txt
# beside it: read the standing first. Everything is kept in $SCION_GATE_HOME/rounds/<name>/, void rounds too.
# Exits 0 when the round counts and the gate passed, 1 when it counts and the gate did not pass, 3 when it does not count.
# To survive a closed terminal: scripts/gate/detached.sh <name>-run scripts/gate/round.sh <name> <worktree> <commit>
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); . "$here/env.sh"
[ $# = 3 ] || { sed -n '2p' "${BASH_SOURCE[0]}" | cut -c3-; exit 2; }
name=$1 wt=$2 commit=$3; out=$SCION_GATE_HOME/rounds/$name
# In a process group of its own, by which the watcher knows what belongs to the round.
[ $$ = "$(ps -o pgid= -p $$ | tr -d ' ')" ] || exec perl -e 'setpgrp(0, 0); exec @ARGV' /bin/bash "$here/round.sh" "$@"
[ -e "$out" ] && { echo "$out exists: a round keeps its record, use a new name"; exit 2; }
cd "$wt" || exit 2; mkdir -p "$out"
python3 "$here/watch.py" "$name" $$ "$PWD" "$commit" & watch=$!
[ -x /usr/bin/caffeinate ] && /usr/bin/caffeinate -i -s -w $$ &
until [ -s "$out/watch.jsonl" ] || ! kill -0 $watch 2>/dev/null; do sleep 0.2; done  # It has read its preconditions before the gate starts.
start=$(date +%s)
scripts/gate/run.sh "$name" scripts/gate/full-gate.sh > "$out/gate.txt" 2>&1; code=$?
echo "exit=$code start=$start end=$(date +%s)" > "$out/result.txt"
touch "$out/gate-done"; wait $watch
cp "$SCION_GATE_HOME/logs/$name.log" "$out/gate.log" 2>/dev/null; cp target/test-failures.jsonl "$out/" 2>/dev/null
git status --porcelain > "$out/tree-after.txt"; git diff > "$out/tree-after.patch"
echo "round $name has ended. Read the standing first; the result is in result.txt:"
sed -n '1,/"foreign"/p' "$out/standing.json"
grep -q '^ "standing": "clean"' "$out/standing.json" || exit 3  # Also when there is no standing.
[ $code = 0 ] && [ "$(tail -1 "$out/gate.log")" = "full-gate: passed" ]
