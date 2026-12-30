# Connect from another network

An address such as `192.168.43.10` or `172.17.90.20` exists only inside the hotspot or
Wi-Fi that gave it out. From any other network the page waits and times out, whatever the
firewall says. Opening a router port does not help either: mobile carriers do not pass
incoming connections on, and remcon refuses the public internet on purpose.

[Tailscale](https://tailscale.com) gives the laptop a second address, `100.x.y.z`, that your
own devices reach from anywhere. It encrypts the traffic, and the laptop stays invisible to
everyone else.

1. On the laptop, install it and sign in with the link it prints. On Arch:

   ```bash
   sudo pacman -S tailscale
   ```

   ```bash
   sudo systemctl enable --now tailscaled
   ```

   ```bash
   sudo tailscale up
   ```

   For other systems, see <https://tailscale.com/download>.
2. On the phone, install Tailscale from the Play Store, sign in to the same account and turn
   it on.
3. Connect the remcon app once on the hotspot. It learns the second address by itself, uses
   the hotspot when it can and Tailscale otherwise. In Chrome, open
   `http://100.x.y.z:47800` instead and pair there. `remcon status` shows the address.

The laptop needs its own internet connection. If it is online only through your phone's
hotspot, it goes offline when the phone leaves.

**Someone else** can use it too: share the laptop with them from Tailscale's admin page
("Share"), then give them the address and a PIN. Whoever pairs can control the mouse and
keyboard completely, until you remove them with `remcon devices --remove ID`. Only one device
is in control at a time.

# When the phone cannot connect

Start on the laptop. It checks the usual causes:

```bash
remcon doctor
```

Then try the address it shows, such as `http://192.168.43.10:47800`, in Chrome on the
phone. What you see tells you where the problem is.

## The page does not load

1. **Firewall.** The most common cause, and the browser just waits until it gives up. Run
   the command from `remcon doctor`.
2. **Different networks.** The laptop must have joined this phone's hotspot. The phone's own
   Wi-Fi and mobile data do not matter.
3. **Wrong address.** Hotspots hand out a new address now and then, and recent Android
   versions change the whole range each time. Use the address `remcon` shows now. The
   phone's address, which is the laptop's gateway, is never the right one.
4. **A VPN on the phone** may capture local traffic. Turn it off, or allow local network
   access in its settings.
5. **Client isolation.** Some phones and carriers stop hotspot clients from being reached.
   Most only separate clients from each other, which does not affect remcon because the
   phone is the hotspot itself. To test, stop the firewall for a moment
   (`sudo systemctl stop firewalld`, and `start` again after). If the page still does not
   load, use USB tethering: connect the cable, turn on USB tethering, and use the new address
   from `remcon doctor`.
6. **Another device as the hotspot.** If both the phone and the laptop are clients of a
   router or a third phone, isolation there does block them. Use this phone's hotspot.

## The page says "remcon only accepts devices on the local network or your Tailscale network"

The connection came through a router, another VPN or a container. Connect directly to the
hotspot, or use Tailscale as above.
If the laptop has several networks, set `interface = "wlan0"` in the configuration.

## remcon shows the wrong address

Wi-Fi comes first, then the network with the default route. Docker, VM and VPN
networks are ignored, and Tailscale comes last. Choose one yourself with `interface = "..."`.

A hotspot may use a range that Docker also uses, such as 172.17.x.x. That usually works,
because the hotspot's range is more specific. If the laptop has no internet or the phone gets
no answer, move Docker with `default-address-pools` in `/etc/docker/daemon.json`.

## It connects, but nothing moves

- **"Look at your laptop":** approve the desktop's request there.
- **"The laptop is not allowing input":** tap Ask again. If no request appears, check that
  the portal runs: `systemctl --user status xdg-desktop-portal`.
- **"Control is stopped":** run `remcon resume`.

## It keeps reconnecting

- Exclude remcon (or Chrome) from the phone's battery optimization.
- Wi-Fi power saving on the laptop can add delay. To turn it off until the next restart:
  `sudo iw dev wlan0 set power_save off`.

The number next to the laptop's name is the round trip in milliseconds. On a 5 GHz hotspot
it is usually below 10. If it is much higher, set the hotspot to 5 GHz.

In Chrome, the pairing belongs to one address. When the laptop's address changes, Chrome
asks for a new pairing. The app does not have this limit.
