# Contributing

Thanks for helping. Bug reports, tests on systems we have not tried, documentation and code are
all welcome. Tests on real Windows computers, GNOME and Sway or Hyprland are especially useful.

## Reporting a bug

Open an issue with your system, desktop, phone and remcon version, the steps, and what
happened. The output of `remcon doctor` helps; remove addresses you do not want to share.
Report vulnerabilities [privately](SECURITY.md) instead.

## Setting up

You need Rust 1.88 or newer and Node.js 22 or newer. [Installing](docs/INSTALL.md) lists the
system packages, and what the Android app needs in addition.

```bash
git clone https://github.com/r0ld3x/remcon.git
```

```bash
cd remcon && cargo build
```

Run the server without letting it touch your mouse or keyboard:

```bash
cargo run -p remcon -- --backend dry-run
```

Debug builds read `frontend/web/` from disk, so reloading the page shows interface changes.
[Architecture](docs/ARCHITECTURE.md) explains where things are.

## Before you send a change

These must pass:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets --locked -- -D warnings
```

```bash
cargo test --workspace --locked
```

```bash
node --test frontend/tests/*.mjs
```

Then:

- **Keep to one topic** per pull request, and say why the change is needed.
- **Add a test** for a fix or feature where one is possible. Gestures are tested in
  `frontend/tests/ui.test.mjs` with a simulated hand.
- **Update the docs** when behavior changes: `docs/PROTOCOL.md` for messages,
  `docs/USER_GUIDE.md` for anything people see, and `CHANGELOG.md`.
- **Try it on a real phone** if you changed touch handling, and say which one.

## Style

- Rust follows `cargo fmt`. The interface is plain JavaScript modules: no framework, no build step.
- Comments explain why, not what.
- Treat everything from the phone as untrusted: validate it in `backend/src/protocol.rs`.
- New dependencies need a good reason.
- Never commit signing keys, `keystore.properties` or anything from `dist/`.

By contributing, you agree that your work is published under the [MIT license](LICENSE).
