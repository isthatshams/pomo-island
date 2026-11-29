# Pomo Island

A menu-bar Pomodoro timer that also keeps your timesheet.

At the end of every focus block, a small island drops down from the notch (or the top of the screen)
and asks a few quick questions: which task you worked on, what you did, how it went. The answers
build a time log you can review, edit and export. If you track time in Jira with Tempo, Pomo Island
can turn each day into worklogs and send them for you.

## Features

- **Focus timer:** 20-minute blocks by default, with short and long breaks. It starts and stops
  with your working hours.
- **Check-ins:** questions you set yourself (task, text, rating, choice, yes/no, tags). Snooze them,
  or call one up any time with <kbd>Cmd/Ctrl</kbd> + <kbd>Shift</kbd> + <kbd>Space</kbd>.
- **History:** every block for each day. You can fix, add or delete entries, and export them.
- **Jira and Tempo:** pulls your open Jira issues into the task picker. You can review a day and
  send it to Tempo as one worklog per issue, or turn on automatic sending after working hours. Later
  edits update the worklogs already in Tempo instead of creating duplicates.
- **Updates itself:** it checks GitHub Releases and installs a new version from **Settings → Updates**.
- **Private by default:** everything is stored in a local SQLite database. API tokens go in the
  system keychain, never in the database.

## Install

Download the latest build from [Releases](../../releases). Later versions install from
**Settings → Updates**; on `.deb` and `.rpm` installs that asks for your password. CI builds of
unreleased changes are under [Actions](../../actions).

| Platform | File |
| --- | --- |
| macOS 13+ (Apple Silicon) | `.dmg` |
| Debian / Ubuntu | `.deb` |
| Fedora / openSUSE | `.rpm` |
| Other Linux | `.AppImage` |

The macOS build isn't notarized. The first time, right-click the app and choose **Open**.

### Linux notes

Linux support is newer and has fewer features than macOS:

- The island is a regular always-on-top window at the top centre of your primary screen, since there's
  no notch. It works best on X11. Some Wayland compositors ignore window positions and global
  shortcuts.
- Tokens are stored in the Secret Service keyring (GNOME Keyring or KWallet), so one needs to be running.
- Idle detection and sounds are macOS-only for now.
- The tray icon needs AppIndicator support. On GNOME, that means the AppIndicator extension.

## Connecting Jira and Tempo

1. Open **Settings → Timesheet sync**.
2. **Jira:** enter your site (`yourcompany.atlassian.net`), your email and an
   [Atlassian API token](https://id.atlassian.com/manage-profile/security/api-tokens). The default
   filter is your open, assigned issues. You can change the JQL.
3. **Tempo:** paste a token from Tempo → Settings → API integration.
4. Send a day from **History → Send to Tempo**, or turn on **Send automatically**.

## Build from source

You need [Rust](https://rustup.rs), Node 20+ and [pnpm](https://pnpm.io).

```sh
pnpm install
pnpm tauri dev                     # run in development
pnpm tauri build                   # macOS: .app + .dmg
cd src-tauri && cargo test --lib   # tests
```

On Linux, install the system libraries first (Debian/Ubuntu):

```sh
sudo apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev \
  libdbus-1-dev libxdo-dev libssl-dev build-essential pkg-config patchelf file
pnpm tauri build --bundles deb,rpm,appimage
```

Builds for both platforms run on GitHub Actions for pushes to `main` and pull requests.

## Releasing

1. Set the new version in `src-tauri/tauri.conf.json`, `package.json` and `src-tauri/Cargo.toml`, then
   run `cargo check` in `src-tauri` so `Cargo.lock` follows. Commit and push.
2. Tag that commit and push the tag: `git tag v0.2.0 && git push origin v0.2.0`.

Actions builds both platforms, signs the update files and publishes the release once `latest.json`
lists every platform. Installed apps pick it up from there.

Signing needs the `TAURI_SIGNING_PRIVATE_KEY` repository secret, matching the public key in
`tauri.conf.json`. Keep a backup of that key: installed apps reject updates signed with any other.
If you fork the project, generate your own with `pnpm tauri signer generate` and change the public
key and update address.

## Stack

[Tauri 2](https://tauri.app) with a Rust core, React 19 + TypeScript + Vite for the UI, and SQLite
through rusqlite. On macOS, the island is a native non-activating `NSPanel`, so answering a check-in
doesn't take focus away from the app you're working in.
