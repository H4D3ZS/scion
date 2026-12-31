#!/bin/bash
# usage: scripts/gate/in-parts.sh <log-name>   The whole gate on this checkout, one part after the other.
#
# The gate holds the build lock for some fifty minutes, and whoever needs two of them waits as long. This gives the lock
# back after each part, so that one other job runs before the next. Nothing may change in the checkout meanwhile, and it
# looks. Not for the rounds of a candidate (round.sh): there nothing else may run beside the gate.
#
# Each part has its log, <log-name>-<part>.log. Only a last line "full-gate: passed" is a pass, as always.
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); cd "$here/../.." || exit 2; . "$here/env.sh"
[ $# = 1 ] || { sed -n '2p' "${BASH_SOURCE[0]}" | cut -c3-; exit 2; }
name=$1; commit=$(git rev-parse HEAD); of=$(grep -c '^part ' "$here/full-gate.sh"); rc=0
same(){ [ "$(git rev-parse HEAD)" = "$commit" ] && [ -z "$(git status --porcelain)" ]; }
same || { echo "full-gate: FAILED, the checkout has changes that are not committed"; exit 2; }
echo "gate on $commit, in $of parts"
for ((n = 1; n <= of; n++)); do
  "$here/run.sh" "$name-$n" "$here/full-gate.sh" --part $n; code=$?
  same || { echo "full-gate: FAILED, something changed the checkout during part $n; not a result"; exit 3; }
  [ $code = 75 ] && { echo "full-gate: STOPPED, storage exhausted in part $n; not a result"; exit 75; }
  # Both, because each alone has once said that all was well when it was not.
  [ $code = 0 ] && [ "$(tail -1 "$SCION_GATE_HOME/logs/$name-$n.log")" = "full-gate: part $n passed" ] || rc=1
  # One other job has the lock now or takes it within seconds. Behind that one, and before the rest.
  export SCION_GATE_FIRST=1
done
[ $rc = 0 ] && echo "full-gate: passed" || echo "full-gate: FAILED; look for '=== exit' lines that are not 0 in $SCION_GATE_HOME/logs/$name-*.log"
exit $rc
