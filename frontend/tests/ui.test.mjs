import assert from 'node:assert/strict';
import { createHash, createHmac, randomBytes } from 'node:crypto';
import test from 'node:test';
import { sha256, sign } from '../web/js/crypto.js';
import { Gestures } from '../web/js/gestures.js';
import { Navigation } from '../web/js/nav.js';
import { isAway, parseAddress } from '../web/js/net.js';

test('sha256 and hmac match node', () => {
  for (const n of [0, 1, 55, 56, 63, 64, 65, 119, 200]) {
    const bytes = randomBytes(n);
    assert.equal(Buffer.from(sha256(bytes)).toString('hex'), createHash('sha256').update(bytes).digest('hex'), `${n}`);
  }
  for (const key of ['k', 'x'.repeat(64), 'x'.repeat(80)]) {
    assert.equal(sign(key, 'a', 'é'), createHmac('sha256', key).update('a|é').digest('hex'));
  }
});

test('addresses', () => {
  assert.deepEqual(parseAddress('http://192.168.43.10:47800/#pair=Ab-_9'), { host: '192.168.43.10', port: 47800, token: 'Ab-_9' });
  assert.deepEqual(parseAddress(' 10.0.0.2 '), { host: '10.0.0.2', port: 47800, token: null });
  assert.deepEqual(parseAddress('10.0.0.2:99'), { host: '10.0.0.2', port: 99, token: null });
  for (const typed of ['10.0.0.2,99', '10.0.0.2 99', '10.0.0.2, 99']) assert.equal(parseAddress(typed)?.port, 99, typed);
  for (const bad of ['', 'hello world', '10.0.0.999', '10.0.0.2:99999', '1.2', 'javascript:alert(1)']) assert.equal(parseAddress(bad), null, bad);
});

/** A fake clock plus a hand that can touch the pad. */
function hand(settings) {
  let now = 0;
  let timers = [];
  let next = 1;
  const events = [];
  const pad = new Gestures((e) => events.push(e), settings, {
    setTimer: (f, ms) => { timers.push({ id: next, at: now + ms, f }); return next++; },
    clearTimer: (id) => { timers = timers.filter((t) => t.id !== id); },
  });
  let touches = [];
  const h = {
    events,
    wait(ms) {
      const end = now + ms;
      for (;;) {
        const due = timers.filter((t) => t.at <= end).sort((a, b) => a.at - b.at)[0];
        if (!due) break;
        timers = timers.filter((t) => t !== due);
        now = due.at;
        due.f();
      }
      now = end;
      return h;
    },
    down(...points) {
      for (const [x, y] of points) { touches = [...touches, { id: next++, x, y }]; pad.start(touches, now); }
      return h;
    },
    by(dx, dy, steps = 5) {
      for (let i = 0; i < steps; i++) {
        h.wait(8);
        touches = touches.map((t) => ({ ...t, x: t.x + dx / steps, y: t.y + dy / steps }));
        pad.move(touches, now);
      }
      return h;
    },
    spread(px, steps = 6) {
      for (let i = 0; i < steps; i++) {
        h.wait(8);
        touches = touches.map((t, n) => ({ ...t, x: t.x + (n ? px : -px) / 2 / steps }));
        pad.move(touches, now);
      }
      return h;
    },
    scale(factor, steps = 10) {
      const mid = ['x', 'y'].map((k) => touches.reduce((s, t) => s + t[k], 0) / touches.length);
      const from = touches;
      for (let i = 1; i <= steps; i++) {
        h.wait(8);
        const f = 1 + ((factor - 1) * i) / steps;
        touches = from.map((t) => ({ ...t, x: mid[0] + (t.x - mid[0]) * f, y: mid[1] + (t.y - mid[1]) * f }));
        pad.move(touches, now);
      }
      return h;
    },
    up(count = touches.length) {
      for (let i = 0; i < count; i++) { touches = touches.slice(1); pad.end(touches, now); }
      return h;
    },
    cancel() { touches = []; pad.cancel(); return h; },
    names: () => events.map((e) => [e.type, e.button ?? e.direction ?? e.steps].filter((v) => v !== undefined).join(' ')),
    sum: (type) => events.filter((e) => e.type === type).reduce((a, e) => [a[0] + e.dx, a[1] + e.dy], [0, 0]),
  };
  return h;
}

test('tap clicks once, after the drag window', () => {
  assert.deepEqual(hand().down([50, 50]).wait(60).up().wait(300).names(), ['down left', 'up left']);
  assert.deepEqual(hand({ tapDrag: false }).down([50, 50]).wait(60).up().names(), ['click left']);
  assert.deepEqual(hand({ tapToClick: false }).down([50, 50]).wait(60).up().wait(300).names(), []);
});

test('double tap is two complete clicks', () => {
  const h = hand().down([50, 50]).wait(60).up().wait(80).down([51, 50]).wait(60).up().wait(300);
  assert.deepEqual(h.names(), ['down left', 'up left', 'down left', 'up left']);
});

