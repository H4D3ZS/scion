# Sourced. Whether an installed package of the Android SDK is the one Google released.
#
# android_sdk_held <sdk> <package>   Prints its directory. Fails, and says why, when it is missing or another one.
# android_sdk_gets_in <package>      Whether it is of the kind that gets into an app, and so has to be on the list.
#
# The digests are in crates/scion-cli/bundled/android-sdk/packages.sha256, which the CLI reads too (android_sdk.rs). It
# takes the digest as this does: of the sorted lines `<path> <sha256>`, without the package.xml that sdkmanager adds.

ANDROID_SDK_LIST="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/crates/scion-cli/bundled/android-sdk/packages.sha256"

android_sdk_expected() {
    local system=linux; [ "$(uname -s)" = Darwin ] && system=macos
    awk -v wanted="$1" -v here="$system" '$1 == wanted && ($2 == "any" || $2 == here) { print $4 }' "$ANDROID_SDK_LIST"
}

android_sdk_gets_in() { case $1 in "platforms;"*|"build-tools;"*) return 0;; *) return 1;; esac; }

android_sdk_digest() {
    # Google's archives have files and nothing else. A link would lead somewhere that was not looked at.
    if [ -n "$(find "$1" ! -type f ! -type d | head -1)" ]; then echo "it has a link"; return; fi
    (cd "$1" && find . -type f ! -path ./package.xml -print0 | xargs -0 shasum -a 256 \
        | awk '{ sha = $1; sub(/^[0-9a-f]+ [ *]\.\//, ""); print $0 " " sha }' | LC_ALL=C sort | shasum -a 256 | cut -d ' ' -f 1)
}

android_sdk_held() {
    local dir="$1/${2//;//}" want found
    want="$(android_sdk_expected "$2")"
    [ -n "$want" ] || { echo "there is no digest of $2 for this system in ${ANDROID_SDK_LIST##*/}" >&2; return 1; }
    [ -d "$dir" ] || { echo "$2 is not installed: sdkmanager \"$2\"" >&2; return 1; }
    found="$(android_sdk_digest "$dir")"
    [ "$found" = "$want" ] || { echo "$2 is not what Google released: its digest is $found, and the list has $want" >&2; return 1; }
    echo "$dir"
}
