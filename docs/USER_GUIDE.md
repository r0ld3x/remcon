# User guide

How to use remcon once it is [installed](INSTALL.md) and your phone is paired.

## On the phone

| Do this | To get |
|---|---|
| Move one finger | Move the cursor |
| Tap, tap twice | Click, double-click |
| Tap with two or three fingers | Right-click, middle-click |
| Tap, then touch again and move | Drag |
| Press and hold, then move | Drag |
| Click lock | Keep the left button down until you tap |
| Move two fingers | Scroll either way |
| Flick two fingers left or right | Forward, back |
| Pinch two fingers | Zoom (Ctrl + wheel) |
| Swipe three fingers left or right | Switch apps; keep sliding to choose, lift to open |
| Swipe three fingers up, down | Overview, show desktop |
| Swipe four fingers left or right | Change desktop |
| Swipe four fingers up or down | Volume; keep sliding for more |
| Pinch in, spread out with four or five fingers | Overview, show desktop |
| Swipe five fingers left, right, up, down | Next track, previous track, play or pause, mute |

Swipes, flicks and four or five finger taps can do something else: choose it in Settings.

The app opens with your laptops: tap one to connect. Android's back gesture closes whatever
is on top, first an open panel, then the touchpad, and never disconnects; use Disconnect in
the list for that. Start touchpad movements a little inside the left and right edges, since
swipes from the very edge belong to Android.

On the keyboard, tap Ctrl, Shift, Alt or Super once to use it for the next key, tap twice
to lock it, or hold it while pressing others. "Type with phone keyboard" allows swipe
typing, suggestions and any language.

Some phones, OnePlus among them, use a three-finger swipe for screenshots, and the app never
sees it. Search the phone's settings for "three-finger" to turn it off, or use four fingers.

## On the laptop

The window shows the pairing code and everything below. If a server is already running, it
controls that one. Tick "Keep running when I close this window" to leave it in the tray;
opening remcon again brings the window back.

In a terminal, on Linux or with `remcon-cli.exe` on Windows:

| Command | Does |
|---|---|
| `remcon` | Run the server |
| `remcon pair` | Show a new pairing code |
| `remcon status` | Show the connected phone, input access and addresses |
| `remcon panic` | Emergency stop: release everything, disconnect, refuse control |
| `remcon resume` | Allow control again |
| `remcon devices` | List paired phones; `--remove ID` unpairs one |
| `remcon doctor` | Check network, firewall and input |
| `remcon open-firewall` | Let phones through the firewall, after asking for your password |

Bind `remcon panic` to a global shortcut to have a kill switch at hand. System > Stop
control on the phone does the same.

Settings go in `~/.config/remcon/config.toml`, or `%APPDATA%\remcon\config.toml`; see
[packaging/config.example.toml](../packaging/config.example.toml). It can change what each
system action does, or add actions that run a program.
