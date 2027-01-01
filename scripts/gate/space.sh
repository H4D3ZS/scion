#!/bin/bash
# Record free space, the job holding the build lock, and the size of the shared build folder, so that a job
# which dies on the disk can be told apart from a neighbour that filled it.
#
# Written on 1 January 2027, after 12 GiB went and came back inside eight minutes while four jobs had already
# died at exit 75 that evening. Every measurement we had was taken before a job or after it, never during, so
# the only honest thing anyone could say was that the room had gone and nobody knew where.
#
#   scripts/gate/space.sh                 # sample every 5 seconds until killed
#   scripts/gate/space.sh --once          # one sample, then exit
#   scripts/gate/space.sh --every 10      # sample every 10 seconds
#   scripts/gate/space.sh --fall 5        # look for the room only on a fall of more than 5 GiB
#   scripts/gate/space.sh --last 30 --once   # as if the sample before had seen 30 GiB: forces the look
#
# One line per sample, tab separated: time, free GiB with one decimal, the job with the lock, shared folder in
# GiB. On a fall of more than `--fall` GiB between two samples it also writes, as comment lines, the size of
# each place that is large enough to be the cause. A `du` of all of them every five seconds would cost more
# than the jobs it watches; on a fall it costs nothing that matters, and a fall is the only moment anyone
# reads. Append only: the file is evidence, so nothing here truncates it.
#
# It names no job it cannot see. A machine with no job holding the lock records `none`, which is a fact and
# not an absence of one.
set -u

out=; once=; every=${SCION_SPACE_EVERY:-5}; fall=${SCION_SPACE_FALL:-2}; last=${SCION_SPACE_LAST:-}
while [ $# -gt 0 ]; do
  case $1 in
    --once) once=1 ;;
    --every) every=$2; shift ;;
    --fall) fall=$2; shift ;;
    --last) last=$2; shift ;;
    -*) echo "space.sh: unknown option $1" >&2; exit 2 ;;
    *) out=$1 ;;
  esac
  shift
done
out=${out:-${SCION_GATE_HOME:-$HOME/.scion-gate}/logs/disk.tsv}

# The folder every workstream builds in. An explicit value wins, because a machine whose checkouts map
# somewhere else would otherwise have this column quietly measure nothing.
shared=${SCION_SPACE_SHARED:-$HOME/.cargo/targets/scion-9a7cab63}
# The places large enough to be the cause of a fall, most likely first.
read -ra places <<<"${SCION_SPACE_DIRS:-$HOME/.cargo/targets $HOME/.scion/cache $HOME/.scion-swarm /private/tmp}"

mkdir -p "$(dirname "$out")"
[ -s "$out" ] || printf 'time\tfree_gib\tholder\tshared_gib\n' >> "$out"

free_gib() { df -k "$HOME" | awk 'NR==2{printf "%.1f", $4 / 1048576}'; }

# The holder comes from the process tree, not from which log was written lately: a job in the middle of a
# compile writes nothing for minutes. `run.sh` re-invokes itself under `lockf` once it has the lock, so the
# `run.sh` whose PARENT is a lockf is the holder; every other one is a waiter whose lockf times out after ten
# seconds and is started again.
holder_now() {
  ps -eo pid,ppid,command | awk '
    { cmd = ""; for (i = 3; i <= NF; i++) cmd = cmd $i " " }
    cmd ~ /lockf/ { lf[$1] = 1; next }
    { line[$1] = $2 "\t" cmd }
    END { for (p in line) { split(line[p], f, "\t")
            if (f[1] in lf && f[2] ~ /\/run\.sh /) { sub(/.*\/run\.sh /, "", f[2]); split(f[2], g, " "); print g[1] } } }'
}

while :; do
  free=$(free_gib); holder=$(holder_now); holder=${holder:-none}
  size=$(du -sk "$shared" 2>/dev/null | awk '{printf "%d", $1 / 1048576}')
  printf '%s\t%s\t%s\t%s\n' "$(date +%Y-%m-%dT%H:%M:%S)" "$free" "$holder" "${size:-?}" >> "$out"

  if [ -n "$last" ] && [ "${last%%.*}" -gt "$(( ${free%%.*} + fall ))" ]; then
    {
      printf '# %s  fell %s -> %s GiB while %s held the lock\n' "$(date +%Y-%m-%dT%H:%M:%S)" "$last" "$free" "$holder"
      for d in "${places[@]}"; do
        [ -d "$d" ] && printf '#   %6s MB  %s\n' "$(du -sm "$d" 2>/dev/null | cut -f1)" "${d/#$HOME/\~}"
      done
    } >> "$out"
  fi
  last=$free
  [ -n "$once" ] && break
  sleep "$every"
done
