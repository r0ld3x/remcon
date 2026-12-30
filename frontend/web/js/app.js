// Wires the interface to the connection.

import { Gestures } from './gestures.js';
import { Keyboard } from './keyboard.js';
import { cancelScan, discover, isApp, scan } from './native.js';
import { Navigation } from './nav.js';
import { Connection, DEFAULT_PORT, isAway, parseAddress } from './net.js';
import { renderSettings } from './settings.js';
import { allLaptops, forgetLaptop, lastLaptop, rememberLaptop, settings } from './store.js';

const $ = (id) => document.getElementById(id);
const remote = $('remote');
const pad = $('pad');

let actions = [];
let input = { status: 'pending', message: '' };
let openPanel = null;
let stopped = null; // why we are not reconnecting on our own
let toastTimer;

function tick(ms = 8) {
  if (settings.haptics) navigator.vibrate?.(ms);
}

function toast(text) {
  $('toast').textContent = text;
  $('toast').hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { $('toast').hidden = true; }, 3500);
}

const awayAddresses = (laptops) => laptops.map((l) => l.away).filter(Boolean);

const connection = new Connection({
  locate: isApp
    ? async (laptop) => {
      const found = (await discover(laptop.port, awayAddresses([laptop]))).find((l) => l.server_id === laptop.serverId);
      return found && { host: found.host, port: found.port };
    }
    : null,
});
const send = (event) => connection.send(event);

/* Touchpad */

const latched = { active: false };
const gestures = new Gestures(onGesture, settings);
let switching = false; // Alt is down while fingers slide through the open apps

/** Flicking either way with two fingers is a swipe only when something is assigned to it. */
function applyFlick() {
  gestures.settings.flick = ['2-left', '2-right'].some((g) => settings.gestures[g] !== 'none');
}
applyFlick();

function onGesture(event) {
  switch (event.type) {
    case 'move':
    case 'scroll':
      send(event);
      return;
    case 'down':
      // With click lock on, the button is already down; a tap ends the drag.
      if (latched.active) { setClickLock(false); return; }
      if (event.longPress) tick(25); else tick();
      pad.classList.add('pressed');
      markHolding(true);
      send({ type: 'button_down', button: event.button });
      return;
    case 'up':
      pad.classList.remove('pressed');
      markHolding(false);
      send({ type: 'button_up', button: event.button });
      keyboard.releaseArmed();
      return;
    case 'click':
      if (latched.active && event.button === 'left') { setClickLock(false); return; }
      tick();
      flashButton(event.button);
      send({ type: 'click', button: event.button });
      keyboard.releaseArmed();
      return;
    case 'zoom':
      if (settings.pinchZoom) send(event);
      return;
    case 'swipe':
      tick(16);
      swiped(settings.gestures[`${event.fingers}-${event.direction}`], event.direction);
      return;
    case 'slide':
      slide(settings.gestures[`${event.fingers}-${event.direction}`], event.direction);
      return;
    case 'swipe_end':
      stopSwitching();
      return;
    case 'tap':
      tick(16);
      trigger(settings.gestures[`${event.fingers}-tap`]);
      return;
    case 'squeeze':
      tick(16);
      trigger(settings.gestures[`4-${event.direction}`]);
      return;
    default:
  }
}

function swiped(target, direction) {
  if (target !== 'switch:apps') { trigger(target); return; }
  switching = send({ type: 'key_down', key: 'ALT' });
  if (switching) stepApp(direction);
}

/** Sliding on repeats what makes sense to repeat. */
function slide(target, direction) {
  if (switching) { tick(); stepApp(direction); }
  else if (target === 'media:volume_up' || target === 'media:volume_down') { tick(); trigger(target); }
}

function stepApp(direction) {
  const back = direction === 'left' || direction === 'up';
  send({ type: 'shortcut', keys: back ? ['SHIFT', 'TAB'] : ['TAB'] });
}

/** Letting go of Alt opens the chosen app. */
function stopSwitching() {
  if (!switching) return;
  switching = false;
  send({ type: 'key_up', key: 'ALT' });
}

function flashButton(button) {
  const element = document.querySelector(`[data-button=${button}]`);
  element.classList.add('down');
  setTimeout(() => element.classList.remove('down'), 120);
}

