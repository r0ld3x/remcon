// The settings screen.

import { KEY_CHOICES } from './keyboard.js';
import { saveSettings, settings } from './store.js';

const MEDIA = {
  play_pause: 'Play or pause', next: 'Next track', previous: 'Previous track',
  volume_up: 'Volume up', volume_down: 'Volume down', mute: 'Mute',
};
const SWIPES = [['up', 'Swipe up'], ['down', 'Swipe down'], ['left', 'Swipe left'], ['right', 'Swipe right']];
const SQUEEZES = [['in', 'Pinch in'], ['out', 'Spread out']];

function element(tag, props = {}, ...children) {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children);
  return node;
}

/** Everything a gesture can trigger. */
export function choices(actions) {
  return [
    ['none', 'Nothing'],
    ['switch:apps', 'Switch apps'],
    ...actions.map((a) => [`action:${a.id}`, a.label]),
    ...settings.shortcuts.map((s) => [`shortcut:${s.id}`, s.label]),
    ...Object.entries(MEDIA).map(([id, label]) => [`media:${id}`, label]),
  ];
}

/**
 * `handlers`: actions(), changed(key).
 */
export function renderSettings(body, handlers) {
  const again = () => {
    const top = body.scrollTop;
    renderSettings(body, handlers);
    body.scrollTop = top;
  };
  const change = (key, value) => {
    settings[key] = value;
    saveSettings();
    handlers.changed(key);
  };
  const slider = (key, label, min, max, step, format) => {
    const output = element('output', { textContent: format(settings[key]) });
    const input = element('input', { type: 'range', min, max, step, value: settings[key], ariaLabel: label });
    input.addEventListener('input', () => {
      output.textContent = format(input.valueAsNumber);
      change(key, input.valueAsNumber);
    });
    return element('div', { className: 'setting stack' }, element('div', {}, element('span', { textContent: label }), output), input);
  };
  const toggle = (key, label, note) => {
    const input = element('input', { type: 'checkbox', checked: settings[key] });
    input.addEventListener('change', () => change(key, input.checked));
    const text = element('span', { textContent: label });
    if (note) text.append(element('small', { textContent: note }));
    return element('label', { className: 'setting' }, text, input);
  };
  const select = (label, options, value, onChange) => {
    const input = element('select', {}, ...options.map(([v, text]) => element('option', { value: v, textContent: text })));
    input.value = options.some(([v]) => v === value) ? value : options[0][0];
    input.addEventListener('change', () => onChange(input.value));
    return element('label', { className: 'setting' }, element('span', { textContent: label }), input);
  };
  const button = (label, onClick) => {
    const node = element('button', { type: 'button', className: 'button', textContent: label });
    node.addEventListener('click', onClick);
    return node;
  };
  const heading = (text) => element('h2', { textContent: text });

  const times = (v) => `${v.toFixed(1)}×`;
  const options = choices(handlers.actions());
  const gesture = (fingers, moves, offered = options) => moves.map(([move, label]) => {
    const key = `${fingers}-${move}`;
    return select(label, offered, settings.gestures[key], (value) => {
      settings.gestures[key] = value;
      saveSettings();
      handlers.changed('gestures');
    });
  });
  // Two fingers lift too soon to slide on, and without an action they simply scroll.
  const flicks = options.filter(([v]) => v !== 'switch:apps').map(([v, text]) => [v, v === 'none' ? 'Scroll sideways' : text]);

  const shortcuts = settings.shortcuts.map((s) => element('div', { className: 'setting' },
    element('span', { textContent: s.label }, element('small', { textContent: s.keys.join(' + ') })),
    button('Remove', () => {
      settings.shortcuts = settings.shortcuts.filter((other) => other.id !== s.id);
      saveSettings();
      handlers.changed('shortcuts');
      again();
    })));

  body.replaceChildren(
    heading('Pointer'),
    slider('speed', 'Speed', 0.4, 4, 0.1, times),
    slider('acceleration', 'Acceleration', 0, 1.5, 0.1, (v) => (v ? times(v) : 'Off')),
    toggle('tapToClick', 'Tap to click', 'One finger left, two right, three middle'),
    toggle('tapDrag', 'Tap and drag', 'Tap, then touch again and move'),
    toggle('longPressDrag', 'Press and hold to drag'),
    heading('Scrolling'),
    slider('scrollSpeed', 'Speed', 0.2, 3, 0.1, times),
    toggle('naturalScroll', 'Content follows fingers'),
    toggle('momentum', 'Keep gliding after a flick'),
    toggle('pinchZoom', 'Pinch to zoom'),
    heading('Two fingers'),
    ...gesture(2, [['left', 'Quick flick left'], ['right', 'Quick flick right']], flicks),
    heading('Three fingers'),
    ...gesture(3, SWIPES),
    heading('Four fingers'),
    ...gesture(4, [...SWIPES, ['tap', 'Tap']]),
    heading('Four or five fingers'),
    ...gesture(4, SQUEEZES),
    heading('Five fingers'),
    ...gesture(5, [...SWIPES, ['tap', 'Tap']]),
    heading('Shortcuts'),
    ...shortcuts,
    shortcutEditor(element, again, handlers),
    heading('Appearance'),
    select('Theme', [['auto', 'Match the phone'], ['dark', 'Dark'], ['light', 'Light']], settings.theme, (v) => change('theme', v)),
    toggle('haptics', 'Vibrate on press'),
  );
}

function shortcutEditor(el, again, handlers) {
  const mods = new Set();
  const chips = [['Ctrl', 'CTRL'], ['Shift', 'SHIFT'], ['Alt', 'ALT'], ['Super', 'META']].map(([label, key]) => {
    const chip = el('button', { type: 'button', textContent: label, ariaPressed: 'false' });
    chip.addEventListener('click', () => {
      if (!mods.delete(key)) mods.add(key);
      chip.ariaPressed = String(mods.has(key));
    });
    return chip;
  });
  const key = el('select', { ariaLabel: 'Key' }, ...KEY_CHOICES.map(([label, value]) => el('option', { value, textContent: label })));
  const name = el('input', { placeholder: 'Name, for example Terminal', maxLength: 24, ariaLabel: 'Shortcut name' });
  const add = el('button', { type: 'submit', className: 'button wide', textContent: 'Add shortcut' });
  const form = el('form', { className: 'new-shortcut' }, name, el('div', { className: 'chips' }, ...chips), key, add);
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    const order = ['CTRL', 'META', 'ALT', 'SHIFT'].filter((m) => mods.has(m));
    const keys = [...order, key.value];
    const label = name.value.trim() || keys.join('+');
    settings.shortcuts = [...settings.shortcuts, { id: Date.now().toString(36), label, keys }];
    saveSettings();
    handlers.changed('shortcuts');
    again();
  });
  return form;
}
