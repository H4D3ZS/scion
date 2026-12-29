#!/usr/bin/env bash
# Runs a build with an old defect put back, to see the driver catch it. The sources are restored after it.
#
#   benchmarks/native-input/with-fault.sh touch|font-scale|density|nested <build command...>
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cd "$here/../.."
patch="$here/faults/${1:?which fault: touch, font-scale, density or nested}.patch"
shift
files="$(sed -n 's|^+++ b/||p' "$patch")"
if [[ "$files" == *.java* ]]; then
    files+=" templates/android-runner/classes.dex templates/android-runner/ScionActivity.aar scion.lock"
fi
# shellcheck disable=SC2086  # A list of paths without spaces.
git diff --quiet HEAD -- $files || { echo "error: commit your changes to the patched files first" >&2; exit 1; }
# shellcheck disable=SC2086
trap 'git checkout --quiet HEAD -- $files' EXIT
git apply "$patch"
if [[ "$files" == *.java* ]]; then
    scripts/build-android-runner.sh
fi
"$@"
