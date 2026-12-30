#!/usr/bin/env bash
# Build remcon and its window into dist/, and add it to the application menu. Needs no root.
# Usage: ./install.sh [--service]    --service runs it without a window, from login on
set -euo pipefail
cd "$(dirname "$0")"

cargo build --release --locked -p remcon -p remcon-desktop
install -Dm755 target/release/remcon target/release/remcon-desktop -t dist

data="${XDG_DATA_HOME:-$HOME/.local/share}"
mkdir -p "$data/applications"
install -Dm644 frontend/web/icon.svg "$data/icons/hicolor/scalable/apps/remcon.svg"
# The desktop portal only accepts an app whose program it can find, so give the full path.
sed "s|^Exec=.*|Exec=$PWD/dist/remcon-desktop|" packaging/dev.remcon.Server.desktop \
  > "$data/applications/dev.remcon.Server.desktop"

if [[ "${1:-}" == --service ]]; then
  units="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
  mkdir -p "$units"
  sed "s|^ExecStart=.*|ExecStart=$PWD/dist/remcon|" packaging/remcon.service > "$units/remcon.service"
  systemctl --user daemon-reload
  systemctl --user enable --now remcon.service
  echo "remcon now starts with your desktop. Pair a phone with: dist/remcon pair"
fi

echo "Built dist/remcon and dist/remcon-desktop. Open remcon from your application menu,"
echo "or run dist/remcon in a terminal. Keep this folder where it is."
dist/remcon doctor