test('tap then drag holds the button until the finger lifts', () => {
  const h = hand().down([50, 50]).wait(60).up().wait(80).down([50, 50]).by(60, 0).wait(400).by(20, 0);
  assert.equal(h.names()[0], 'down left');
  assert.ok(!h.names().includes('up left') && h.sum('move')[0] > 60);
  assert.equal(h.up().names().at(-1), 'up left');
  assert.equal(h.names().filter((n) => n === 'down left').length, 1);
});

test('long press drags', () => {
  const h = hand().down([50, 50]).wait(500).by(40, 0).up();
  assert.equal(h.names()[0], 'down left');
  assert.equal(h.names().at(-1), 'up left');
  assert.deepEqual(hand({ longPressDrag: false }).down([50, 50]).wait(900).up().wait(300).names(), []);
});

test('movement is scaled, accelerated and loses only the tap slop', () => {
  const plain = hand({ speed: 1, acceleration: 0 }).down([0, 0]).by(200, -100, 50).up();
  const [x, y] = plain.sum('move');
  assert.ok(x > 192 && x <= 200 && y < -96 && y >= -100, `${x} ${y}`);
  const fast = hand({ speed: 1, acceleration: 1 }).down([0, 0]).by(200, 0, 5).up().sum('move')[0];
  const slow = hand({ speed: 1, acceleration: 1 }).down([0, 0]).by(200, 0, 100).up().sum('move')[0];
  assert.ok(fast > slow * 1.5, `${fast} ${slow}`);
  assert.ok(!plain.names().some((n) => n.includes('left')));
});

test('two and three finger taps', () => {
  assert.deepEqual(hand().down([0, 0], [60, 0]).wait(70).up().wait(300).names(), ['click right']);
  assert.deepEqual(hand().down([0, 0], [60, 0], [120, 0]).wait(70).up().wait(300).names(), ['click middle']);
});

test('two fingers scroll, follow the content, and finish once', () => {
  const h = hand({ momentum: false }).down([0, 0], [60, 0]).by(0, -100, 20).up().wait(500);
  const [dx, dy] = h.sum('scroll');
  assert.ok(dx === 0 && dy > 400, `${dx} ${dy}`);
  assert.equal(h.events.filter((e) => e.finish).length, 1);
  assert.ok(!h.names().some((n) => /click|move|down/.test(n)));
  assert.ok(hand({ momentum: false, naturalScroll: false }).down([0, 0], [60, 0]).by(0, -100).up().sum('scroll')[1] < 0);
  assert.ok(hand({ momentum: false }).down([0, 0], [60, 0]).by(-100, 0).up().sum('scroll')[0] > 400);
});

test('momentum glides on and stops at the next touch', () => {
  const h = hand().down([0, 0], [60, 0]).by(0, -120, 8).up();
  const before = h.sum('scroll')[1];
  h.wait(100);
  assert.ok(h.sum('scroll')[1] > before);
  h.down([0, 0]);
  const stopped = h.sum('scroll')[1];
  assert.equal(h.wait(400).sum('scroll')[1], stopped);
  const free = hand().down([0, 0], [60, 0]).by(0, -120, 8).up().wait(5000);
  assert.equal(free.events.filter((e) => e.finish).length, 1);
});

test('pinch zooms without scrolling', () => {
  const out = hand().down([0, 0], [60, 0]).spread(160, 16).up();
  assert.ok(out.names().every((n) => n === 'zoom 1') && out.events.length >= 3, out.names().join());
  assert.ok(hand().down([0, 0], [260, 0]).spread(-160, 16).up().names().every((n) => n === 'zoom -1'));
});

test('swipes fire once with the right direction', () => {
  assert.deepEqual(hand().down([0, 0], [50, 0], [100, 0]).by(0, -90, 12).up().names(), ['swipe up', 'swipe_end']);
  const four = hand().down([0, 0], [50, 0], [100, 0], [150, 0]).by(90, 10, 12).up();
  assert.deepEqual(four.events, [{ type: 'swipe', fingers: 4, direction: 'right' }, { type: 'swipe_end' }]);
});

const row = (n) => Array.from({ length: n }, (_, i) => [i * 50, 0]);
const swipes = (h) => h.events.filter((e) => e.type === 'swipe').map((e) => `${e.fingers} ${e.direction}`);

test('every direction works with three, four and five fingers', () => {
  const ways = { left: [-90, 5], right: [90, -5], up: [5, -90], down: [-5, 90] };
  for (const n of [3, 4, 5]) {
    for (const [name, [x, y]] of Object.entries(ways)) {
      const h = hand().down(...row(n)).by(x, y, 12).up().wait(500);
      assert.deepEqual(swipes(h), [`${n} ${name}`]);
      assert.ok(!h.names().some((e) => /click|move|scroll|down |tap/.test(e)), h.names().join());
    }
  }
});

test('fingers that land late still make one swipe', () => {
  const h = hand().down([0, 0], [50, 0]).by(-12, 0, 2).down([100, 0]).by(-90, 0, 12).up().wait(1000);
  assert.deepEqual(swipes(h), ['3 left']);
  assert.equal(h.events.filter((e) => e.type === 'scroll' && !e.finish).reduce((s, e) => s + Math.abs(e.dy), 0), 0);
  const late = hand().down([0, 0]).by(8, 0, 2).down([50, 0]).wait(20).down([100, 0]).by(0, 90, 12).up();
  assert.deepEqual(swipes(late), ['3 down']);
});

