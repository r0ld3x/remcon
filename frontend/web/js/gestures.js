// Turns raw finger positions into pointer actions. No DOM, so it can be tested on its own.

const TAP_SLOP = 6; // px a finger may drift and still count as a tap
const TAP_TIME = 230; // ms
const TAP_DRAG_GAP = 180; // ms after a tap in which a new touch starts a drag
const LONG_PRESS = 450; // ms
const SWIPE_DISTANCE = 48; // px
const SHORT_SWIPE = 22; // px that is enough when the fingers lift right away
const SLIDE_STEP = 56; // px of further sliding per repeated step
const FLICK_TIME = 140; // ms in which two fingers must cover SWIPE_DISTANCE to flick
const LANDING_TIME = 200; // ms for all fingers of one gesture to touch down
const SQUEEZE_START = 32; // px each of four or more fingers moves towards or from the middle
const MOST_FINGERS = 5;
const PINCH_START = 26; // px of spread before two fingers count as a pinch
const ZOOM_STEP = 34; // px of spread per zoom step
const SCROLL_PER_PX = 5; // wheel units (120 per notch) for each px
const MAX_GAIN_SPEED = 4; // px/ms where acceleration stops growing

export const DEFAULTS = {
  speed: 1.5,
  acceleration: 0.5,
  scrollSpeed: 1,
  naturalScroll: true,
  momentum: true,
  tapToClick: true,
  tapDrag: true,
  longPressDrag: true,
  flick: false, // two-finger sideways flicks are swipes instead of scrolling
};

/**
 * `emit(event)` receives: move{dx,dy}, down{button}, up{button}, click{button},
 * scroll{dx,dy,finish}, zoom{steps}, swipe{fingers,direction}, tap{fingers} for four or
 * more, squeeze{direction: "in"|"out"}. After a swipe with three or more fingers come
 * slide{fingers,direction} for every further step, and one swipe_end.
 */
export class Gestures {
  constructor(emit, settings = {}, clock = {}) {
    this.emit = emit;
    this.settings = { ...DEFAULTS, ...settings };
    this.setTimer = clock.setTimer ?? ((f, ms) => setTimeout(f, ms));
    this.clearTimer = clock.clearTimer ?? ((id) => clearTimeout(id));
    this.fingers = new Map();
    this.mode = 'idle';
    this.tapTimer = null; // a tap whose button is still down, waiting for a drag
    this.pressTimer = null;
    this.glideTimer = null;
    this.dragging = false;
  }

  /** `touches`: every finger on the pad now, as {id,x,y}. */
  start(touches, now) {
    this.stopGlide();
    if (this.fingers.size === 0) {
      this.mode = 'undecided';
      this.startTime = now;
      this.most = 0;
      this.moved = false;
      this.afterTap = this.tapTimer !== null;
      if (this.afterTap) this.clearTap();
      this.origins = new Map();
    }
    this.sync(touches);
    for (const [id, f] of this.fingers) if (!this.origins.has(id)) this.origins.set(id, { ...f });
    this.most = Math.max(this.most, this.fingers.size);
    this.clearPress();
    if (this.fingers.size === 1 && !this.afterTap && this.settings.longPressDrag) {
      this.pressTimer = this.setTimer(() => {
        this.pressTimer = null;
        if (this.mode === 'undecided' && !this.moved) this.beginDrag();
      }, LONG_PRESS);
    }
    // Fingers rarely land together: two may have begun to scroll before the third arrives.
    const landing = now - this.startTime < LANDING_TIME;
    if (this.fingers.size > 2 && landing && (this.mode === 'scroll' || this.mode === 'pinch')) {
      if (this.mode === 'scroll') this.emit({ type: 'scroll', dx: 0, dy: 0, finish: true });
      this.mode = 'undecided';
    }
    if (this.fingers.size > 1 && (this.mode === 'pointer' || this.mode === 'undecided')) {
      // A second finger changes what the gesture means; measure it from here.
      if (this.dragging) return;
      if (this.afterTap) { this.emit({ type: 'up', button: 'left' }); this.afterTap = false; }
      this.mode = 'undecided';
      this.origins = new Map([...this.fingers].map(([id, f]) => [id, { ...f }]));
      this.spread = this.spreadNow();
      this.radius = this.radiusNow();
      this.flickStart = null;
    }
  }