/** Run what a gesture or button is mapped to, such as "action:lock" or "media:next". */
function trigger(target = 'none') {
  const [kind, id] = target.split(':');
  if (kind === 'action') send({ type: 'action', id });
  else if (kind === 'media') send({ type: 'media', action: id });
  else if (kind === 'shortcut') {
    const shortcut = settings.shortcuts.find((s) => s.id === id);
    if (shortcut) send({ type: 'shortcut', keys: shortcut.keys });
  }
}

const contacts = new Map();

function drawContacts(points) {
  for (const { id, x, y } of points) {
    let dot = contacts.get(id);
    if (!dot) {
      dot = document.createElement('div');
      dot.className = 'contact';
      $('contacts').append(dot);
      contacts.set(id, dot);
    }
    dot.style.transform = `translate(${x}px, ${y}px)`;
  }
  const ids = new Set(points.map((p) => p.id));
  for (const [id, dot] of contacts) {
    if (ids.has(id)) continue;
    contacts.delete(id);
    dot.classList.add('gone');
    setTimeout(() => dot.remove(), 200);
  }
}

function markHolding(on) {
  for (const dot of contacts.values()) dot.classList.toggle('holding', on);
}

function touchPoints(event) {
  const box = pad.getBoundingClientRect();
  return Array.from(event.targetTouches, (t) => ({
    id: t.identifier, x: t.clientX - box.left, y: t.clientY - box.top,
  }));
}

function onTouch(phase) {
  return (event) => {
    if (event.target.closest('#padAction')) return;
    event.preventDefault();
    const points = phase === 'cancel' ? [] : touchPoints(event);
    drawContacts(points);
    if (phase === 'cancel') gestures.cancel();
    else gestures[phase](points, event.timeStamp);
  };
}
for (const [name, phase] of [['touchstart', 'start'], ['touchmove', 'move'], ['touchend', 'end'], ['touchcancel', 'cancel']]) {
  pad.addEventListener(name, onTouch(phase), { passive: false });
}
// A mouse also works, for trying the page on a computer.
pad.addEventListener('pointerdown', (event) => {
  if (event.pointerType !== 'mouse' || event.target.closest('#padAction')) return;
  pad.setPointerCapture(event.pointerId);
  const at = (e) => {
    const box = pad.getBoundingClientRect();
    return [{ id: -1, x: e.clientX - box.left, y: e.clientY - box.top }];
  };
  const move = (e) => { drawContacts(at(e)); gestures.move(at(e), e.timeStamp); };
  const up = (e) => {
    pad.removeEventListener('pointermove', move);
    drawContacts([]);
    gestures.end([], e.timeStamp);
  };
  drawContacts(at(event));
  gestures.start(at(event), event.timeStamp);
  pad.addEventListener('pointermove', move);
  pad.addEventListener('pointerup', up, { once: true });
});

/* Physical-style buttons and click lock */

for (const element of document.querySelectorAll('[data-button]')) {
  const { button } = element.dataset;
  let down = false;
  element.addEventListener('pointerdown', (event) => {
    event.preventDefault();
    if (button === 'left' && latched.active) { setClickLock(false); return; }
    if (down) return;
    down = true;
    element.setPointerCapture(event.pointerId);
    element.classList.add('down');
    tick(12);
    send({ type: 'button_down', button });
  });
  const release = () => {
    if (!down) return;
    down = false;
    element.classList.remove('down');
    send({ type: 'button_up', button });
    keyboard.releaseArmed();
  };
  element.addEventListener('pointerup', release);
  element.addEventListener('pointercancel', release);
  element.addEventListener('lostpointercapture', release);
  element.addEventListener('contextmenu', (event) => event.preventDefault());
  element.addEventListener('click', (event) => {
    if (event.detail === 0) send({ type: 'click', button });
  });
}

function setClickLock(on, tellLaptop = true) {
  if (latched.active === on) return;
  if (on && connection.state !== 'connected') return;
  latched.active = on;
  tick(on ? 25 : 12);
  $('clickLock').ariaPressed = String(on);
  document.querySelector('[data-button=left]').classList.toggle('latched', on);
  if (tellLaptop) send({ type: on ? 'button_down' : 'button_up', button: 'left' });
}
$('clickLock').addEventListener('click', () => setClickLock(!latched.active));

/* Panels */

const keyboard = new Keyboard({ send, tick });

