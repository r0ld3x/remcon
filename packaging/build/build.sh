#!/usr/bin/env bash
# Build packages into dist/, in containers.
# Usage: packaging/build/build.sh [linux] [arch] [windows]
#   linux    .deb, .rpm, an AppImage for any distribution, and the plain command as .tar.gz
#   arch     pacman package, and the programs themselves: remcon and remcon-desktop
#   windows  installer, and the plain command as .exe
set -euo pipefail
cd "$(dirname "$0")/../.."
wanted=("$@")
[[ ${#wanted[@]} -gt 0 ]] || wanted=(linux arch windows)
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml)"

# run NAME FOLDER SCRIPT: a script in the container, as this user, with its own caches.
run() {
  local home=target/container/home
  [[ $1 == arch ]] && home=target/container/arch
  mkdir -p dist "$home"
  docker build --network host -t "remcon-build-$1" - < "packaging/build/$1.Dockerfile"
  docker run --rm --network host --user "$(id -u):$(id -g)" -v "$PWD:/src" -w "/src/$2" \
    -e HOME="/src/$home" -e CARGO_HOME="/src/$home/cargo" -e VERSION="$version" \
    -e CARGO_TARGET_DIR="/src/${home%/home}" -e CARGO_BUILD_JOBS="${JOBS:-4}" \
    -e APPIMAGE_EXTRACT_AND_RUN=1 "remcon-build-$1" bash -euc "$3"
}

for system in "${wanted[@]}"; do
  case $system in
    linux)
      rm -rf target/container/release/bundle
      run linux frontend/desktop '
        cargo build --release --locked -p remcon
        tauri build --ci --bundles deb,rpm,appimage -- --locked
        folder="remcon-$VERSION-linux-x86_64"
        cd /src/target/container
        rm -rf "$folder" && mkdir "$folder"
        cp release/remcon /src/packaging/config.example.toml /src/LICENSE "$folder"
        tar --owner=0 --group=0 -czf "/src/dist/$folder.tar.gz" "$folder"'
      cp target/container/release/bundle/{deb/*.deb,rpm/*.rpm} dist/
      cp target/container/release/bundle/appimage/*.AppImage "dist/remcon-$version-x86_64.AppImage"
      ;;
    arch)
      run arch packaging/arch \
        'BUILDDIR=/src/target/container/arch/pkg PKGDEST=/src/dist makepkg -f --nodeps'
      install -m755 target/container/arch/release/{remcon,remcon-desktop} -t dist
      ;;
    windows)
      rm -rf target/container/x86_64-pc-windows-gnu/release/bundle
      run windows frontend/desktop '
        cargo build --release --locked -p remcon --target x86_64-pc-windows-gnu
        tauri build --ci --target x86_64-pc-windows-gnu --bundles nsis -- --locked'
      cp target/container/x86_64-pc-windows-gnu/release/bundle/nsis/*-setup.exe dist/
      cp target/container/x86_64-pc-windows-gnu/release/remcon.exe dist/remcon-cli.exe
      ;;
    *) echo "unknown system: $system" >&2; exit 1 ;;
  esac
done
ls -lh dist
