#!/bin/bash
# usage: scripts/gate/setup.sh   Prepares this machine for the gate: its directories, and a storage guard.
#
# The guard is this checkout's own `scion`, copied out of the build so that a later build cannot replace the program
# that is watching it. Run it again to renew the guard. It changes nothing outside $SCION_GATE_HOME.
set -eu
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd); cd "$here/../.."
. "$here/env.sh"
mkdir -p "$SCION_GATE_HOME/bin" "$SCION_GATE_HOME/logs" "$SCION_GATE_HOME/rounds"
[ -n "${JAVA_HOME:-}" ] && [ "$(cat "$SCION_GATE_HOME/jdk" 2>/dev/null)" = "$JAVA_HOME" ] || echo "no working JDK 21 found: the Android steps of the gate will fail (docs/SETUP.md)"
[ -n "${CC_aarch64_linux_android:-}" ] || echo "no Android NDK found: the Android steps of the gate will fail (docs/SETUP.md)"
lock=; if [ -x /usr/bin/lockf ]; then lock="/usr/bin/lockf -k"; elif command -v flock >/dev/null; then lock=flock; fi
SCION_LOCAL_TARGET=1 $lock ${lock:+"$SCION_GATE_HOME/cargo.lock"} cargo build --quiet -p scion-cli --bin scion
built=$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/debug/scion
cp "$built" "$SCION_GATE_HOME/bin/scion-guard.new" && mv "$SCION_GATE_HOME/bin/scion-guard.new" "$SCION_GATE_HOME/bin/scion-guard"
"$SCION_GATE_HOME/bin/scion-guard" storage guard
echo "ready: $SCION_GATE_HOME. The gate: scripts/gate/run.sh <log-name> scripts/gate/full-gate.sh"
