#!/bin/bash
# usage: scripts/gate/reclaim.sh [minutes]   Frees build files with the machine's build lock held.
#
# It takes only what Cargo makes again by itself: incremental caches, the build files of the `scion verify` harness and
# of projects that tests made, and build units of this workspace that nothing has touched for [minutes], 60 by default.
# run.sh refuses to start when the disk is nearly full, which is when this is needed, so it takes the lock itself.
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); . "$here/env.sh"
if [ "${1:-}" != --locked ]; then
  if [ -x /usr/bin/lockf ]; then exec /usr/bin/lockf -k "$SCION_GATE_HOME/cargo.lock" "$here/reclaim.sh" --locked "${1:-60}"; fi
  exec flock "$SCION_GATE_HOME/cargo.lock" "$here/reclaim.sh" --locked "${1:-60}"
fi
min=${2:-60}; case $min in ''|*[!0-9]*) echo "minutes, not $min"; exit 2;; esac
pgrep -x rustc >/dev/null && { echo "a compiler is running outside the lock; nothing deleted"; exit 1; }
free() { df -k "$HOME" | awk 'NR==2{printf "%d", $4 / 1048576}'; }
before=$(free); units=0; taken=
cd "$here/../.." && own=$(cargo metadata --format-version 1 --no-deps --offline 2>/dev/null | python3 -c 'import json,sys; m=json.load(sys.stdin); print(m.get("build_directory") or m["target_directory"])')
[ -n "$own" ] && [ -d "$own" ] || { echo "Cargo does not say where it builds; nothing deleted"; exit 1; }
find "$own" -type d -name incremental -prune -exec rm -rf {} +
roots=$(cd "$HOME/.cargo/targets" 2>/dev/null && pwd)
if [ -n "$roots" ] && [ "$(dirname "$own")" = "$roots" ]; then  # The fork's store: one directory for each project.
  # The names of the build units, and not only how many. A job that has to compile a crate again can then look up
  # whether this took the unit it wanted, instead of inferring it from a count and a time. Asked for on 1 January by two
  # workstreams at once: one could show that outside crates came back and the other how many units went, and neither
  # could join the two without the names. The log line stays a count, because there can be hundreds; the names go to a
  # file of their own, one per line with the time, so a window can be read out of it afterwards.
  taken=$SCION_GATE_HOME/logs/reclaimed-units.txt; mkdir -p "$(dirname "$taken")"
  stamp=$(date '+%Y-%m-%dT%H:%M:%S')
  for build in "$own"/*/build "$own"/*/*/build; do
    [ -d "$build" ] || continue
    while IFS= read -r one; do
      printf '%s\t%s\n' "$stamp" "${one#"$roots"/}" >> "$taken"
      units=$((units + 1))
    done < <(find "$build" -mindepth 2 -maxdepth 2 -type d -mmin +"$min")
    find "$build" -mindepth 2 -maxdepth 2 -type d -mmin +"$min" -exec rm -rf {} +
  done
  # Named, not just counted: whatever is deleted outside this unit is printed, so that a later build which has to
  # compile again has a traceable reason. Without the names the line read as though other workstreams' units were
  # being taken, which is what it was taken for on 1 January; they are not, and now the log shows it.
  find "$roots" -mindepth 1 -maxdepth 1 -type d ! -path "$own" ! -name shared-deps -mmin +"$min" \
    \( -name 'scion-verify-harness-*' -o -name 'scion_*' -o -name 'plugin-fixture*' -o -name 'verified-app-*' -o -name 'alone-*' \) \
    -print -exec rm -rf {} +
fi
# Say whose, and do not say "its own". Counted on 1 January from the newest 120 logs: all 42 jobs that name a build
# folder used the same one, and every worktree of the repository maps to it. So the folder is shared by every
# workstream, and a unit deleted here may be one another workstream built and still needs. No result is at risk — a
# unit is compiled again — but with a long queue 60 minutes can be shorter than the wait for your own next turn, and
# then it is the waiting jobs that pay for the room.
# "their names: /Users/…/reclaimed-units.txt" read as though the path were the name, and it wrote a home path into
# a log somebody may paste. Say where the names are, with ~ for the home folder.
named=
if [ "$units" -gt 0 ] && [ -n "$taken" ]; then
  short=${taken#"$HOME"/}; [ "$short" = "$taken" ] || short="~/$short"
  named=" (named in $short)"
fi
echo "reclaimed the incremental caches and $units build units of ${own##*/}, the folder every workstream builds in, untouched for $min min; free $before -> $(free) GiB$named"
