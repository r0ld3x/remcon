// One persistent WebSocket with pairing, heartbeat and automatic reconnection.

import { nonce, sign } from './crypto.js';

export const DEFAULT_PORT = 47800;
const CONNECT_TIMEOUT = 3500;
/** Over the internet, the first packets can take seconds to find a way. */
const AWAY_TIMEOUT = 8000;
const PING_IDLE = 2000;
const PING_HOLDING = 500;
const SILENCE_LIMIT = 6000;
/** Beyond this much unsent data, movement is summed instead of queued. */
const BACKLOG = 4096;
/** Close codes after which reconnecting on our own would be wrong. */
const FINAL = { 4001: 'replaced', 4002: 'stopped', 4003: 'unpaired' };

const round = (v) => Math.round(v * 100) / 100;
const clamp = (v) => Math.max(-1900, Math.min(1900, v));

/**
 * Accepts a QR link, "ip", "ip:port" or a URL. Returns null when it is none of these.
 * Phone number pads have no colon, so a comma or space before the port also works.
 */
export function parseAddress(text) {
  const match = /^\s*(?:(?:https?|wss?):\/\/)?([a-z0-9.-]*[a-z0-9])(?:[:, ]\s*(\d{1,5}))?(?:\/[^#]*)?(?:#pair=([\w-]+))?\s*$/i.exec(text);
  if (!match) return null;
  const port = match[2] ? Number(match[2]) : DEFAULT_PORT;
  const host = match[1].toLowerCase();
  if (port < 1 || port > 65535 || !/^(localhost|\d+\.\d+\.\d+\.\d+|[a-z][a-z0-9.-]*[a-z0-9])$/.test(host)) return null;
  if (/^\d/.test(host) && host.split('.').some((n) => Number(n) > 255)) return null;
  return { host, port, token: match[3] ?? null };
}

/** Whether this is a Tailscale address, which works from any network. */
export const isAway = (host) => /^100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\./.test(host);

/**
 * Events: status{state,reason,message}, welcome{...}, input{status,message},
 * paired{laptop}, moved{laptop}, error{code,message}, latency{ms}.
 */
export class Connection extends EventTarget {
  constructor({ locate = null } = {}) {
    super();
    this.locate = locate; // async (laptop) => {host, port} | null
    this.laptop = null;
    this.state = 'idle';
    this.held = new Set();
    this.attempt = 0;
    this.generation = 0;
    this.resetPending();
  }

  /** Control a paired laptop, and keep trying when the network drops. */
  connect(laptop) {
    this.stop();
    this.laptop = laptop;
    this.wanted = true;
    this.attempt = 0;
    this.open(laptop, null);
  }

  /** Pair with a code from the laptop. `method` is "qr" or "pin". */
  pair({ host, port }, method, code, deviceName) {
    this.stop();
    this.laptop = null;
    this.wanted = false;
    this.open({ host, port }, { method, code, deviceName });
  }

  stop() {
    this.wanted = false;
    this.generation++;
    clearTimeout(this.retryTimer);
    clearTimeout(this.openTimer);
    clearTimeout(this.pingTimer);
    if (this.socket) {
      if (this.state === 'connected') this.raw({ type: 'release_all' });
      this.socket.close(1000);
      this.socket = null;
    }
    this.held.clear();
    this.setState('idle');
  }

  /** Try again now, for example when the page becomes visible. */
  nudge() {
    if (!this.wanted || this.state === 'connected') return;
    this.attempt = 0;
    this.open(this.laptop, null);
  }

  open(target, pairing) {
    const generation = ++this.generation;
    clearTimeout(this.retryTimer);
    clearTimeout(this.openTimer);
    clearTimeout(this.pingTimer);
    this.socket?.close();
    this.resetPending();
    this.seq = 0;
    this.refused = null;
    this.setState('connecting');
    let socket;
    try {
      socket = new WebSocket(`ws://${target.host}:${target.port}/ws`);
    } catch {
      this.closed(1006, pairing);
      return;
    }
    this.socket = socket;
    const current = () => generation === this.generation;
    this.openTimer = setTimeout(() => {
      if (!current() || this.state === 'connected') return;
      this.generation++;
      socket.close();
      this.closed(1006, pairing);
    }, isAway(target.host) ? AWAY_TIMEOUT : CONNECT_TIMEOUT);

    const session = { client: nonce(), server: null, secret: null, id: null };
    socket.onmessage = ({ data }) => {
      if (!current()) return;
      this.lastHeard = Date.now();
      const message = JSON.parse(data);
      switch (message.type) {
        case 'hello': this.answer(message, target, pairing, session); break;
        case 'paired': this.finishPairing(message, target, pairing, session); break;
        case 'welcome': this.welcome(message, session, pairing); break;
        case 'input_state': this.fire('input', message.input); break;
        case 'pong': this.fire('latency', { ms: performance.now() - message.t }); break;
        case 'error':
          if (this.state !== 'connected') this.refused = message;
          this.fire('error', message);
          break;
        default:
      }
    };
    socket.onclose = ({ code }) => { if (current()) this.closed(code, pairing); };
  }

  answer(hello, target, pairing, session) {
    session.server = hello.nonce;
    this.found = { serverId: hello.server_id, name: hello.name, host: target.host, port: target.port };
    if (pairing) {
      this.raw({
        type: 'pair',
        method: pairing.method,
        device_name: pairing.deviceName,
        client_nonce: session.client,
        proof: sign(pairing.code, 'remcon-pair', session.server, session.client),
      });
    } else if (hello.server_id !== target.serverId) {
      // The address now belongs to a different laptop.
      this.socket.close();
    } else {
      session.secret = target.secret;
      this.raw({
        type: 'auth',
        device_id: target.deviceId,
        client_nonce: session.client,
        proof: sign(target.secret, 'remcon-auth', session.server, session.client, target.deviceId),
      });
    }
  }

  finishPairing(message, target, pairing, session) {
    const secret = sign(pairing.code, 'remcon-device', session.server, session.client, message.device_id);
    if (message.proof !== sign(secret, 'remcon-paired', session.client, session.server)) {
      this.refused = { code: 'pairing_failed', message: 'The laptop could not prove who it is.' };
      this.socket.close();
      return;
    }
    session.proof = message.proof;
    this.laptop = { ...this.found, deviceId: message.device_id, secret };
    this.wanted = true;
    this.fire('paired', { laptop: this.laptop });
  }

  welcome(message, session, pairing) {
    const expected = pairing
      ? session.proof
      : sign(session.secret, 'remcon-server', session.client, session.server);
    if (!expected || message.proof !== expected) {
      this.refused = { code: 'auth_failed', message: 'This is not the laptop you paired with.' };
      this.socket.close();
      return;
    }
    clearTimeout(this.openTimer);
    this.attempt = 0;
    this.lastHeard = Date.now();
    this.setState('connected');
    this.fire('welcome', message);
    this.fire('input', message.input);
    this.beat();
  }

  closed(code, pairing) {
    clearTimeout(this.openTimer);
    clearTimeout(this.pingTimer);
    this.socket = null;
    this.held.clear();
    const refused = this.refused;
    const unknown = refused?.code === 'unknown_device' || refused?.code === 'auth_failed';
    const reason = refused?.code === 'paused' ? 'stopped' : unknown ? 'unpaired' : FINAL[code];
    if (!this.wanted || reason || pairing) {
      // Pairing that got as far as a saved laptop carries on as a normal connection.
      if (pairing && this.laptop && !reason) { this.schedule(); return; }
      this.wanted = false;
      this.setState('idle', reason ?? 'failed', refused?.message);
      return;
    }
    this.schedule();
  }

  schedule() {
    this.attempt++;
    const delay = Math.min(4000, 250 * 2 ** Math.min(this.attempt - 1, 5));
    this.setState('reconnecting', null, null);
    const generation = this.generation;
    this.retryTimer = setTimeout(async () => {
      // The laptop may have a new address after rejoining the hotspot.
      if (this.locate && this.attempt >= 2) {
        const place = await this.locate(this.laptop).catch(() => null);
        if (generation !== this.generation || !this.wanted) return;
        if (place && (place.host !== this.laptop.host || place.port !== this.laptop.port)) {
          this.laptop = { ...this.laptop, ...place };
          this.fire('moved', { laptop: this.laptop });
        }
      }
      if (generation === this.generation && this.wanted) this.open(this.laptop, null);
    }, delay);
  }

  beat() {
    clearTimeout(this.pingTimer);
    if (this.state !== 'connected') return;
    if (Date.now() - this.lastHeard > SILENCE_LIMIT) {
      const socket = this.socket;
      this.generation++;
      socket.close();
      this.closed(1006, null);
      return;
    }
    this.raw({ type: 'ping', t: performance.now() });
    this.pingTimer = setTimeout(() => this.beat(), this.held.size ? PING_HOLDING : PING_IDLE);
  }

  /** Send one input event. Dropped when not connected: stale input is worse than none. */
  send(event) {
    if (this.state !== 'connected') return false;
    if (event.type === 'move' || event.type === 'scroll') {
      this.pending[event.type].dx += event.dx;
      this.pending[event.type].dy += event.dy;
      if (event.type === 'scroll' && event.finish) this.pending.scroll.finish = true;
      if (this.socket.bufferedAmount < BACKLOG) this.flush();
      else this.flushTimer ??= setTimeout(() => this.flush(), 16);
      return true;
    }
    this.flush();
    const hold = event.key ?? event.button;
    const before = this.held.size;
    if (event.type.endsWith('_down')) this.held.add(hold);
    else if (event.type.endsWith('_up') || event.type === 'click') this.held.delete(hold);
    else if (event.type === 'release_all') this.held.clear();
    this.raw({ ...event, seq: ++this.seq });
    // Start the faster heartbeat before the laptop's hold timeout can pass.
    if (!before && this.held.size) this.beat();
    return true;
  }

  flush() {
    clearTimeout(this.flushTimer);
    this.flushTimer = null;
    const { move, scroll } = this.pending;
    if (this.state === 'connected') {
      if (move.dx || move.dy) {
        this.raw({ type: 'move', dx: round(clamp(move.dx)), dy: round(clamp(move.dy)), seq: ++this.seq });
      }
      if (scroll.dx || scroll.dy || scroll.finish) {
        this.raw({
          type: 'scroll', dx: round(clamp(scroll.dx)), dy: round(clamp(scroll.dy)),
          ...(scroll.finish && { finish: true }), seq: ++this.seq,
        });
      }
    }
    this.resetPending();
  }

  resetPending() {
    this.pending = { move: { dx: 0, dy: 0 }, scroll: { dx: 0, dy: 0, finish: false } };
  }

  raw(message) {
    if (this.socket?.readyState === 1) this.socket.send(JSON.stringify(message));
  }

  setState(state, reason = null, message = null) {
    if (state === this.state && !reason) return;
    this.state = state;
    this.fire('status', { state, reason, message, attempt: this.attempt });
  }

  fire(type, detail) {
    this.dispatchEvent(new CustomEvent(type, { detail }));
  }
}
