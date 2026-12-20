#!/usr/bin/env bash
# Builds the APK, with the activity's Java dexed into it.
# Pass `--dev` for a fast incremental build (dependencies remain opt-level 2;
# the app crate compiles incrementally instead of single-CGU thin LTO).
#
# cargo-apk writes the manifest and the native library but packages no Java,
# so the activity here needs this one extra step. Set ANDROID_HOME and
# JAVA_HOME. Builds use ~/.android/zapfast-release.keystore when it exists,
# with its password in ~/.android/zapfast-release-password.txt; without one
# they fall back to the local debug key.
set -euo pipefail
dev=false
if [[ "${1:-}" == "--dev" ]]; then
    dev=true
fi
profile=release
cargo_flags=(--release)
if $dev; then
    profile=debug
    cargo_flags=()
fi
here=$(cd "$(dirname "$0")" && pwd)
: "${ANDROID_HOME:?set ANDROID_HOME to the Android SDK}"
: "${JAVA_HOME:?set JAVA_HOME to a JDK}"
# Ignore legacy, non-versioned SDK directories: version sorting would put a
# name such as android-9 after 34.0.0 and package with its obsolete aapt.
build_tools=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 -type d -name '[0-9]*' | sort -V | tail -1)
platform=$(find "$ANDROID_HOME/platforms" -mindepth 1 -maxdepth 1 -type d -name 'android-*' | sort -V | tail -1)
work="$here/../target/android-java"
rm -rf "$work"
mkdir -p "$work/classes"

find "$here/java" -name '*.java' -print0 |
    xargs -0 "$JAVA_HOME/bin/javac" --release 8 \
        -classpath "$platform/android.jar" -d "$work/classes"
find "$work/classes" -name '*.class' -print0 |
    xargs -0 "$build_tools/d8" --lib "$platform/android.jar" --min-api 26 --output "$work"

# Publishable builds use the release key. A checkout without one, such as a
# contributor's, still gets a locally installable debug-signed APK.
key="${CARGO_APK_RELEASE_KEYSTORE:-$HOME/.android/zapfast-release.keystore}"
password="${CARGO_APK_RELEASE_KEYSTORE_PASSWORD:-}"
if [[ -f "$key" ]]; then
    if [[ -z "$password" ]]; then
        password=$(cat "$HOME/.android/zapfast-release-password.txt")
    fi
elif [[ -z "${CARGO_APK_RELEASE_KEYSTORE:-}" ]]; then
    key="$HOME/.android/debug.keystore"
    password="${password:-android}"
fi
export CARGO_APK_RELEASE_KEYSTORE="$key"
export CARGO_APK_RELEASE_KEYSTORE_PASSWORD="$password"
# Cross-compile whisper.cpp (whisper-rs-sys) for arm64-v8a using CMake's
# built-in Android mode so it doesn't fall back to android.toolchain.cmake's
# armeabi-v7a default when whisper-rs-sys skips forwarding ANDROID_ABI.
if [[ -n "${ANDROID_NDK_HOME:-}" ]]; then
    unset CMAKE_TOOLCHAIN_FILE_aarch64_linux_android CMAKE_TOOLCHAIN_FILE
    export CMAKE_SYSTEM_NAME=Android
    export CMAKE_SYSTEM_PROCESSOR=aarch64
    export CMAKE_SYSTEM_VERSION=26
    export CMAKE_ANDROID_ARCH_ABI=arm64-v8a
    export CMAKE_ANDROID_NDK="$ANDROID_NDK_HOME"
    export CMAKE_ANDROID_STL_TYPE=c++_static
    export CMAKE_POLICY_VERSION_MINIMUM=3.5
    export GGML_OPENMP=OFF
    export GGML_NATIVE=OFF
fi
# qwen-asr's AArch64 NEON int8 kernels emit ARMv8.2-A `sdot` inline asm.
export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }-C target-feature=+dotprod"
(cd "$here" && cargo apk build "${cargo_flags[@]}" --lib)

# cargo-apk cannot declare an application provider, and opening a received
# file needs one: the file lives in the app's private folder, which the app
# chosen to open it may read only through a content URI. Add it to the
# manifest cargo-apk wrote, then package the APK again around it. The app also
# keeps the WhatsApp session store, its settings and its archive, none of
# which may leave the device through Android's backup or transfer.
manifest="$here/../target/$profile/apk/AndroidManifest.xml"
python3 - "$manifest" <<'PY'
import sys
path = sys.argv[1]
text = open(path, encoding="utf-8").read()
provider = (
    '<provider android:name="rocks.zapfast.ZapFastFiles" '
    'android:authorities="rocks.zapfast.files" '
    'android:exported="false" '
    'android:grantUriPermissions="true"/>'
)
# A later cargo-apk could start enabling backup; never let it.
text = text.replace('android:allowBackup="true"', 'android:allowBackup="false"')
for attribute in (
    'android:allowBackup="false"',
    'android:fullBackupContent="false"',
    'android:dataExtractionRules="@xml/backup_rules"',
    'android:enableOnBackInvokedCallback="true"',
):
    if attribute.split("=")[0] not in text:
        text = text.replace("<application ", f"<application {attribute} ", 1)
if "rocks.zapfast.ZapFastFiles" not in text:
    text = text.replace("</application>", provider + "</application>")
text = text.replace(
    'android:configChanges="orientation|keyboardHidden|screenSize"',
    'android:configChanges="orientation|keyboardHidden|screenSize|uiMode|density|fontScale|locale|layoutDirection|smallestScreenSize|colorMode|screenLayout|keyboard|navigation|touchscreen"',
)
service = (
    '<service android:name="rocks.zapfast.LinkService" '
    'android:exported="false" '
    'android:foregroundServiceType="specialUse">'
    '<property android:name="android.app.PROPERTY_SPECIAL_USE_FGS_SUBTYPE" '
    'android:value="Keeps the WhatsApp link connected for message notifications"/>'
    '</service>'
)
if "rocks.zapfast.LinkService" not in text:
    text = text.replace("</application>", service + "</application>")
open(path, "w", encoding="utf-8").write(text)
PY

"$build_tools/aapt" package -f -F "$work/base.apk" \
    -M "$manifest" -I "$platform/android.jar" -S "$here/res"
(cd "$here/../target/$profile/apk" && find lib -type f -name '*.so' -print0 |
    xargs -0 "$build_tools/aapt" add "$work/base.apk")

apk="$here/../target/$profile/apk/zapfast-android.apk"
cp "$work/base.apk" "$work/unsigned.apk"
(cd "$work" && python3 -c '
import sys, zipfile
with zipfile.ZipFile(sys.argv[1], "a", zipfile.ZIP_STORED) as apk:
    apk.write("classes.dex", "classes.dex")
' unsigned.apk)
"$build_tools/zipalign" -f 4 "$work/unsigned.apk" "$work/aligned.apk"
"$build_tools/apksigner" sign \
    --ks "$CARGO_APK_RELEASE_KEYSTORE" \
    --ks-pass "pass:$CARGO_APK_RELEASE_KEYSTORE_PASSWORD" \
    --out "$apk" "$work/aligned.apk"
"$build_tools/apksigner" verify "$apk"
echo "Built $apk"
