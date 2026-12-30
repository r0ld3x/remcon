# Installing

Ready-made files for every system are on the
[releases page](https://github.com/r0ld3x/remcon/releases/latest). They need a 64-bit Intel or
AMD processor. This page also explains how to build remcon yourself.

## Any Linux: the AppImage

One file that brings what it needs, for distributions from 2023 on. Make it executable, in
your file manager's properties or with:

```bash
chmod +x remcon-*.AppImage
```

Then open it. It adds itself to the application menu, so keep the file where it is.

## Arch Linux, EndeavourOS, Manjaro

Install the downloaded package:

```bash
sudo pacman -U remcon-*.pkg.tar.zst
```

### Or run the program directly

Download `remcon` for the terminal, or `remcon-desktop` for the window. Nothing gets installed:

```bash
chmod +x remcon && ./remcon
```

`remcon-desktop` needs `webkit2gtk-4.1`, which the package would bring along.

### Build it yourself

```bash
sudo pacman -S --needed base-devel rustup libxkbcommon xdg-desktop-portal webkit2gtk-4.1 libayatana-appindicator
```

Add the portal for your desktop: `xdg-desktop-portal-kde` or `xdg-desktop-portal-gnome`.
Then, if you have no Rust toolchain yet:

```bash
rustup default stable
```

Rust 1.88 or newer is needed. Build it, without root:

```bash
./install.sh
```

This puts the programs in `dist/remcon` and `dist/remcon-desktop`, and adds remcon to your
application menu. Where these docs say `remcon`, run `dist/remcon`. The menu entry points
into this folder, so run `./install.sh` again if you move it.

Or build a pacman package, which installs for everyone and puts `remcon` on your path:

```bash
cd packaging/arch && makepkg -si
```

To start remcon with your desktop, tick "Start when I log in" in its window. To run it as a
service without a window instead, use `./install.sh --service`. A service has no
terminal, so show the pairing code with `remcon pair` and read its log with
`journalctl --user -u remcon`.

### Open the firewall

EndeavourOS and Fedora enable firewalld, which blocks the phone. Press **Let phones connect**
in the window, or run `remcon open-firewall`; both ask for your password. By hand it is usually:

```bash
sudo firewall-cmd --permanent --zone=public --add-port=47800/tcp && sudo firewall-cmd --reload
```

With ufw:

```bash
sudo ufw allow 47800/tcp
```

## Other Linux distributions

Install the downloaded `.deb` (Debian 12, Ubuntu 24.04 or newer) or `.rpm` (Fedora, openSUSE):

```bash
sudo apt install ./remcon_*_amd64.deb
```

```bash
sudo dnf install ./remcon-*.x86_64.rpm
```

## Windows

Run the downloaded `-setup.exe`. It installs for your user, without administrator rights,
and fetches Microsoft's WebView2 if the computer does not have it, which needs the internet
once. The installer is not signed, so SmartScreen warns about it: choose More info, then Run
anyway.

The first time, Windows asks whether remcon may use the network. Tick **public networks**. If
you missed the question, open "Phone can't connect?" in the window and press **Let phones
connect**. By hand, in a terminal opened as administrator:

```
netsh advfirewall firewall add rule name=remcon dir=in action=allow protocol=TCP localport=47800
```

The `-cli.exe` is the same server for a terminal, with commands such as `pair` and `status`.

## Building the installers

With Docker running, this builds the Linux, Arch and Windows files into `dist/`:

```bash
packaging/build/build.sh
```

## Phone

Download the `-android.apk` on the phone and open it, or use USB debugging:

```bash
adb install -r remcon-*-android.apk
```

Android warns about apps from outside the Play Store. The app asks for the camera only when
you scan a code.

The app needs Android 8 or newer. Compared with Chrome it also finds the laptop again when
its address changes, scans codes itself, and keeps the screen on.

## Building the Android app

Needed: Node.js, JDK 21, and the Android SDK with a platform, build tools and an NDK
(Android Studio > SDK Manager > SDK Tools). The script looks in `~/Android/Sdk` unless
`ANDROID_HOME` and `NDK_HOME` are set.

```bash
frontend/android/build-android.sh
```

This builds for 64-bit ARM, which covers current phones. For others, name the targets, as in
`frontend/android/build-android.sh aarch64 armv7`. Add `--debug` first for a debug build.

The APK is signed with this computer's Android debug key. That is fine for your own phone,
but an update signed on another computer will not install over it. For a permanent key,
create `frontend/android/src-tauri/gen/android/keystore.properties`:

```properties
storeFile=/path/to/keystore.jks
password=...
keyAlias=...
```

## Removing

```bash
systemctl --user disable --now remcon
```

Then delete this folder,
`~/.local/share/applications/dev.remcon.Server.desktop`,
`~/.local/share/icons/hicolor/scalable/apps/remcon.svg`, `~/.config/remcon`,
`~/.config/autostart/remcon.desktop` and `~/.local/state/remcon`.
