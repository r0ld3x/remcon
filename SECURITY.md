# Security

remcon can control a computer's mouse and keyboard, so security reports are taken seriously.

## Reporting a problem

Please do not open a public issue for a vulnerability. Use **Security > Report a
vulnerability** on the repository's GitHub page, and include the version, your system, and
the steps to reproduce it.

Only the latest version gets fixes.

## How remcon protects your laptop

- A phone must pair with a QR code or a six-digit PIN. A code works once and expires after
  10 minutes; wrong guesses lock the sender out for a minute, and ten close pairing.
- Each phone gets its own key. It is never sent: both sides prove they have it by HMAC over
  fresh random values, so a recorded login is useless and a fake laptop is noticed.
- Only devices directly on the laptop's own Wi-Fi or Ethernet network, or on your own
  Tailscale network if you use one, are answered. Containers, other VPNs, routed networks and
  the internet are refused. IPv6 is not used. Setting `interface = "wlan0"` turns Tailscale off.
- Held keys and buttons are released on disconnect, or after 2 seconds of silence.
- **On a local network, traffic is not encrypted beyond the Wi-Fi's own encryption**
  (Tailscale always encrypts). Someone who has
  joined your hotspot could, with effort, read what you type. Use a WPA2 or WPA3 password,
  do not share it, and prefer the QR code to the PIN: a recorded PIN pairing can be cracked.