  move(touches, now) {
    const before = new Map([...this.fingers].map(([id, f]) => [id, { ...f }]));
    this.sync(touches);
    const n = this.fingers.size;
    if (n === 0) return;
    let dx = 0;
    let dy = 0;
    for (const [id, f] of this.fingers) {
      const b = before.get(id);
      if (b) { dx += f.x - b.x; dy += f.y - b.y; }
    }
    dx /= n;
    dy /= n;
    const dt = Math.max(1, now - (this.lastTime ?? now - 8));
    this.lastTime = now;

    if (this.mode === 'undecided') {
      const travel = this.travel();
      if (n === 1) {
        if (Math.hypot(travel.x, travel.y) < TAP_SLOP) return;
        this.moved = true;
        this.clearPress();
        if (this.afterTap) { this.dragging = true; this.afterTap = false; }
        this.mode = 'pointer';
      } else if (n === 2) {
        const opened = Math.abs(this.spreadNow() - this.spread);
        const distance = Math.hypot(travel.x, travel.y);
        if (opened > PINCH_START && opened > distance * 1.6) {
          this.moved = true;
          this.mode = 'pinch';
          this.spread = this.spreadNow();
        } else if (distance > TAP_SLOP) {
          this.moved = true;
          this.flickStart ??= now;
          if (this.settings.flick && Math.abs(travel.x) > Math.abs(travel.y) * 2) {
            // Fast is a flick, slower is scrolling. Wait a moment to tell which.
            if (Math.abs(travel.x) >= SWIPE_DISTANCE && now - this.flickStart <= FLICK_TIME) {
              this.mode = 'done';
              this.emit({ type: 'swipe', fingers: 2, direction: travel.x < 0 ? 'left' : 'right' });
              return;
            }
            if (now - this.flickStart <= FLICK_TIME) return;
            // It was scrolling: make up for the wait.
            dx = travel.x;
            dy = travel.y;
          }
          this.mode = 'scroll';
          this.velocity = { x: 0, y: 0 };
          this.axis = Math.abs(travel.y) >= Math.abs(travel.x) ? 'y' : 'x';
        } else return;
      } else {
        const distance = Math.hypot(travel.x, travel.y);
        const squeezed = this.radiusNow() - this.radius;
        if (distance > TAP_SLOP || Math.abs(squeezed) > TAP_SLOP) this.moved = true;
        if (n >= 4 && Math.abs(squeezed) > SQUEEZE_START && Math.abs(squeezed) > distance) {
          this.mode = 'done';
          this.emit({ type: 'squeeze', direction: squeezed < 0 ? 'in' : 'out' });
        } else if (distance >= SWIPE_DISTANCE && distance > Math.abs(squeezed)) {
          this.swipe(travel);
        }
        return;
      }
    }

    if (this.mode === 'swipe') {
      this.slid.x += dx;
      this.slid.y += dy;
      const axis = this.swipeAxis;
      while (Math.abs(this.slid[axis]) >= SLIDE_STEP) {
        const forward = this.slid[axis] > 0;
        this.slid[axis] -= forward ? SLIDE_STEP : -SLIDE_STEP;
        const direction = axis === 'x' ? (forward ? 'right' : 'left') : (forward ? 'down' : 'up');
        this.emit({ type: 'slide', fingers: this.swipeFingers, direction });
      }
      return;
    }

    if (this.mode === 'pointer') {
      // While a drag is held, a second finger does not disturb it.
      if (dx === 0 && dy === 0) return;
      const speed = Math.min(Math.hypot(dx, dy) / dt, MAX_GAIN_SPEED);
      const gain = this.settings.speed * (1 + this.settings.acceleration * speed);
      this.emit({ type: 'move', dx: dx * gain, dy: dy * gain });
    } else if (this.mode === 'scroll' && n >= 2) {
      this.scroll(dx, dy, dt);
    } else if (this.mode === 'pinch' && n === 2) {
      const steps = Math.trunc((this.spreadNow() - this.spread) / ZOOM_STEP);
      if (steps) {
        this.spread += steps * ZOOM_STEP;
        this.emit({ type: 'zoom', steps });
      }
    }
  }

  end(touches, now) {
    if (this.mode === 'undecided' && this.fingers.size >= 3 && touches.length < this.fingers.size) {
      const travel = this.travel();
      if (Math.hypot(travel.x, travel.y) >= SHORT_SWIPE) this.swipe(travel);
    }
    if (this.mode === 'swipe') this.endSwipe();
    this.sync(touches);
    if (this.fingers.size > 0) {
      // Remaining fingers of a multi-finger gesture must not move the cursor.
      if (this.mode === 'scroll') this.finishScroll(now);
      if (this.most > 1 && !this.dragging && (this.moved || this.mode !== 'undecided')) {
        this.mode = 'done';
      }
      return;
    }
    this.clearPress();
    if (this.mode === 'scroll') this.finishScroll(now);
    if (this.dragging) {
      this.dragging = false;
      this.emit({ type: 'up', button: 'left' });
    } else {
      const tap = !this.moved && this.mode === 'undecided' && now - this.startTime < TAP_TIME;
      if (this.afterTap) this.emit({ type: 'up', button: 'left' });
      if (tap && this.settings.tapToClick) this.tap();
    }
    this.afterTap = false;
    this.mode = 'idle';
    this.lastTime = undefined;
  }

