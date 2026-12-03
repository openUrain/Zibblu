#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

npm run tauri -- android init --ci --skip-targets-install
project=src-tauri/gen/android/app
native=src-tauri/android
install -m 644 "$native"/*.kt "$project/src/main/java/com/zibblu/android/"
install -m 644 "$native/AndroidManifest.xml" "$project/src/main/AndroidManifest.xml"
install -m 644 "$native/file_paths.xml" "$project/src/main/res/xml/file_paths.xml"
icons=$(mktemp -d)
trap 'rm -r -- "$icons"' EXIT
npm run tauri -- icon src-tauri/icons/icon.png --output "$icons"
cp -R "$icons/android/." "$project/src/main/res/"
# Use the stable SDK available to the Android build and keep the Gradle output reproducible.
sed -i -E 's/(compileSdk|targetSdk) = [0-9]+/\1 = 36/' "$project/build.gradle.kts"