function mediaPanel() {
  const grid = document.createElement('div');
  grid.className = 'media';
  for (const [action, icon, label] of [
    ['previous', 'previous', 'Previous track'], ['play_pause', 'play', 'Play or pause'], ['next', 'next', 'Next track'],
    ['volume_down', 'volume-down', 'Volume down'], ['mute', 'mute', 'Mute'], ['volume_up', 'volume-up', 'Volume up'],
  ]) {
    const button = document.createElement('button');
    button.type = 'button';
    button.ariaLabel = label;
    button.innerHTML = `<svg><use href="#i-${icon}"/></svg>`;
    const fire = () => { tick(); send({ type: 'media', action }); };
    if (action.startsWith('volume')) repeatWhileHeld(button, fire);
    else button.addEventListener('click', fire);
    grid.append(button);
  }
  return grid;
}

function repeatWhileHeld(button, fire) {
  let timer;
  const stop = () => clearTimeout(timer);
  button.addEventListener('pointerdown', (event) => {
    event.preventDefault();
    fire();
    const again = () => { fire(); timer = setTimeout(again, 110); };
    timer = setTimeout(again, 420);
  });
  for (const name of ['pointerup', 'pointercancel', 'pointerleave']) button.addEventListener(name, stop);
  button.addEventListener('click', (event) => { if (event.detail === 0) fire(); });
}

function systemPanel() {
  const grid = document.createElement('div');
  grid.className = 'actions';
  const add = (label, onClick) => {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = label;
    button.addEventListener('click', () => { tick(); onClick(button); });
    grid.append(button);
    return button;
  };
  for (const { id, label } of actions) add(label, () => trigger(`action:${id}`));
  for (const { id, label } of settings.shortcuts) add(label, () => trigger(`shortcut:${id}`));
  add('Stop control', (button) => {
    if (button.dataset.sure) { send({ type: 'panic' }); return; }
    button.dataset.sure = 'yes';
    button.textContent = 'Tap again to stop';
    setTimeout(() => { delete button.dataset.sure; button.textContent = 'Stop control'; }, 2500);
  }).className = 'stop';
  return grid;
}

function showPanel(name) {
  if (openPanel === 'keyboard' && name !== 'keyboard') keyboard.releaseAll();
  openPanel = name;
  const panel = $('panel');
  panel.hidden = !name;
  panel.replaceChildren(...(name === 'keyboard' ? [keyboard.element] : name === 'media' ? [mediaPanel()] : name === 'system' ? [systemPanel()] : []));
  for (const button of document.querySelectorAll('[data-panel]')) {
    button.ariaPressed = String(button.dataset.panel === name);
  }
}
for (const button of document.querySelectorAll('[data-panel]')) {
  button.addEventListener('click', () => {
    tick();
    const name = `panel:${button.dataset.panel}`;
    if (nav.top === name) nav.back();
    else if (openPanel) nav.replace(name);
    else nav.push(name);
  });
}

/* Screens. Back closes the top one; from the list of laptops it leaves the app. */

const screens = { home: $('home'), remote, connect: $('connect'), settings: $('settings') };
const nav = new Navigation(show);

function show(stack, before) {
  const top = stack.findLast((name) => name in screens);
  const last = before.findLast((name) => name in screens);
  for (const [name, element] of Object.entries(screens)) element.hidden = name !== top;

  const panel = top === 'remote' ? stack.find((name) => name.startsWith('panel:'))?.slice(6) ?? null : null;
  if (panel !== openPanel) showPanel(panel);
  // Closed while the camera was open, so stop it.
  if (before.includes('scan') && !stack.includes('scan')) cancelScan();
  if (top === last) return;

  if (last === 'remote') letGo();
  // Leaving in the middle of pairing gives it up.
  if (last === 'connect' && !stack.includes('remote') && !connection.laptop) connection.stop();
  if (top === 'connect') {
    connectError(null);
    $('pin').value = '';
    $('foundList').replaceChildren();
    // In a browser the page's own address is the laptop.
    if (isApp) $('address').value = '';
  }
  if (top === 'settings') {
    renderSettings($('settingsBody'), settingsHandlers);
    $('settingsBody').scrollTop = 0;
  }
  if (top === 'home') lookAround();
  renderLaptops();
}

/** Leave nothing pressed on the laptop. */
function letGo() {
  gestures.cancel();
  drawContacts([]);
  send({ type: 'release_all' });
  resetHeld();
}

for (const button of document.querySelectorAll('[data-open]')) {
  button.addEventListener('click', () => nav.push(button.dataset.open));
}
for (const button of document.querySelectorAll('[data-back]')) {
  button.addEventListener('click', () => (nav.top.startsWith('panel:') ? nav.home() : nav.back()));
}
$('link').addEventListener('click', () => nav.push('settings'));