test('a short quick swipe counts, a twitch does not', () => {
  assert.deepEqual(swipes(hand().down(...row(3)).by(30, 0, 3).up()), ['3 right']);
  assert.deepEqual(hand().down(...row(3)).by(12, 0, 3).up().wait(300).names(), []);
});

test('sliding on repeats in both directions until the fingers lift', () => {
  const h = hand().down(...row(3)).by(170, 0, 30).by(-120, 0, 20).up();
  const steps = h.events.filter((e) => e.type === 'slide').map((e) => e.direction);
  assert.deepEqual(steps, ['right', 'right', 'left', 'left']);
  assert.equal(h.events.at(-1).type, 'swipe_end');
  assert.equal(hand().down(...row(3)).by(90, 0, 9).cancel().events.at(-1).type, 'swipe_end');
});

test('two fingers flick when fast and scroll when slow', () => {
  const flick = { flick: true, momentum: false };
  assert.deepEqual(hand(flick).down(...row(2)).by(-90, 0, 6).up().wait(500).events, [{ type: 'swipe', fingers: 2, direction: 'left' }]);
  assert.deepEqual(swipes(hand(flick).down(...row(2)).by(90, 0, 6).up()), ['2 right']);
  const slow = hand(flick).down(...row(2)).by(-120, 0, 60).up();
  assert.deepEqual(swipes(slow), []);
  assert.ok(slow.sum('scroll')[0] > 500, `${slow.sum('scroll')}`);
  const up = hand(flick).down(...row(2)).by(0, -120, 6).up();
  assert.ok(!swipes(up).length && up.sum('scroll')[1] > 400);
  assert.deepEqual(swipes(hand({ momentum: false }).down(...row(2)).by(-90, 0, 6).up()), []);
});

test('four and five finger taps, and squeezing', () => {
  assert.deepEqual(hand().down(...row(4)).wait(70).up().wait(300).events, [{ type: 'tap', fingers: 4 }]);
  assert.deepEqual(hand().down(...row(5)).wait(70).up().wait(300).events, [{ type: 'tap', fingers: 5 }]);
  for (const [scale, direction] of [[0.4, 'in'], [1.8, 'out']]) {
    const h = hand().down([0, 0], [160, 0], [0, 160], [160, 160]).scale(scale).up().wait(300);
    assert.deepEqual(h.events, [{ type: 'squeeze', direction }]);
  }
});

test('lifting one finger after a scroll does not move the cursor', () => {
  const h = hand({ momentum: false }).down([0, 0], [60, 0]).by(0, -60).up(1).by(50, 50).up();
  assert.deepEqual(h.sum('move'), [0, 0]);
});

test('a cancelled touch leaves nothing pressed', () => {
  for (const h of [
    hand().down([0, 0]).wait(500).by(20, 0).cancel(),
    hand().down([0, 0]).wait(50).up().cancel(),
    hand().down([0, 0]).wait(50).up().wait(50).down([0, 0]).cancel(),
  ]) {
    h.wait(1000);
    const held = h.events.reduce((n, e) => n + (e.type === 'down') - (e.type === 'up'), 0);
    assert.equal(held, 0, h.names().join());
  }
});

/** A minimal browser history. */
function fakeView() {
  const entries = [null];
  let at = 0;
  let listener;
  return {
    addEventListener: (_, f) => { listener = f; },
    history: {
      get state() { return entries[at]; },
      get length() { return entries.length; },
      pushState(s) { entries.splice(++at, Infinity, s); },
      replaceState(s) { entries[at] = s; },
      go(n) { queueMicrotask(() => { at += n; listener({ state: entries[at] }); }); },
    },
  };
}

test('back closes one screen at a time and ends at the list of laptops', async () => {
  const view = fakeView();
  const nav = new Navigation(() => {}, view);
  assert.equal(nav.top, 'home');
  nav.push('connect');
  nav.replace('remote'); // paired: back must not return to the pairing form
  nav.push('panel:keyboard');
  nav.replace('panel:media');
  nav.push('settings');
  const seen = [];
  for (let i = 0; i < 4; i++) { await nav.back(); seen.push(nav.top); }
  assert.deepEqual(seen, ['panel:media', 'remote', 'home', 'home']);
  nav.push('remote');
  nav.push('settings');
  await nav.home();
  assert.deepEqual(nav.stack, ['home']);
  // A reload keeps its place.
  nav.push('remote');
  assert.equal(new Navigation(() => {}, view).top, 'remote');
});

test('only the Tailscale range counts as away', () => {
  for (const host of ['100.64.0.1', '100.101.102.103', '100.127.255.254']) assert.ok(isAway(host), host);
  for (const host of ['100.63.0.1', '100.128.0.1', '10.100.64.1', '192.168.43.10', '100.64example.com']) assert.ok(!isAway(host), host);
});
