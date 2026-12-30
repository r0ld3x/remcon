// The on-screen keyboard. Keys are physical positions on a US layout.

const icon = (name) => `<svg><use href="#i-${name}"/></svg>`;

const SHIFTED = {
  1: '!', 2: '@', 3: '#', 4: '$', 5: '%', 6: '^', 7: '&', 8: '*', 9: '(', 0: ')',
  '-': '_', '=': '+', '[': '{', ']': '}', '\\': '|', ';': ':', "'": '"', '`': '~', ',': '<', '.': '>', '/': '?',
};
const NAMES = {
  '-': 'MINUS', '=': 'EQUAL', '[': 'LBRACKET', ']': 'RBRACKET', '\\': 'BACKSLASH', ';': 'SEMICOLON',
  "'": 'APOSTROPHE', '`': 'GRAVE', ',': 'COMMA', '.': 'DOT', '/': 'SLASH',
};
const SPECIAL = {
  shift: { key: 'SHIFT', html: icon('shift'), label: 'Shift', grow: 1.5, mod: true },
  back: { key: 'BACKSPACE', html: icon('backspace'), label: 'Backspace', grow: 1.5 },
  ctrl: { key: 'CTRL', html: 'Ctrl', grow: 1.3, mod: true },
  super: { key: 'META', html: 'Super', grow: 1.3, mod: true },
  alt: { key: 'ALT', html: 'Alt', grow: 1.2, mod: true },
  altgr: { key: 'ALTGR', html: 'AltGr', grow: 1.3, mod: true },
  space: { key: 'SPACE', html: '', label: 'Space', grow: 3.2, plain: true },
  enter: { key: 'ENTER', html: icon('enter'), label: 'Enter', grow: 1.7 },
  tab: { key: 'TAB', html: 'Tab', grow: 1.3 },
  esc: { key: 'ESC', html: 'Esc', grow: 1.3 },
  del: { key: 'DELETE', html: 'Del', grow: 1.2 },
  up: { key: 'UP', html: icon('up'), label: 'Up' },
  down: { key: 'DOWN', html: icon('down'), label: 'Down' },
  left: { key: 'LEFT', html: icon('left'), label: 'Left' },
  right: { key: 'RIGHT', html: icon('right'), label: 'Right' },
};
const LAYOUT = [
  '1 2 3 4 5 6 7 8 9 0',
  'q w e r t y u i o p',
  "a s d f g h j k l ;",
  'shift z x c v b n m back',
  "' ` - = [ ] \\ , . /",
  'ctrl super alt space altgr enter',
  'esc tab del left up down right',
];
export const FUNCTION_KEYS = [
  ...Array.from({ length: 12 }, (_, i) => [`F${i + 1}`, `F${i + 1}`]),
  ['Home', 'HOME'], ['End', 'END'], ['PgUp', 'PAGEUP'], ['PgDn', 'PAGEDOWN'], ['Ins', 'INSERT'], ['PrtSc', 'PRINT'],
];
const SHORTCUTS = [
  ['Copy', 'CTRL C'], ['Paste', 'CTRL V'], ['Cut', 'CTRL X'], ['Undo', 'CTRL Z'], ['Redo', 'CTRL SHIFT Z'],
  ['Select all', 'CTRL A'], ['Save', 'CTRL S'], ['Find', 'CTRL F'], ['Alt+Tab', 'ALT TAB'],
  ['New tab', 'CTRL T'], ['Close tab', 'CTRL W'],
];
const DOUBLE_TAP = 350;

/** Every key name with a readable label, for the shortcut editor. */
export const KEY_CHOICES = [
  ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789'.split('').map((c) => [c, c]),
  ...FUNCTION_KEYS,
  ['Esc', 'ESC'], ['Tab', 'TAB'], ['Enter', 'ENTER'], ['Space', 'SPACE'], ['Backspace', 'BACKSPACE'], ['Delete', 'DELETE'],
  ['Up', 'UP'], ['Down', 'DOWN'], ['Left', 'LEFT'], ['Right', 'RIGHT'],
  ...Object.entries(NAMES),
];

export class Keyboard {
  /** `send(event)` transmits, `tick()` gives haptic feedback. */
  constructor({ send, tick }) {
    this.send = send;
    this.tick = tick;
    this.mods = new Map(); // key -> {state: 'held'|'armed'|'locked', used, at}
    this.element = document.createElement('div');
    this.element.className = 'keyboard';
    this.build();
  }

  build() {
    const strip = (items) => {
      const div = document.createElement('div');
      div.className = 'strip';
      div.append(...items);
      return div;
    };
    const chip = (label, keys) => {
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = label;
      button.addEventListener('click', () => {
        this.tick();
        this.send({ type: 'shortcut', keys });
        this.releaseArmed();
      });
      return button;
    };
    const phone = document.createElement('button');
    phone.type = 'button';
    phone.innerHTML = `${icon('phone')}Type with phone keyboard`;
    phone.addEventListener('click', () => this.setTyping(true));

    this.rows = document.createElement('div');
    this.rows.className = 'rows';
    this.keys = new Map();
    for (const line of LAYOUT) {
      const row = document.createElement('div');
      row.className = 'row';
      for (const token of line.split(' ')) row.append(this.key(token));
      this.rows.append(row);
    }
    this.typing = this.buildTyping();
    this.element.append(
      strip([phone, ...SHORTCUTS.map(([label, keys]) => chip(label, keys.split(' ')))]),
      strip(FUNCTION_KEYS.map(([label, key]) => chip(label, [key]))),
      this.rows,
      this.typing,
    );
  }