  /** The system took the touch away: undo anything unfinished, click nothing. */
  cancel() {
    this.clearPress();
    this.stopGlide();
    if (this.tapTimer !== null) { this.clearTap(); this.afterTap = true; }
    if (this.dragging || this.afterTap) this.emit({ type: 'up', button: 'left' });
    if (this.mode === 'scroll') this.emit({ type: 'scroll', dx: 0, dy: 0, finish: true });
    if (this.mode === 'swipe') this.endSwipe();
    this.fingers.clear();
    this.dragging = false;
    this.afterTap = false;
    this.mode = 'idle';
    this.lastTime = undefined;
  }

  tap() {
    if (this.most === 2) return this.emit({ type: 'click', button: 'right' });
    if (this.most === 3) return this.emit({ type: 'click', button: 'middle' });
    if (this.most > 3) return this.emit({ type: 'tap', fingers: Math.min(this.most, MOST_FINGERS) });
    if (!this.settings.tapDrag) return this.emit({ type: 'click', button: 'left' });
    // Press at once and release a moment later, so touching again can turn it into a drag.
    this.emit({ type: 'down', button: 'left' });
    this.tapTimer = this.setTimer(() => {
      this.tapTimer = null;
      this.emit({ type: 'up', button: 'left' });
    }, TAP_DRAG_GAP);
    return undefined;
  }

  swipe(travel) {
    const horizontal = Math.abs(travel.x) > Math.abs(travel.y);
    const direction = horizontal
      ? (travel.x < 0 ? 'left' : 'right')
      : (travel.y < 0 ? 'up' : 'down');
    this.mode = 'swipe';
    this.swipeAxis = horizontal ? 'x' : 'y';
    this.swipeFingers = Math.min(this.most, MOST_FINGERS);
    this.slid = { x: 0, y: 0 };
    this.emit({ type: 'swipe', fingers: this.swipeFingers, direction });
  }

  endSwipe() {
    this.mode = 'done';
    this.emit({ type: 'swipe_end' });
  }

  beginDrag() {
    this.dragging = true;
    this.mode = 'pointer';
    this.emit({ type: 'down', button: 'left', longPress: true });
  }

  scroll(dx, dy, dt) {
    // Keep to one axis unless the fingers clearly move diagonally.
    if (this.axis === 'y' && Math.abs(dx) < Math.abs(dy) * 0.6) dx = 0;
    if (this.axis === 'x' && Math.abs(dy) < Math.abs(dx) * 0.6) dy = 0;
    const scale = SCROLL_PER_PX * this.settings.scrollSpeed * (this.settings.naturalScroll ? -1 : 1);
    const x = dx * scale;
    const y = dy * scale;
    const blend = Math.min(1, dt / 40);
    this.velocity.x += (x / dt - this.velocity.x) * blend;
    this.velocity.y += (y / dt - this.velocity.y) * blend;
    if (x || y) this.emit({ type: 'scroll', dx: x, dy: y });
  }

  finishScroll(now) {
    const { x, y } = this.velocity;
    const resting = now - (this.lastTime ?? now) > 60;
    this.mode = 'done';
    if (!this.settings.momentum || resting || Math.hypot(x, y) < 1) {
      this.emit({ type: 'scroll', dx: 0, dy: 0, finish: true });
      return;
    }
    const FRAME = 16;
    let vx = x;
    let vy = y;
    const glide = () => {
      vx *= 0.94;
      vy *= 0.94;
      const done = Math.hypot(vx, vy) < 0.08;
      this.emit({ type: 'scroll', dx: vx * FRAME, dy: vy * FRAME, finish: done });
      this.glideTimer = done ? null : this.setTimer(glide, FRAME);
    };
    this.glideTimer = this.setTimer(glide, FRAME);
  }

  stopGlide() {
    if (this.glideTimer === null) return;
    this.clearTimer(this.glideTimer);
    this.glideTimer = null;
    this.emit({ type: 'scroll', dx: 0, dy: 0, finish: true });
  }

  sync(touches) {
    const ids = new Set();
    for (const { id, x, y } of touches) { ids.add(id); this.fingers.set(id, { x, y }); }
    for (const id of [...this.fingers.keys()]) if (!ids.has(id)) this.fingers.delete(id);
  }

  travel() {
    let x = 0;
    let y = 0;
    for (const [id, f] of this.fingers) {
      const o = this.origins.get(id) ?? f;
      x += f.x - o.x;
      y += f.y - o.y;
    }
    return { x: x / this.fingers.size, y: y / this.fingers.size };
  }

  spreadNow() {
    const [a, b] = this.fingers.values();
    return a && b ? Math.hypot(a.x - b.x, a.y - b.y) : 0;
  }

  /** Average distance of the fingers from their middle. */
  radiusNow() {
    const all = [...this.fingers.values()];
    const x = all.reduce((sum, f) => sum + f.x, 0) / all.length;
    const y = all.reduce((sum, f) => sum + f.y, 0) / all.length;
    return all.reduce((sum, f) => sum + Math.hypot(f.x - x, f.y - y), 0) / all.length;
  }

  clearTap() { this.clearTimer(this.tapTimer); this.tapTimer = null; }
  clearPress() { if (this.pressTimer !== null) this.clearTimer(this.pressTimer); this.pressTimer = null; }
}
