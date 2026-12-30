#!/usr/bin/env bash
# Builds dist-android/tailsend.apk, and tailsend.aab for Google Play. The target defaults to 64-bit ARM phones.
#   scripts/build-android.sh [aarch64-linux-android | x86_64-linux-android]
# It is signed with KEYSTORE and KEYSTORE_PASSWORD when both are set, else with the debug key.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${ANDROID_HOME:?set ANDROID_HOME to the Android SDK}"
target=${1:-aarch64-linux-android}

project=target/dx/tailsend/release/android/app
resources() {
  mkdir -p "$project/app/src/main/res"
  cp -r crates/app/android/res/. "$project/app/src/main/res/"
}

# dx needs our resources to compile, then writes its own icon over ours, so they go in twice.
resources
# A library left by a build for another processor would be packed as well.
rm -rf "$project/app/src/main/jniLibs"
(cd crates/app && dx build --platform android --features mobile --release --target "$target")
resources
rm -f "$project"/app/src/main/res/mipmap-*dpi/ic_launcher.webp
# Libraries bring files for every processor. With them the app would be offered to phones it cannot run on.
abi=arm64-v8a
[[ $target == x86_64-* ]] && abi=x86_64
sed -i "s/versionCode = 1$/versionCode = $(git rev-list --count HEAD)\n        ndk { abiFilters += \"$abi\" }/" "$project/app/build.gradle.kts"
grep -q "abiFilters" "$project/app/build.gradle.kts"
(cd "$project" && ./gradlew --quiet assembleRelease bundleRelease)

tools=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
mkdir -p dist-android
"$tools/zipalign" -f -P 16 4 "$project/app/build/outputs/apk/release/app-release-unsigned.apk" dist-android/tailsend.apk
if [[ -n "${KEYSTORE:-}" && -n "${KEYSTORE_PASSWORD:-}" ]]; then
  "$tools/apksigner" sign --ks "$KEYSTORE" --ks-pass env:KEYSTORE_PASSWORD dist-android/tailsend.apk
  cp "$project/app/build/outputs/bundle/release/app-release.aab" dist-android/tailsend.aab
  name=$(keytool -list -keystore "$KEYSTORE" -storepass:env KEYSTORE_PASSWORD | sed -n 's/, .*PrivateKeyEntry.*//p')
  jarsigner -keystore "$KEYSTORE" -storepass:env KEYSTORE_PASSWORD dist-android/tailsend.aab "$name" > /dev/null
else
  echo "KEYSTORE is not set, signing with the debug key" >&2
  "$tools/apksigner" sign --ks ~/.android/debug.keystore --ks-pass pass:android dist-android/tailsend.apk
fi
rm -f dist-android/*.idsig
ls -l dist-android
