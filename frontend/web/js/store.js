// Settings and paired laptops, kept on this phone.

import { DEFAULTS as GESTURE_DEFAULTS } from './gestures.js';

export const DEFAULTS = {
  ...GESTURE_DEFAULTS,
  theme: 'auto',
  haptics: true,
  pinchZoom: true,
  gestures: {
    '2-left': 'action:browser_forward',
    '2-right': 'action:browser_back',
    '3-up': 'action:overview',
    '3-down': 'action:show_desktop',
    '3-left': 'switch:apps',
    '3-right': 'switch:apps',
    '4-up': 'media:volume_up',
    '4-down': 'media:volume_down',
    '4-left': 'action:desktop_right',
    '4-right': 'action:desktop_left',
    '4-tap': 'none',
    '4-in': 'action:overview',
    '4-out': 'action:show_desktop',
    '5-up': 'media:play_pause',
    '5-down': 'media:mute',
    '5-left': 'media:next',
    '5-right': 'media:previous',
    '5-tap': 'none',
  },
  shortcuts: [],
};

function read(key, fallback) {
  try {
    return JSON.parse(localStorage.getItem(key)) ?? fallback;
  } catch {
    return fallback;
  }
}

function write(key, value) {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Private browsing: everything still works until the page closes.
  }
}

const saved = read('remcon.settings', {});
// Version 1 only knew single steps for the three-finger defaults.
if (!saved.version && saved.gestures?.['3-left'] === 'action:app_next' && saved.gestures['3-right'] === 'action:app_previous') {
  delete saved.gestures['3-left'];
  delete saved.gestures['3-right'];
}
export const settings = { ...DEFAULTS, ...saved, version: 2, gestures: { ...DEFAULTS.gestures, ...saved.gestures } };
export const saveSettings = () => write('remcon.settings', settings);

let laptops = read('remcon.laptops', []);
export const allLaptops = () => laptops;
export const lastLaptop = () => laptops[0] ?? null;

/** Save a laptop as the most recently used one. */
export function rememberLaptop(laptop) {
  laptops = [laptop, ...laptops.filter((l) => l.serverId !== laptop.serverId)];
  write('remcon.laptops', laptops);
}

export function forgetLaptop(serverId) {
  laptops = laptops.filter((l) => l.serverId !== serverId);
  write('remcon.laptops', laptops);
}
