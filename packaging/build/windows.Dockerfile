# Builds the Windows programs and installer. Tauri needs the NSIS of Debian 13, and its
# packager looks for the Linux tray library even when it does not use it.
FROM rust:1-trixie
RUN apt-get update && apt-get install -y --no-install-recommends \
      gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 nsis nodejs npm file \
      pkg-config libayatana-appindicator3-dev \
    && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-pc-windows-gnu && npm install -g @tauri-apps/cli@2.13.1
