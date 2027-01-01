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
# reads. A fall is measured against the most room seen in the last quarter of an hour, so that a slow decline is
# caught as well as a sudden one, and no more than one look is taken every two minutes. Append only: the file is
# evidence, so nothing here truncates it. Only one recorder may write a file; a second refuses.
#
# It names no job it cannot see. A machine with no job holding the lock records `none`, which is a fact and
# not an absence of one.
set -u

out=; once=; every=${SCION_SPACE_EVERY:-5}; fall=${SCION_SPACE_FALL:-2}; last=${SCION_SPACE_LAST:-}
window=${SCION_SPACE_WINDOW:-900}; cooldown=${SCION_SPACE_COOLDOWN:-120}; hi=; hi_at=0; looked=0
# A `du` of the shared folder costs real processor time — it was seen at 44 % of a core while a measurement was
# running, which is the recorder spoiling the thing it is there to witness. Once a minute is enough for a column
# that moves in gigabytes; the free space itself is still sampled every five seconds, and that is what matters.
du_every=${SCION_SPACE_DU_EVERY:-12}; tick=0; size=
while [ $# -gt 0 ]; do
  case $1 in
    --once) once=1 ;;
    --every) every=$2; shift ;;
    --fall) fall=$2; shift ;;
    --last) last=$2; shift ;;
    --window) window=$2; shift ;;
    -*) echo "space.sh: unknown option $1" >&2; exit 2 ;;
    *) out=$1 ;;
  esac
  shift
done
out=${out:-${SCION_GATE_HOME:-$HOME/.scion-gate}/logs/disk.tsv}

# The folder every workstream builds in. An explicit value wins, because a machine whose checkouts map
# somewhere else would otherwise have this column quietly measure nothing.
shared=${SCION_SPACE_SHARED:-$HOME/.cargo/targets/scion-9a7cab63}
# The places large enough to be the cause of a fall, most likely first. The temporary directory of this user belongs in
# the list and was missing from the first published version: on 2 January the room fell by about 17 GiB and came back
# within seconds, and the look taken at the time showed every other place unchanged to within 150 MB, which is what a
# large temporary — or a file written, unlinked and still open — looks like from outside.
read -ra places <<<"${SCION_SPACE_DIRS:-$HOME/.cargo/targets $HOME/.scion/cache $HOME/.scion-swarm /private/tmp $(getconf DARWIN_USER_TEMP_DIR 2>/dev/null || echo /tmp)}"

mkdir -p "$(dirname "$out")"
# One recorder at a time. Two of them ran on 1 January after a restart and their lines tore each other's in the record,
# which the fifth reading found: rows of three fields, and a row reading "works". A torn record is worse than none,
# because somebody reads it as evidence.
mine=$out.recorder
if [ -z "$once" ]; then
  if [ -s "$mine" ] && kill -0 "$(cat "$mine")" 2>/dev/null; then
    echo "a recorder is already writing $out as pid $(cat "$mine"); stop that one first" >&2
    exit 2
  fi
  echo $$ > "$mine"
  # The second trap must exit. A handler that only tidies up leaves the loop running, so the recorder could not be
  # stopped with a signal at all — found when the selftest tried to end it and waited ten seconds for nothing.
  trap 'rm -f "$mine"' EXIT
  trap 'rm -f "$mine"; exit 143' INT TERM
fi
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
  if [ $(( tick % du_every )) -eq 0 ]; then size=$(du -sk "$shared" 2>/dev/null | awk '{printf "%d", $1 / 1048576}'); fi
  tick=$(( tick + 1 ))
  printf '%s\t%s\t%s\t%s\n' "$(date +%Y-%m-%dT%H:%M:%S)" "$free" "$holder" "${size:-?}" >> "$out"

  # A fall is measured against the most room seen in the last `window` seconds, not against the sample before. The first
  # version compared neighbours, and the fifth reading caught what that misses: the room went from 25.9 to 16.7 GiB over
  # half an hour on 1 January without two neighbouring samples ever differing by two, so not one look was taken.
  now=$(date +%s)
  if [ -z "$hi" ] || [ "${free%%.*}" -gt "${hi%%.*}" ] || [ $(( now - hi_at )) -gt "$window" ]; then hi=$free; hi_at=$now; fi
  [ -n "$last" ] && [ "${last%%.*}" -gt "$(( ${free%%.*} + fall ))" ] && hi=$last  # --last forces one, for the selftest.
  if [ "${hi%%.*}" -gt "$(( ${free%%.*} + fall ))" ] && [ $(( now - looked )) -ge "$cooldown" ]; then
    looked=$now; last=$hi
    {
      # Say what the first figure is. It is the most room seen in the window, not the sample before, and a reader who
      # takes it for the previous sample will think the line is wrong — one did, within the hour.
      printf '# %s  most room in the last %s min was %s GiB, now %s, while %s held the lock\n' \
        "$(date +%Y-%m-%dT%H:%M:%S)" "$(( window / 60 ))" "$last" "$free" "$holder"
      for d in "${places[@]}"; do
        [ -d "$d" ] && printf '#   %6s MB  %s\n' "$(du -sm "$d" 2>/dev/null | cut -f1)" "${d/#$HOME/\~}"
      done
      # A file that is deleted and still open holds its blocks, has no directory entry, and frees them the moment its
      # process dies — which is what 17 GiB going and coming back in seconds looked like on 2 January, with every
      # directory unchanged. `lsof +L1` is the only way to see one while it is still held. Asked for by the workstream
      # whose measurement the disk ended. It sees this user's processes and not the system's.
      if [ "$(( ${hi%%.*} - ${free%%.*} ))" -ge "${SCION_SPACE_OPEN:-3}" ] && command -v lsof >/dev/null; then
        printf '#   deleted and still open, over 100 MB:\n'
        lsof +L1 2>/dev/null | awk 'NR > 1 && $7 + 0 > 104857600 { printf "#     %-16s %-8s %6d MB  %s\n", $1, $2, $7 / 1048576, $NF }' | head -10
      fi
    } >> "$out"
  fi
  last=$free
  [ -n "$once" ] && break
  sleep "$every"
done
