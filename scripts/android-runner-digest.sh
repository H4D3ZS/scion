# Sourced by the scripts that build and package the Android runner. Needs RUNNER_DIR and ROOT_DIR.

sha256() { shasum -a 256 "$@" | cut -d ' ' -f 1; }

# The digest of the runner's sources. `scion sdk verify` computes the same one
# (`android_sources_sha256` in crates/scion-cli/src/sdk.rs).
runner_sources_sha256() {
    (cd "$RUNNER_DIR" && { find AndroidManifest.xml library-manifest.xml src -type f \
        \( -name '*.java' -o -name '*.xml' \) 2>/dev/null || true; } \
        | LC_ALL=C sort | tr '\n' '\0' | xargs -0 shasum -a 256 | sha256)
}

locked() { sed -n "s/^$1 = \"\(.*\)\"\$/\1/p" "$ROOT_DIR/scion.lock"; }

# Refuses a runner that is not the one scion.lock pins, or that was built from other sources: a
# compile that failed leaves the previous classes.dex in place.
require_current_runner() {
    if [ "$(locked android_sources_sha256)" != "$(runner_sources_sha256)" ]; then
        echo "error: the Android runner is older than its sources; run scripts/build-android-runner.sh" >&2
        return 1
    fi
    if [ "$(locked android_dex_sha256)" != "$(sha256 "$RUNNER_DIR/classes.dex")" ]; then
        echo "error: classes.dex is not the one scion.lock pins; run scripts/build-android-runner.sh" >&2
        return 1
    fi
}
