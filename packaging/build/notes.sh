#!/usr/bin/env bash
# Print the release notes for a version: which file to take, then its changelog entry.
set -euo pipefail
cd "$(dirname "$0")/../.."
v="$1"
cat <<EOF
| For | Download |
|---|---|
| Android phone | \`remcon-$v-android.apk\` |
| Windows 10 and 11 | \`remcon_${v}_x64-setup.exe\` |
| Any Linux | \`remcon-$v-x86_64.AppImage\`: make it executable and open it |
| Arch, EndeavourOS, Manjaro | \`remcon-$v-1-x86_64.pkg.tar.zst\` |
| Arch, without installing | \`remcon\` (terminal) or \`remcon-desktop\` (window): make it executable and run it |
| Debian, Ubuntu, Mint | \`remcon_${v}_amd64.deb\` |
| Fedora, openSUSE | \`remcon-$v-1.x86_64.rpm\` |
| Terminal only | \`remcon-$v-linux-x86_64.tar.gz\`, \`remcon-$v-cli.exe\` |

Computers need a 64-bit Intel or AMD processor. The installers are not signed, so Windows and
Android ask before opening them.

## Changes

EOF
awk -v h="## $v" '$0 == h {on = 1; next} /^## / {on = 0} on' CHANGELOG.md | sed '/./,$!d'
