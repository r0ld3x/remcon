# Builds the .deb and .rpm. Debian 12 keeps them usable on distributions from 2023 on.
FROM rust:1-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends \
      libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxkbcommon-dev \
      nodejs npm file xdg-utils \
    && rm -rf /var/lib/apt/lists/*
RUN npm install -g @tauri-apps/cli@2.13.1