/* The list of laptops */

const nearby = new Map(); // laptops that answered on this network, by id
let looked = false;
let confirming = null;
let laptopsShown = '';

function laptopState(laptop) {
  if (connection.laptop?.serverId === laptop.serverId) {
    if (connection.state === 'connected') return ['connected', 'Connected'];
    if (connection.state === 'connecting' && connection.attempt === 0) return ['waiting', 'Connecting'];
    if (connection.state !== 'idle') return ['waiting', 'Reconnecting'];
  }
  const place = nearby.get(laptop.serverId);
  if (place) return ['here', isAway(place.host) ? 'Ready to connect over Tailscale' : 'Ready to connect'];
  if (!looked) return ['off', laptop.host];
  return ['off', laptop.away ? 'Not found here or over Tailscale' : 'Not found on this network'];
}

function renderLaptops() {
  if (screens.home.hidden) return;
  const laptops = allLaptops();
  // Redrawing under a finger would lose the tap, so only do it for a change.
  const key = JSON.stringify([confirming, laptops.map((l) => [l.serverId, l.name, ...laptopState(l)])]);
  if (key === laptopsShown) return;
  laptopsShown = key;
  $('noLaptops').hidden = laptops.length > 0;
  $('laptops').replaceChildren(...laptops.map((laptop) => {
    const [state, text] = laptopState(laptop);
    const row = document.createElement('li');
    const open = document.createElement('button');
    open.type = 'button';
    open.className = 'laptop';
    open.innerHTML = '<i class="led" aria-hidden="true"></i><div><strong></strong><small></small></div>';
    open.firstChild.dataset.state = state;
    open.querySelector('strong').textContent = laptop.name;
    open.querySelector('small').textContent = text;
    open.addEventListener('click', () => { tick(); openLaptop(laptop); });

    const other = document.createElement('button');
    other.type = 'button';
    other.className = 'button';
    const active = state === 'connected' || state === 'waiting';
    const sure = confirming === laptop.serverId;
    other.textContent = active ? 'Disconnect' : sure ? 'Forget?' : 'Forget';
    other.ariaLabel = `${other.textContent} ${laptop.name}`;
    other.classList.toggle('sure', sure && !active);
    other.addEventListener('click', () => {
      tick();
      if (active) {
        stopped = null;
        connection.stop();
        lookAround();
      } else if (sure) {
        confirming = null;
        if (connection.laptop?.serverId === laptop.serverId) connection.laptop = null;
        forgetLaptop(laptop.serverId);
      } else {
        confirming = laptop.serverId;
        setTimeout(() => { confirming = null; renderLaptops(); }, 3000);
      }
      renderLaptops();
    });
    row.append(open, other);
    return row;
  }));
}

/** Show which saved laptops are here, for as long as the list is open. */
let looking;
async function lookAround() {
  clearTimeout(looking);
  if (!isApp || screens.home.hidden || document.hidden || !allLaptops().length) return;
  const ports = [...new Set(allLaptops().map((l) => l.port))];
  const found = (await Promise.all(ports.map((port) => (
    discover(port, awayAddresses(allLaptops().filter((l) => l.port === port))).catch(() => [])
  )))).flat();
  nearby.clear();
  for (const laptop of found) nearby.set(laptop.server_id, laptop);
  looked = true;
  renderLaptops();
  clearTimeout(looking);
  looking = setTimeout(lookAround, 6000);
}

function openLaptop(laptop) {
  const current = connection.laptop?.serverId === laptop.serverId && connection.state !== 'idle';
  if (!current) {
    const place = nearby.get(laptop.serverId);
    use(place ? { ...laptop, host: place.host, port: place.port } : laptop);
  }
  nav.push('remote');
}

const settingsHandlers = {
  actions: () => actions,
  changed(key) {
    Object.assign(gestures.settings, settings);
    applyFlick();
    if (key === 'theme') { window.themeChoice = settings.theme; window.applyTheme(settings.theme); }
    if (key === 'shortcuts' && openPanel === 'system') showPanel('system');
  },
};

/* Connecting */

function use(laptop) {
  stopped = null;
  $('laptopName').textContent = laptop.name;
  connection.connect(laptop);
}

