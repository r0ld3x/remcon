# Releasing

GitHub builds and publishes everything. Each push to `main` runs the tests and builds all
packages. If the version in `Cargo.toml` has no release yet, they are also published as one.

## Publish a new version

1. Raise `version` in `Cargo.toml`. Every package takes its version from there.
2. Run `cargo check`, so `Cargo.lock` follows.
3. Add a `## <version>` section to `CHANGELOG.md`. It becomes the release notes.
4. Push to `main`.

The release appears after all builds succeed. If one fails, nothing is published; fix it and
push again. Packages from other pushes are kept for 14 days under **Actions**.

## The Android signing key

Android installs an update only when it is signed with the same key as the installed app.
Without a key of your own, every release gets a throwaway one, and people must uninstall
the old app first. To keep one key:

1. Print your key as text. This uses your computer's Android debug key, which also signs the
   apps you build yourself:

   ```bash
   base64 -w0 ~/.android/debug.keystore
   ```

2. On GitHub, open **Settings > Secrets and variables > Actions > New repository secret**, name
   it `ANDROID_KEYSTORE_BASE64`, and paste the text.

Anyone who has this key can sign an update to your app. Keep a backup, and never commit it.

## Build the packages yourself

With Docker running, `packaging/build/build.sh` builds everything except the Android app into
`dist/`. Name `linux`, `arch` or `windows` for only one of them.