  key(token) {
    const special = SPECIAL[token];
    const spec = special ?? { key: NAMES[token] ?? token.toUpperCase(), char: token };
    const button = document.createElement('button');
    button.type = 'button';
    button.className = special && !special.plain ? 'key word' : 'key';
    if (special) button.innerHTML = special.html;
    else button.textContent = token;
    if (spec.label) button.setAttribute('aria-label', spec.label);
    if (spec.grow) button.style.flexGrow = spec.grow;
    this.keys.set(spec.key, { button, spec });

    let pressed = false;
    button.addEventListener('pointerdown', (event) => {
      event.preventDefault();
      if (pressed) return;
      pressed = true;
      button.setPointerCapture(event.pointerId);
      button.classList.add('down');
      this.tick();
      if (spec.mod) this.modDown(spec.key);
      else {
        for (const mod of this.mods.values()) mod.used = true;
        this.send({ type: 'key_down', key: spec.key });
      }
    });
    const release = () => {
      if (!pressed) return;
      pressed = false;
      button.classList.remove('down');
      if (spec.mod) this.modUp(spec.key);
      else {
        this.send({ type: 'key_up', key: spec.key });
        this.releaseArmed();
      }
    };
    button.addEventListener('pointerup', release);
    button.addEventListener('pointercancel', release);
    button.addEventListener('lostpointercapture', release);
    // Keyboards and screen readers activate buttons with a click and no pointer.
    button.addEventListener('click', (event) => {
      if (event.detail !== 0) return;
      if (spec.mod) { this.modDown(spec.key); this.modUp(spec.key); } else {
        this.send({ type: 'shortcut', keys: [spec.key] });
        this.releaseArmed();
      }
    });
    return button;
  }

  // Modifiers: hold them, tap once for the next key, or tap twice to lock.

  modDown(key) {
    const now = performance.now();
    const mod = this.mods.get(key);
    if (!mod) {
      this.mods.set(key, { state: 'held', used: false, at: now });
      this.send({ type: 'key_down', key });
    } else if (mod.state === 'armed' && now - mod.at < DOUBLE_TAP) {
      mod.state = 'locked';
      mod.keep = true;
    } else {
      mod.state = 'ending';
    }
    this.paint();
  }

  modUp(key) {
    const mod = this.mods.get(key);
    if (!mod) return;
    if (mod.keep) mod.keep = false;
    else if (mod.state === 'held' && !mod.used) mod.state = 'armed';
    else if (mod.state !== 'locked') this.releaseMod(key);
    this.paint();
  }

  releaseMod(key) {
    if (this.mods.delete(key)) this.send({ type: 'key_up', key });
  }

  /** After a key or click, one-shot modifiers have done their job. */
  releaseArmed() {
    for (const [key, mod] of [...this.mods]) if (mod.state === 'armed') this.releaseMod(key);
    this.paint();
  }

  /** The laptop already released everything; only reset what is shown. */
  forget() {
    this.mods.clear();
    this.paint();
  }

  releaseAll() {
    for (const key of [...this.mods.keys()]) this.releaseMod(key);
    this.setTyping(false);
    this.paint();
  }

  paint() {
    const shift = this.mods.has('SHIFT');
    for (const [key, { button, spec }] of this.keys) {
      if (spec.mod) {
        const state = this.mods.get(key)?.state;
        button.classList.toggle('armed', state === 'armed');
        button.classList.toggle('locked', state === 'locked');
        button.setAttribute('aria-pressed', String(Boolean(state)));
      } else if (spec.char) {
        button.textContent = shift ? SHIFTED[spec.char] ?? spec.char.toUpperCase() : spec.char;
      }
    }
  }

  // Typing with the phone's own keyboard, including swipe typing and suggestions.

  buildTyping() {
    const form = document.createElement('form');
    form.className = 'typing';
    form.hidden = true;
    form.innerHTML = `<input aria-label="Text to type on the laptop" placeholder="Type here" autocapitalize="none" autocomplete="off" enterkeyhint="send">
      <button type="button" class="icon-button" aria-label="Back to keys">${icon('keyboard')}</button>`;
    const input = form.querySelector('input');
    let sent = '';
    const sync = () => {
      const old = [...sent];
      const now = [...input.value];
      let same = 0;
      while (same < old.length && same < now.length && old[same] === now[same]) same++;
      for (let i = old.length; i > same; i--) this.send({ type: 'shortcut', keys: ['BACKSPACE'] });
      for (let i = same; i < now.length; i += 200) {
        this.send({ type: 'text', text: now.slice(i, i + 200).join('') });
      }
      sent = input.value;
      if (sent.length > same) this.releaseArmed();
    };
    input.addEventListener('input', sync);
    input.addEventListener('beforeinput', (event) => {
      // Nothing left to edit here, but there may be on the laptop.
      if (event.inputType === 'deleteContentBackward' && input.value === '') {
        this.send({ type: 'shortcut', keys: ['BACKSPACE'] });
      }
    });
    form.addEventListener('submit', (event) => {
      event.preventDefault();
      this.send({ type: 'shortcut', keys: ['ENTER'] });
      input.value = '';
      sent = '';
    });
    form.querySelector('button').addEventListener('click', () => this.setTyping(false));
    this.resetTyping = () => { input.value = ''; sent = ''; };
    return form;
  }

  setTyping(on) {
    this.typing.hidden = !on;
    this.rows.hidden = on;
    this.resetTyping();
    if (on) this.typing.querySelector('input').focus();
    else this.typing.querySelector('input').blur();
  }
}