function deviceName() {
  const model = /Android [\d.]+; ([^;)]+?)(?: Build|\))/.exec(navigator.userAgent)?.[1];
  const name = model && model !== 'K' ? model : 'Android phone';
  return isApp ? name : `${name} (browser)`;
}

function connectError(text) {
  $('connectError').textContent = text ?? '';
  $('connectError').hidden = !text;
}

function startPairing(target, method, code) {
  connectError(null);
  $('pairButton').disabled = true;
  $('pairButton').textContent = 'Connecting…';
  connection.pair(target, method, code, deviceName());
}

$('manual').addEventListener('submit', (event) => {
  event.preventDefault();
  const target = parseAddress($('address').value);
  if (!target) { connectError('Enter the address shown on the laptop, such as 192.168.43.10. If it has a port, put a comma before it.'); return; }
  if (target.token) { startPairing(target, 'qr', target.token); return; }
  const pin = $('pin').value.replace(/\D/g, '');
  if (pin.length !== 6) { connectError('The PIN has six digits.'); return; }
  startPairing(target, 'pin', pin);
});

$('scan').addEventListener('click', async () => {
  connectError(null);
  document.documentElement.classList.add('scanning');
  $('scanner').hidden = false;
  nav.push('scan');
  try {
    const text = await scan();
    if (nav.top === 'scan') await nav.back();
    if (text !== null) {
      const target = parseAddress(text);
      if (target?.token) startPairing(target, 'qr', target.token);
      else connectError('That is not a remcon code. Scan the one shown by remcon on the laptop.');
    }
  } catch (error) {
    connectError(error?.message ?? String(error));
  } finally {
    if (nav.top === 'scan') await nav.back();
    document.documentElement.classList.remove('scanning');
    $('scanner').hidden = true;
  }
});
$('cancelScan').addEventListener('click', () => nav.back());

$('find').addEventListener('click', async () => {
  const list = $('foundList');
  const label = $('find').querySelector('span');
  $('find').disabled = true;
  label.textContent = 'Looking…';
  list.replaceChildren();
  try {
    const port = parseAddress($('address').value)?.port ?? DEFAULT_PORT;
    const found = await discover(port);
    const pick = (laptop) => { $('address').value = `${laptop.host}:${laptop.port}`; $('pin').focus(); };
    if (found.length === 1) pick(found[0]);
    list.replaceChildren(...found.map((laptop) => {
      const button = document.createElement('button');
      button.type = 'button';
      button.className = 'button';
      button.textContent = `${laptop.name}, ${laptop.host}`;
      button.addEventListener('click', () => pick(laptop));
      return button;
    }));
    if (!found.length) {
      const note = document.createElement('p');
      note.textContent = 'No laptop answered. Check that it joined this hotspot, that remcon is running, and that its firewall allows the port. Running “remcon doctor” on the laptop shows what is wrong.';
      list.append(note);
    }
  } finally {
    $('find').disabled = false;
    label.textContent = 'Find it for me';
  }
});

connection.addEventListener('paired', ({ detail }) => {
  rememberLaptop(detail.laptop);
  stopped = null;
  $('laptopName').textContent = detail.laptop.name;
  $('pin').value = '';
  if (nav.top === 'connect') nav.replace('remote');
});
connection.addEventListener('moved', ({ detail }) => rememberLaptop(detail.laptop));

connection.addEventListener('welcome', ({ detail }) => {
  actions = detail.actions;
  connection.laptop = { ...connection.laptop, name: detail.name, away: detail.away };
  $('laptopName').textContent = detail.name;
  rememberLaptop(connection.laptop);
  if (openPanel === 'system') showPanel('system');
  renderLaptops();
  tick(20);
});

connection.addEventListener('input', ({ detail }) => { input = detail; showStatus(); });
connection.addEventListener('latency', ({ detail }) => {
  if (connection.state === 'connected' && input.status === 'ready') {
    $('linkState').textContent = `${Math.max(1, Math.round(detail.ms))} ms`;
  }
});

connection.addEventListener('error', ({ detail }) => {
  if (connection.state !== 'connected') return;
  if (detail.code === 'held_released') resetHeld();
  if (['action_failed', 'held_released', 'rate_limited', 'unknown_action'].includes(detail.code)) {
    toast(detail.message[0].toUpperCase() + detail.message.slice(1));
  }
});

/** The laptop released everything, so stop showing it as held. */
function resetHeld() {
  switching = false;
  setClickLock(false, false);
  keyboard.forget();
}

