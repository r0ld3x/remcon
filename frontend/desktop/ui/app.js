import { describe, qrPath } from './view.js';

const { invoke } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);

let latest = null;
let drawn = '';
let messageAction = null;
let confirming = null;

const set = (id, text) => { if ($(id).textContent !== text) $(id).textContent = text; };

function render(s, error) {
  const view = describe(s, error);
  document.body.dataset.state = view.state;
  set('status', view.status);
  $('stop').hidden = Boolean(error) || s.paused;
  $('pair').disabled = Boolean(error) || s.paused;

  $('codeView').hidden = !view.code;
  $('message').hidden = Boolean(view.code);
  if (view.code) {
    if (drawn !== s.code.modules) {
      drawn = s.code.modules;
      $('qr').setAttribute('viewBox', `0 0 ${s.code.size} ${s.code.size}`);
      $('qr').firstElementChild.setAttribute('d', qrPath(s.code));
    }
    set('address', s.addresses[0]);
    set('away', s.away ?? '');
    $('away').hidden = $('awayLabel').hidden = !s.away;
    set('pin', `${s.code.pin.slice(0, 3)} ${s.code.pin.slice(3)}`);
    const { seconds } = s.code;
    set('left', `Works for one phone, for ${seconds > 90 ? `${Math.round(seconds / 60)} more minutes` : `${seconds} more seconds`}.`);
  } else {
    set('messageTitle', view.title);
    set('messageText', view.text);
    $('messageAction').hidden = !view.button;
    set('messageAction', view.button ?? '');
    messageAction = view.action;
  }
  $('elsewhere').hidden = Boolean(error) || !s.elsewhere;
  if (error) return;

  $('firewall').hidden = !s.blocked;
  set('fix', s.blocked ?? '');
  $('help').hidden = Boolean(s.blocked);
  set('hint', s.hint);
  $('helpWindows').hidden = !s.windows;
  $('helpLinux').hidden = s.windows;
  $('background').checked = s.background;
  $('autostart').checked = s.autostart;
  $('pair').textContent = s.code ? 'New code' : 'Pair a phone';
  renderDevices(s.devices);
}

let devicesShown = '';
function renderDevices(devices) {
  const key = JSON.stringify([devices, confirming]);
  if (key === devicesShown) return;
  devicesShown = key;
  $('noDevices').hidden = devices.length > 0;
  $('devices').replaceChildren(...devices.map((d) => {
    const li = document.createElement('li');
    const text = document.createElement('div');
    const name = document.createElement('strong');
    name.textContent = d.name;
    const since = document.createElement('small');
    since.textContent = `Paired ${new Date(d.paired_at * 1000).toLocaleDateString(undefined, { dateStyle: 'medium' })}`;
    text.append(name, since);
    const remove = document.createElement('button');
    remove.type = 'button';
    const sure = confirming === d.id;
    remove.textContent = sure ? 'Remove?' : 'Remove';
    remove.classList.toggle('danger', sure);
    remove.setAttribute('aria-label', sure ? `Confirm removing ${d.name}` : `Remove ${d.name}`);
    remove.addEventListener('click', () => {
      if (sure) {
        confirming = null;
        act({ command: 'remove', id: d.id });
      } else {
        confirming = d.id;
        renderDevices(latest.devices);
        $('devices').querySelector('.danger')?.focus();
        setTimeout(() => { if (confirming === d.id) { confirming = null; renderDevices(latest.devices); } }, 4000);
      }
    });
    li.append(text, remove);
    return li;
  }));
}

let toastTimer;
function toast(text) {
  $('toast').textContent = text;
  $('toast').hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { $('toast').hidden = true; }, 5000);
}

let turn = 0;
async function refresh() {
  const mine = ++turn;
  let error = null;
  let next = latest;
  try {
    next = await invoke('snapshot');
  } catch (e) {
    error = String(e);
  }
  // A newer request may have answered first.
  if (mine < turn) return;
  latest = next;
  render(latest, error);
}

async function run(command, args) {
  try {
    await invoke(command, args);
  } catch (e) {
    toast(String(e));
  }
  await refresh();
}
const act = (request) => run('act', { request });

$('stop').addEventListener('click', () => act({ command: 'panic' }));
$('pair').addEventListener('click', () => act({ command: 'pair' }));
$('messageAction').addEventListener('click', () => (messageAction === 'retry' ? run('retry') : act({ command: messageAction })));
$('background').addEventListener('change', (e) => run('set_background', { enabled: e.target.checked }));
$('autostart').addEventListener('change', (e) => run('set_autostart', { enabled: e.target.checked }));

for (const button of document.querySelectorAll('[data-open-firewall]')) {
  button.addEventListener('click', async () => {
    button.disabled = true;
    try {
      await invoke('open_firewall');
      toast('Phones can connect now.');
    } catch (e) {
      const text = String(e);
      toast(`${text[0].toUpperCase()}${text.slice(1)}.`);
    }
    button.disabled = false;
    refresh();
  });
}

for (const button of document.querySelectorAll('[data-copy]')) {
  button.addEventListener('click', () => {
    const range = document.createRange();
    range.selectNodeContents($(button.dataset.copy));
    getSelection().removeAllRanges();
    getSelection().addRange(range);
    toast(document.execCommand('copy') ? 'Command copied.' : 'Could not copy. The command is selected; press Ctrl+C.');
  });
}

async function poll() {
  if (!document.hidden) await refresh();
  setTimeout(poll, 1000);
}
document.addEventListener('visibilitychange', () => { if (!document.hidden) refresh(); });
poll();
