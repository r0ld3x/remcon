/** Decide what the main area says. `null` means: show the pairing code. */
export function describe(s, error) {
  if (error) {
    return { state: 'error', status: 'remcon is not running', title: "remcon isn't running", text: error, button: 'Start remcon', action: 'retry' };
  }
  if (s.paused) {
    return { state: 'stopped', status: 'Control is stopped', title: 'Control is stopped', text: 'No phone can move the mouse or type until you allow it again.', button: 'Allow control', action: 'resume' };
  }
  const input = s.input?.status;
  if (input === 'pending') {
    return { state: 'waiting', status: 'Waiting for your approval', title: 'Approve remote control', text: 'Your desktop is asking whether remcon may control the mouse and keyboard. Choose Allow or Share.' };
  }
  if (input === 'unavailable') {
    return { state: 'error', status: 'Mouse and keyboard access is off', title: "remcon can't use the mouse and keyboard", text: s.input.message, button: 'Ask again', action: 'resume' };
  }
  if (!s.addresses.length) {
    return { state: 'waiting', status: 'No local network', title: "Join your phone's hotspot", text: 'Turn on the hotspot on your phone, then connect this computer to its Wi-Fi.' };
  }
  const connected = s.phone && { state: 'connected', status: `${s.phone} is connected` };
  if (s.code) return { state: 'waiting', status: 'Ready to pair', ...connected, code: true };
  if (connected) {
    return { ...connected, title: 'Your phone is the touchpad', text: 'You can minimise this window. Stop control releases everything and disconnects the phone.' };
  }
  return s.devices.length
    ? { state: 'waiting', status: 'Waiting for your phone', title: 'Open remcon on your phone', text: `A paired phone connects by itself. The address is ${s.addresses[0]}.` }
    : { state: 'waiting', status: 'Ready to pair', title: 'Pair your phone', text: 'Show a code, then scan it with your phone.', button: 'Show pairing code', action: 'pair' };
}

/** An SVG path with one rectangle per run of dark modules. */
export function qrPath({ size, modules }) {
  let path = '';
  for (let y = 0; y < size; y++) {
    const row = modules.slice(y * size, (y + 1) * size);
    for (const run of row.matchAll(/1+/g)) path += `M${run.index} ${y}h${run[0].length}v1h-${run[0].length}z`;
  }
  return path;
}