connection.addEventListener('status', ({ detail }) => {
  if (detail.state !== 'connecting') {
    $('pairButton').disabled = false;
    $('pairButton').textContent = 'Connect';
  }
  if (detail.state !== 'connected') resetHeld();
  if (detail.state === 'idle' && detail.reason) {
    if (detail.reason === 'unpaired' && connection.laptop) {
      const { name, serverId } = connection.laptop;
      forgetLaptop(serverId);
      connection.laptop = null;
      nav.home();
      toast(`${name} no longer knows this phone. Add it again to continue.`);
    } else if (nav.top === 'connect') {
      connectError(detail.message
        ? `${detail.message[0].toUpperCase()}${detail.message.slice(1)}.`.replace(/\.\.$/, '.')
        : 'The laptop did not answer. Check that it is on this phone’s hotspot, or that Tailscale is on at both ends. Also check that remcon is running and that its firewall allows the port.');
    }
    stopped = detail.reason;
  }
  showStatus(detail.attempt);
  renderLaptops();
});

/** The line at the top and the message on the pad. */
function showStatus(attempt = 0) {
  const { state } = connection;
  const ready = state === 'connected' && input.status === 'ready';
  document.body.dataset.link = ready ? 'connected' : state === 'idle' ? 'off' : 'waiting';
  let short = '';
  let title = '';
  let text = '';
  let action = null;
  if (state === 'connected' && input.status === 'pending') {
    short = 'Waiting for approval';
    title = 'Look at your laptop';
    text = 'It is asking whether to allow remote control. Approve it there once.';
  } else if (state === 'connected' && !ready) {
    short = 'No input access';
    title = 'The laptop is not allowing input';
    text = input.message;
    action = ['Ask again', () => send({ type: 'retry_input' })];
  } else if (state === 'connected') {
    short = 'Connected';
  } else if (state === 'connecting' && attempt === 0) {
    short = 'Connecting';
  } else if (state === 'connecting' || state === 'reconnecting') {
    short = 'Reconnecting';
    if (attempt >= 3) {
      title = 'Looking for the laptop';
      text = connection.laptop?.away
        ? 'Check that the laptop is online, that remcon is running, and that Tailscale is on at both ends.'
        : 'Check that it is on this phone’s hotspot and that remcon is running.';
    }
  } else if (stopped === 'replaced') {
    short = 'Not connected';
    title = 'Another phone took over';
    action = ['Take back control', () => use(connection.laptop)];
  } else if (stopped === 'stopped') {
    short = 'Stopped';
    title = 'Control is stopped';
    text = 'Run “remcon resume” on the laptop, then reconnect.';
    action = ['Reconnect', () => use(connection.laptop)];
  } else {
    short = 'Not connected';
    if (connection.laptop) action = ['Connect', () => use(connection.laptop)];
  }
  $('linkState').textContent = short;
  $('padTitle').textContent = title;
  $('padText').textContent = text;
  $('padNote').hidden = !title && !action;
  $('padAction').hidden = !action;
  $('padAction').textContent = action?.[0] ?? '';
  $('padAction').onclick = action?.[1] ?? null;
}

// Never leave anything pressed when the phone is locked or the app is left.
document.addEventListener('visibilitychange', () => {
  if (document.hidden) {
    letGo();
  } else {
    connection.nudge();
    lookAround();
  }
});
window.addEventListener('online', () => connection.nudge());
window.addEventListener('pagehide', () => send({ type: 'release_all' }));
document.addEventListener('contextmenu', (event) => { if (!event.target.closest('input')) event.preventDefault(); });

/* Start */

window.themeChoice = settings.theme;
$('scan').hidden = !isApp;
$('find').hidden = !isApp;
if (!isApp) {
  $('address').value = location.host;
  $('manualTitle').hidden = true;
}

const link = location.hash.startsWith('#pair=') ? parseAddress(location.href) : null;
history.replaceState(history.state, '', location.pathname);
// In a browser each address keeps its own list, so the page's own host is current.
if (!isApp && location.port && lastLaptop()) {
  Object.assign(lastLaptop(), { host: location.hostname, port: Number(location.port) });
}
show(nav.stack, []);
if (link?.token) {
  nav.push('connect');
  startPairing(link, 'qr', link.token);
} else if (nav.stack.includes('remote')) {
  // The page was reloaded while in use.
  if (lastLaptop()) use(lastLaptop());
  else nav.home();
}
showStatus();
