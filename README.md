# remcon

[![Release](https://github.com/r0ld3x/remcon/actions/workflows/release.yml/badge.svg)](https://github.com/r0ld3x/remcon/actions/workflows/release.yml)

Use an Android phone as a wireless touchpad, mouse and keyboard for a Linux or Windows laptop.
The phone is the hotspot, the laptop joins it, and nothing needs the internet.

![The touchpad, keyboard, media and system screens on a phone](docs/images/phone.png)

## Features

- **Touchpad** with tapping, dragging, scrolling, zooming and two- to five-finger gestures
- **Keyboard** with modifiers, function keys, shortcuts, and your phone's own keyboard
- **Media and system controls** that you can change and extend
- **Android app or just Chrome:** both use the same interface
- **Linux and Windows,** with a desktop window or as a terminal command
- **Paired devices only,** with a QR code or PIN, and an emergency stop

The [feature list](docs/FEATURES.md) has the details and what works on which desktop.

## Start

1. **Download it** from [Releases](https://github.com/r0ld3x/remcon/releases/latest):

   | For | File |
   |---|---|
   | Android phone | `-android.apk` |
   | Windows 10 and 11 | `_x64-setup.exe` |
   | Any Linux | `.AppImage`: make it executable and open it |
   | Arch, EndeavourOS, Manjaro | `.pkg.tar.zst` |
   | Arch, without installing | `remcon` (terminal) or `remcon-desktop` (window) |
   | Debian, Ubuntu, Mint | `.deb` |
   | Fedora, openSUSE | `.rpm` |

2. **Turn on the phone's hotspot** and join it from the laptop.
3. **Open remcon** on the laptop. If it says the firewall blocks phones, press **Let phones
   connect**. On Windows, allow **public** networks when it asks.
4. **Scan the code** with the remcon app, or with the phone's camera to use Chrome.
5. **Approve remote control** when KDE or GNOME asks on the laptop, the first time.

If the phone cannot connect, see [When the phone cannot connect](docs/NETWORK.md#when-the-phone-cannot-connect).

## How the project is organized

| Folder | What it is |
|---|---|
| [`backend/`](backend) | The server on the laptop, in Rust: connections, pairing, security, input |
| [`frontend/web/`](frontend/web) | The phone's interface: plain HTML, CSS and JavaScript, no build step |
| [`frontend/android/`](frontend/android) | The Android app around that interface (Tauri) |
| [`frontend/desktop/`](frontend/desktop) | The laptop's window (Tauri) |
| [`frontend/tests/`](frontend/tests) | Tests for the interfaces |
| [`packaging/`](packaging) | Packages for Arch, Debian, Fedora and Windows |
| [`docs/`](docs) | Documentation |

## Documentation

| Read | To |
|---|---|
| [Installing](docs/INSTALL.md) | Install, build and remove remcon |
| [User guide](docs/USER_GUIDE.md) | Learn the gestures, commands and settings |
| [Features](docs/FEATURES.md) | See what works where, and known limits |
| [Network](docs/NETWORK.md) | Fix connections, or connect from elsewhere |
| [Architecture](docs/ARCHITECTURE.md) | Understand how it is built |
| [Protocol](docs/PROTOCOL.md) | Write another client |
| [Contributing](CONTRIBUTING.md) | Set up, test and send changes |
| [Releasing](docs/RELEASING.md) | Publish a new version |
| [Security](SECURITY.md) | Know the protections and report a problem |
| [Changelog](CHANGELOG.md) | See what changed |

## License

[MIT](LICENSE)
