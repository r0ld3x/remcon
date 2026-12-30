#!/usr/bin/env bash
# Stop when an APK has the wrong version or key, since phones would refuse it as an update.
# Usage: check-apk.sh APK VERSION [KEYSTORE PASSWORD]
set -euo pipefail
tools="$(find "${ANDROID_HOME:-$HOME/Android/Sdk}/build-tools" -mindepth 1 -maxdepth 1 | sort -V | tail -1)"
found="$("$tools/aapt2" dump badging "$1" | sed -n "s/^package:.* versionName='\([^']*\)'.*/\1/p")"
[[ "$found" == "$2" ]] || { echo "The app says version $found instead of $2" >&2; exit 1; }
if [[ -n "${3:-}" ]]; then
  signed="$("$tools/apksigner" verify --print-certs "$1" | sed -n 's/.*certificate SHA-256 digest: //p' | head -1)"
  key="$(keytool -exportcert -keystore "$3" -storepass "$4" -alias androiddebugkey | sha256sum | cut -d' ' -f1)"
  [[ "$signed" == "$key" ]] || { echo "The app is signed with another key than $3" >&2; exit 1; }
fi
echo "$1: version $found${3:+, signed with the given key}"
