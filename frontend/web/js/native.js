// The few things the Android app can do that a web page cannot.

const invoke = window.__TAURI__?.core?.invoke;
export const isApp = Boolean(invoke) && /android|iphone|ipad/i.test(navigator.userAgent);

/** Laptops on this network, plus those answering at the given Tailscale addresses. */
export const discover = (port, away = []) => invoke('discover', { port, away });

let cancelled = false;

/** Scan a QR code. Resolves to its text, or null when cancelled. */
export async function scan() {
  const plugin = (command, args) => invoke(`plugin:barcode-scanner|${command}`, args);
  let { camera } = await plugin('check_permissions');
  if (camera !== 'granted') ({ camera } = await plugin('request_permissions'));
  if (camera !== 'granted') {
    throw new Error('Allow camera access for remcon in Android settings, or enter the address and PIN.');
  }
  cancelled = false;
  try {
    const { content } = await plugin('scan', { formats: ['QR_CODE'], windowed: true, cameraDirection: 'back' });
    return content;
  } catch (error) {
    if (cancelled) return null;
    throw error;
  }
}

export async function cancelScan() {
  cancelled = true;
  // Fails when the scan has already ended, which is just as good.
  await invoke('plugin:barcode-scanner|cancel').catch(() => {});
}
