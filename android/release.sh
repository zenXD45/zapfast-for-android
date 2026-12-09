#!/usr/bin/env bash
# Builds, signs and publishes the Android APK for the version in
# android/Cargo.toml.
#
# The notes file for the version lives at
# packaging/release-notes/v<VERSION>.md and carries two placeholders this
# script fills in: @@SIZE@@ (such as "37.5 MB") and @@SHA256@@.
#
# Usage: ./android/release.sh [--dry-run]
#
# Needs ANDROID_HOME and JAVA_HOME, the release keystore the build script
# already uses, and an authenticated `gh`.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
cd "$root"

dry_run=false
case "${1:-}" in
    "") ;;
    --dry-run) dry_run=true ;;
    *)
        echo "usage: $0 [--dry-run]" >&2
        exit 1
        ;;
esac

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' android/Cargo.toml | head -1)
desktop_version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
tag="android-v$version"
notes="packaging/release-notes/v$version.md"
apk="target/release/apk/zapfast-android.apk"
asset="target/release/apk/ZapFast-$version-arm64-v8a.apk"

[ -n "$version" ] || { echo "no version in android/Cargo.toml" >&2; exit 1; }
[ "$version" = "$desktop_version" ] || {
    echo "Cargo.toml is $desktop_version but android/Cargo.toml is $version" >&2
    exit 1
}
[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || {
    echo "release from main, not $(git rev-parse --abbrev-ref HEAD)" >&2
    exit 1
}
[ -z "$(git status --porcelain --untracked-files=no)" ] || {
    echo "the tree has uncommitted changes" >&2
    git status --short --untracked-files=no >&2
    exit 1
}
untracked=$(git ls-files --others --exclude-standard)
if [ -n "$untracked" ]; then
    echo "warning: these files are not in the release commit:" >&2
    echo "$untracked" >&2
fi
git fetch --quiet origin main
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] || {
    echo "main is not pushed to origin/main" >&2
    exit 1
}
[ -f "$notes" ] || { echo "missing $notes" >&2; exit 1; }
if git ls-remote --exit-code --tags origin "refs/tags/$tag" >/dev/null 2>&1; then
    echo "tag $tag already exists on origin" >&2
    exit 1
fi
grep -q '@@SIZE@@' "$notes" || { echo "$notes has no @@SIZE@@ placeholder" >&2; exit 1; }
grep -q '@@SHA256@@' "$notes" || { echo "$notes has no @@SHA256@@ placeholder" >&2; exit 1; }

if $dry_run; then
    echo "would build and sign $apk"
    echo "would publish $tag with $notes as the notes"
    exit 0
fi

: "${ANDROID_HOME:?set ANDROID_HOME to the Android SDK}"
: "${JAVA_HOME:?set JAVA_HOME to a JDK}"
# d8 reads PATH, not JAVA_HOME.
export PATH="$JAVA_HOME/bin:$PATH"
# cargo-apk looks for the NDK here, not in ANDROID_NDK_HOME.
if [ -z "${ANDROID_NDK_ROOT:-}" ]; then
    if [ -n "${ANDROID_NDK_HOME:-}" ]; then
        export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
    else
        export ANDROID_NDK_ROOT="$(
            find "$ANDROID_HOME/ndk" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1
        )"
    fi
fi

./android/build.sh
[ -f "$apk" ] || { echo "the build wrote no $apk" >&2; exit 1; }
cp "$apk" "$asset"

build_tools=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 -type d -name '[0-9]*' | sort -V | tail -1)
"$build_tools/apksigner" verify --print-certs "$asset" >/dev/null

sha=$(sha256sum "$asset" | cut -d' ' -f1)
size=$(stat -c '%s' "$asset")
megabytes=$(awk "BEGIN { printf \"%.1f\", $size / 1000000 }")

body=$(mktemp)
trap 'rm -f "$body"' EXIT
sed -e "s/@@SIZE@@/$megabytes MB/g" -e "s/@@SHA256@@/$sha/g" "$notes" > "$body"

gh release create "$tag" "$asset" \
    --title "ZapFast for Android $version" \
    --notes-file "$body" \
    --target main
