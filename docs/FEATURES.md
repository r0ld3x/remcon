# Features

What remcon does, and where it does it. For how to use each part, see the
[user guide](USER_GUIDE.md).

## Touchpad

- Cursor movement with adjustable speed and acceleration
- Left, right and middle click by tapping, or with the buttons under the pad
- Drag by tapping twice, by holding, or with click lock
- Two-finger scrolling in both directions, with optional gliding and natural direction
- Pinch to zoom
- Swipes with two to five fingers, four and five finger taps, and four or five finger
  pinches, each assignable to an action, a media key or your own shortcut
- An app switcher that follows your fingers while you slide

## Keyboard

- Full on-screen keyboard with function keys, arrows and AltGr
- Ctrl, Shift, Alt and Super that apply once, lock, or hold
- Typing with the phone's own keyboard, for swipe typing and other languages
- One-tap shortcuts such as copy and paste, and your own key combinations

## Media and system

- Play or pause, next, previous, volume and mute
- Switch apps and desktops, overview, show desktop, screenshot, lock, close window
- Actions you can change or add on the laptop, including running a program

## Connection

- Pairing with a QR code or a six-digit PIN
- A list of saved laptops with their live state, and automatic reconnection
- The Android app finds the laptop again when its address changes
- Works on the phone's hotspot or shared Wi-Fi without internet, and from other networks
  through [Tailscale](NETWORK.md#connect-from-another-network)
- Emergency stop from the phone, the laptop's window or a terminal

## Platforms

The phone needs Android 8 or newer for the app, or Chrome.

| Session | Method | State |
|---|---|---|
| KDE Plasma, Wayland | RemoteDesktop portal | Tested on Plasma 6.8 |
| X11 | Enigo (XTEST) | Tested on an X server; scrolls in whole wheel notches |
| GNOME, Wayland | RemoteDesktop portal | Should work, not tested |
| Sway, Hyprland, river | Enigo (wlroots protocols) | Not tested |
| Other Wayland compositors | RemoteDesktop portal | Only if they provide that portal |
| Windows 10 and 11 | SendInput | Server tested under Wine only; not yet on a real Windows computer |

Known limits:

- **Wayland never allows silent control.** The desktop asks once and can revoke it at any
  time. The phone then shows "The laptop is not allowing input" with an Ask again button.
- **Enigo is not used on KDE and GNOME.** Its Wayland portal support waits at least 20 ms
  per event and asks for permission on every start, so remcon calls the portal itself.
- **`--backend x11` does not work inside a KDE Wayland session**, because KDE filters
  XWayland input. Leave the backend on `auto`.
- **Keys are positions on a US keyboard.** With another layout on the laptop, some keys
  print other characters than shown. "Type with phone keyboard" sends characters instead,
  though on Wayland only those your laptop's layout can produce.
- **Three and four finger swipes send shortcuts.** They do not follow the finger as on a
  built-in touchpad.
- **Windows ignores input sent to programs run as administrator**, unless remcon runs as
  administrator too.
- **Lock screen, login screen and administrator prompts** may refuse remote input,
  depending on the desktop.
