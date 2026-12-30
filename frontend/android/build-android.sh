#!/usr/bin/env bash
# Build the Android app. Usage: build-android.sh [--debug] [aarch64|armv7|x86_64 ...]
set -euo pipefail
cd "$(dirname "$0")"

export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
if [[ -z "${NDK_HOME:-}" ]]; then
  NDK_HOME="$(find "$ANDROID_HOME/ndk" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort -V | tail -1)"
  export NDK_HOME
fi
[[ -d "$NDK_HOME" ]] || { echo "No Android NDK under $ANDROID_HOME/ndk; see docs/INSTALL.md" >&2; exit 1; }
if [[ -z "${JAVA_HOME:-}" && -d /usr/lib/jvm/java-21-openjdk ]]; then
  export JAVA_HOME=/usr/lib/jvm/java-21-openjdk
fi

mode=release
flags=()
if [[ "${1:-}" == --debug ]]; then mode=debug; flags+=(--debug); shift; fi
targets=("$@")
[[ ${#targets[@]} -gt 0 ]] || targets=(aarch64)
for t in "${targets[@]}"; do rustup target add "$([[ $t == armv7 ]] && echo armv7-linux-androideabi || echo "$t-linux-android")" >/dev/null; done

[[ -d node_modules ]] || npm install --no-audit --no-fund
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' ../../Cargo.toml)"
npx tauri android build --apk --ci --config "{\"version\":\"$version\"}" "${flags[@]}" --target "${targets[@]}"

mkdir -p ../../dist
cp "src-tauri/gen/android/app/build/outputs/apk/universal/$mode/app-universal-$mode.apk" "../../dist/remcon-$mode.apk"
echo "Built dist/remcon-$mode.apk"
