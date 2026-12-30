#!/bin/bash
# usage: scripts/setup/rehearse.sh <git address> <branch> [options of acceptance.py]
#
# As near to a fresh Mac as a used one comes: a clone from the network, an empty home folder, an empty environment, the
# system's PATH, and Cargo as Rust ships it. It shows what still depends on the machine it was written on. The SDKs, the
# JDKs, the toolchain and the downloaded crates are linked in as if just installed, so this does not test bootstrap.sh's
# downloads: only a fresh machine does. It needs about 25 GB and deletes everything it made except the record.
set -u
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); . "$here/versions.env"
[ $# -ge 2 ] || { sed -n '2p' "${BASH_SOURCE[0]}" | cut -c3-; exit 2; }
from=$1 branch=$2; shift 2
gate=${SCION_GATE_HOME:-$HOME/.scion-gate}; record=$gate/setup/rehearsal-$(date -u +%Y-%m-%dT%H%M%SZ); mkdir -p "$record"
fresh=$(mktemp -d "${TMPDIR:-/tmp}/scion-fresh.XXXXXX"); trap 'rm -rf "$fresh"' EXIT
home=$fresh/home; mkdir -p "$home/Library" "$home/.cargo/bin" "$home/tmp"
for part in Library/Android Library/Java Library/Developer; do [ -e "$HOME/$part" ] && ln -s "$HOME/$part" "$home/$part"; done
[ -d "$HOME/.cargo/registry" ] && ln -s "$HOME/.cargo/registry" "$home/.cargo/registry"
tools=$(dirname "$(rustup which cargo)")  # The toolchain's own programs, whatever stands before them in this PATH.
for tool in rustup cargo-deny cargo-audit; do at=$(command -v $tool) && ln -s "$at" "$home/.cargo/bin/$tool"; done
printf '[user]\n\tname = fresh\n\temail = fresh@example.com\n' > "$home/.gitconfig"
clean() { env -i HOME="$home" USER="${USER:-fresh}" TMPDIR="$home/tmp" LANG=en_US.UTF-8 RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" \
  PATH="$tools:$home/.cargo/bin:/usr/bin:/bin:/usr/sbin:/sbin" "$@"; }
began=$(date +%s)
clean git clone --quiet --branch "$branch" --single-branch "$from" "$fresh/scion" || exit 1
echo "cloned in $(( $(date +%s) - began )) s: $(git -C "$fresh/scion" rev-parse --short HEAD), $(du -sh "$fresh/scion/.git" | cut -f1) of history" | tee "$record/clone.txt"
cd "$fresh/scion" && clean scripts/setup/bootstrap.sh --check --only base,xcode,rust,cargo-tools,jdk,android | tee "$record/bootstrap.txt"
clean scripts/setup/acceptance.py --out "$record" "$@"; code=$?
clean git status --short > "$record/tree-after.txt"; [ -s "$record/tree-after.txt" ] && echo "it left changes in the checkout: $record/tree-after.txt"
echo "used $(du -sk "$fresh" | awk '{printf "%.1f", $1 / 1048576}') GiB; record: $record/record.md"
exit $code
