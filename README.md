<div align="center">
<br />
<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/brand/lockup-light.svg" />
  <img src="docs/brand/lockup-dark.svg" width="360" alt="Octerm" />
</picture>

**A fast, native SSH client: terminal, files, keys and tunnels in one small window.**

**[Download](#download)** &nbsp;·&nbsp; **[Features](#features)** &nbsp;·&nbsp; **[Sync](#cloud-sync)** &nbsp;·&nbsp; **[Screenshots](#screenshots)** &nbsp;·&nbsp; **[Build](#building-from-source)**

<br />

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/servers-dark.png" />
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/servers-light.png" />
  <img src="docs/screenshots/servers-dark.png" width="900" alt="Octerm's server list: servers grouped into Production, Staging and Home lab, each card with its OS mark, address and tags" />
</picture>

</div>

<br />

Octerm is one Rust binary built on [egui](https://github.com/emilk/egui) and
[russh](https://github.com/Eugeny/russh). There is no Electron and no account: it starts
instantly, keeps everything on your computer, and syncs between your devices only if you ask it
to, through your own Cloudflare account and end-to-end encrypted.

- **Servers, organised** - groups whose settings servers inherit (user, key, port, jump server,
  colours), tags, search, grid or list, and import from `~/.ssh/config`.
- **A real terminal** - xterm-256color and truecolor, mouse reporting, scrollback search, copy on
  select, 12 colour schemes, system monospace fonts, offline colour emoji and local shell tabs.
- **Files on the server** - a file manager with upload, download, move, permissions and a built-in
  editor with syntax colours, or open a remote file in your own app and it uploads every save.
- **Jump servers and tunnels** - connect through bastions (the status bar shows the route), and run
  local, remote and SOCKS5 forwards that can start with the app.
- **Keys and fingerprints** - generate Ed25519, ECDSA or RSA keys, install them on a server in one
  step, and check every server's host key on each connection.
- **Secrets sealed at rest** - passwords, passphrases and private keys are encrypted with Windows
  DPAPI, or with a key in the macOS Keychain or the Linux keyring, so only your account can read them.
- **Sync you own** - a free Cloudflare Worker and D1 database in your own account, set up with one
  token. Devices join with a code or a QR scan; nothing leaves a device unencrypted.
- **Fluid, quiet UI** - dark navy or warm light themes with a crossfade, eased hovers and dialogs
  that rise into place.

<br />

## Screenshots

<table>
  <tr>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/terminal-light.png" />
        <img src="docs/screenshots/terminal-dark.png" alt="A terminal session on web-01 reached through a bastion, showing system information and a docker ps listing" />
      </picture>
      <p align="center"><sub><b>Terminal</b> - jump servers shown as a "via" route in the toolbar</sub></p>
    </td>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/files-light.png" />
        <img src="docs/screenshots/files-dark.png" alt="The file manager listing a server's home folder with upload, download and paste buttons" />
      </picture>
      <p align="center"><sub><b>Files</b> - browse, upload, move and edit on the server</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/editor-light.png" />
        <img src="docs/screenshots/editor-dark.png" alt="The built-in editor showing a docker-compose.yml file with YAML syntax colours" />
      </picture>
      <p align="center"><sub><b>Editor</b> - syntax colours for 20 languages, Ctrl+S saves</sub></p>
    </td>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/sftp-light.png" />
        <img src="docs/screenshots/sftp-dark.png" alt="The SFTP view with the local computer on the left and the server on the right" />
      </picture>
      <p align="center"><sub><b>SFTP</b> - two panes, drag and drop, folder transfers</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/server-form-light.png" />
        <img src="docs/screenshots/server-form-dark.png" alt="The server editor with General, Login and Advanced tabs, and tags shown as chips" />
      </picture>
      <p align="center"><sub><b>Server editor</b> - general, login and advanced settings</sub></p>
    </td>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/pair-light.png" />
        <img src="docs/screenshots/pair-dark.png" alt="The Add a device dialog with a QR code, the sync server name and a pairing code" />
      </picture>
      <p align="center"><sub><b>Add a device</b> - scan the QR code or type the pairing code</sub></p>
    </td>
  </tr>
  <tr>
    <td colspan="2">
      <picture>
        <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/access-light.png" />
        <img src="docs/screenshots/access-dark.png" alt="History, Access log: connections grouped by day, each with the server, the device it came from, its duration and addresses" />
      </picture>
      <p align="center"><sub><b>Access log</b> - which server was reached, from which device and address</sub></p>
    </td>
  </tr>
</table>

<br />

## Download

Get them from the [latest release](../../releases/latest).

| File | What it is |
| --- | --- |
| `octerm-<version>-setup.exe` | Installer for Windows 10 and 11 (x64). Installs for your user without asking for admin and adds a Start menu entry (and, if you want, a desktop shortcut). |
| `octerm-<version>-windows-x64-portable.zip` | Portable Windows build. Unzip anywhere and run `Octerm.exe`. Servers, keys and settings stay in the `data` folder beside it. |
| `octerm-<version>-macos-universal.dmg` | macOS 11 or newer, one app for both Apple silicon and Intel. Drag Octerm to Applications. The `.zip` holds the same app. |
| `octerm-<version>-linux-x86_64.tar.gz` | Linux on x86-64 (glibc 2.35 or newer: Ubuntu 22.04, Debian 12, Fedora 36 and later). Unpack and run `./octerm`, or `./install.sh` to add it to your applications menu. |
| `octerm-<version>-linux-aarch64.tar.gz` | The same for 64-bit ARM Linux. |

None of the files are code-signed yet. Windows SmartScreen may warn about an unrecognized app:
choose **More info → Run anyway**. macOS says the app cannot be checked for malicious software: open
it once with right-click → **Open** (or System Settings → Privacy & Security → **Open Anyway**).
`SHA256SUMS.txt` on the release page lists the checksums of every file.

The macOS and Linux builds are new and less tested than the Windows one; reports are welcome.

### Updates

Choose **Settings → About → Check now** to check GitHub for a newer stable release. By default,
Octerm only shows a notification. Turn on **Automatically check and download** to check at launch
and daily while open. Octerm downloads the matching package in the background and verifies its
SHA-256 digest. If you dismiss the download notification once the package is ready, choose
**Show update** in Settings → About to reopen it.

The Windows installer opens only when you click **Install**. On macOS, open the disk image
from the notification. On portable Windows and Linux, open the archive and unpack it manually.
Keep your existing portable `data` folder when replacing the executable.

<br />

## Features

<details open>
<summary><b>Servers</b></summary>
<br />

Groups, with settings that servers inherit (user, key, port, jump server, terminal colours). Grid
or list view, search, sort, tags (type a comma or press Enter to add one), duplicate, and Save &
connect. Each server shows the mark of its operating system once Octerm has seen it (Ubuntu,
Debian, Fedora, the Red Hat family, Arch, Manjaro, Alpine, openSUSE, NixOS, Raspberry Pi OS, BSD,
macOS, Windows, Linux). Servers can be imported from `~/.ssh/config`, including `IdentityFile` keys
and `ProxyJump`.

Press `Ctrl+Shift+P` for **Quick connect**. Search for a saved server and choose Terminal, Files
or SFTP on the same row. Recent servers appear first, in the order you used them on this device.

Anything that cannot be undone asks first: deleting a server, group, key, tunnel or command,
removing a synced device, making a new recovery key, and closing an editor with unsaved changes.
</details>

<details>
<summary><b>Terminal</b></summary>
<br />

xterm-256color and truecolor, the alternate screen, bracketed paste, mouse reporting, scrollback
with Shift+PgUp/PgDn, search in the scrollback, copy on select, right-click paste, font zoom, a
blinking block, bar or underline cursor, keyword highlighting, a visual bell, and per-session logs.
Connections can go through jump servers and support agent forwarding, compression, keep-alive, a
startup command and post-quantum key exchange. **Reconnect** picks up changes to a saved server
and its group. Local tabs run PowerShell, PowerShell 7, Command Prompt, WSL or Git Bash on Windows
and your login shell on macOS and Linux.

Colour emoji work offline in the terminal and the rest of Octerm. Flags, skin tones and joined
emoji stay together when text wraps. Select either half of a wide character to copy it in full.
</details>

<details>
<summary><b>Files and SFTP</b></summary>
<br />

**Files** is a file manager for the server alone ("Browse files" on a server card, its right-click
menu, the terminal toolbar or the command palette). Upload through the file picker or by dropping
files on the window, download to a folder you choose, new file and folder, rename (type a full path
to move), cut and paste between folders, permissions and delete. "Open on this computer" opens a
remote file in its own app (VS Code, Notepad++, an image viewer…) and uploads it back every time you
save.

**SFTP** shows the local computer and the server side by side, with drag and drop, multi-select
and folder transfers with progress and cancel. Click a pane or press `F6` to switch sides.
Shortcuts act on visible items in the highlighted pane. If the current folder fails to load,
choose **Retry** to request its contents again.

Uploading, downloading, pasting or renaming onto a name that already exists asks before it replaces
the file, and lists every name that clashes. Uploads and downloads write to a temporary file
before replacing the destination.

Both have a built-in editor with syntax colours for shell, Python, JS/TS, JSON, YAML, INI/TOML,
`.env`, nginx, Dockerfile, SQL, Rust, Go, the C family, PHP, Ruby, Lua, HTML/XML, CSS and Markdown.
The language is detected from the file name or its `#!` line and can be changed from the editor.
The editor marks a revision as saved only after the server confirms it. If saving fails, your
draft stays open so you can try again.
</details>

<details>
<summary><b>Keys, tunnels, commands, fingerprints and history</b></summary>
<br />

- **Keys** - generate Ed25519, ECDSA or RSA keys, import existing ones (with or without a
  passphrase), copy the public key, export, and install a public key on a server in one step.
- **Tunnels** - local, remote and dynamic (SOCKS5) port forwards with live status and traffic.
  Rules can start with the app.
- **Commands** - saved commands with `{{name}}` placeholders that are filled in when the command
  runs, from the side panel of any terminal or from the command palette.
- **Fingerprints** - server keys are checked on every connection. A new key asks for confirmation;
  a changed key shows both fingerprints and asks before it is replaced.
- **History** - every session with its duration and size; recorded transcripts can be read,
  searched, copied and exported.
- **Access log** - every terminal, file and tunnel connection: which server, from which device,
  when and for how long, the local and server addresses and, with sync on, the public address
  the device was seen from. It syncs (end-to-end encrypted like everything else), so one device
  shows where each server was reached from. Kept for a year; Settings → SSH can turn it off.
</details>

<details>
<summary><b>Settings</b></summary>
<br />

Dark, light or system theme, 12 terminal colour schemes, font, size and line height (every
monospace font installed on the computer, plus the built-in Hack), cursor and behaviour options, a
side menu that folds away, SSH defaults, the data folder, backup export and restore, and sync.
</details>

<br />

## Cloud sync

Sync is optional and runs on a free Cloudflare account of your own. Open **Settings → Sync**:

<p align="center">
<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/sync-light.png" />
  <img src="docs/screenshots/sync-dark.png" width="760" alt="Settings, Sync: the sync server, this computer marked as the main device, the list of devices and the recovery key" />
</picture>
</p>

1. **Set up sync** - choose **Open Cloudflare**: it opens the token page with the two permissions
   sync needs (Workers Scripts: Edit and D1: Edit). Create the token and paste it. Octerm creates a
   D1 database and a small worker ([`cloud/worker.js`](cloud/worker.js)) in your account, signs
   this computer in and forgets the token.
2. **Save the recovery key** - shown once, as `XXXX-XXXX-…`. It brings your data back if every
   device is lost. You can make a new one later; the old one then stops working.
3. **Add a device** - on a computer or phone choose **Join from another device** and enter the
   pairing code, or scan the QR code. Approve it on the main device after checking both show the
   same six-digit code.

Servers, groups, keys, fingerprints, commands and tunnels sync. Settings and session history stay
on each device. Changes are sent two seconds after you make them and fetched every minute and
whenever the window comes to the front; if one item changed on two devices, the last one synced
wins.

The device that set up sync is the **main device**. Only it can add devices, remove other devices or make
a new recovery key, and no other device can remove it, so a lost or stolen phone cannot lock you out.
To hand the role to another device (or take it over when the main device is gone), choose
**Make main device** and enter the recovery key; restoring with the recovery key offers the same.
The main device can turn sync off only once it is the last device.

When a new version of Octerm needs a newer sync worker, Settings → Sync shows **Update sync
server**. Paste a fresh Cloudflare token (same two permissions); Octerm replaces only the worker's
code on your account, so the synced data and signed-in devices stay as they are.

With worker v6, removing another device on the main device asks for your recovery key and
rotates the vault key. **Rotate vault key** also covers devices removed before the upgrade.
Update your other devices and let them sync once before rotating so they can receive the new
key automatically. Older clients can sync until rotation. Afterward, update them and use
**Unlock vault key** with the recovery key if prompted. This keeps local edits and sync history.
If rotation is interrupted or a legacy client removed a device, sync pauses. Run **Rotate vault
key** again on the updated main device. Signing out locally is not a vault rotation.
Previously copied ciphertext remains readable with the previous key. If the recovery key was
also exposed, replace it first and review the device list.

**Delete sync server** (main device, Settings → Sync) removes the worker and its D1 database from
your Cloudflare account, for when sync is no longer used or the account should start fresh. Each
device keeps its own local copy; the others see that the server is gone and turn sync off.

<details>
<summary><b>How it is protected</b></summary>
<br />

- Every item is encrypted on the device with ChaCha20-Poly1305 under a random 256-bit vault key,
  with the item's kind and id bound in, before it is sent. The worker stores only ciphertext.
- The vault key never reaches the server in the clear. A new device gets it over an ephemeral
  hybrid exchange with the device that approves it: X25519 plus ML-KEM-768 (post-quantum), both
  fed into HKDF, so the key stays safe unless both are broken. The six-digit check code is derived
  from both public parts, so a swapped key shows a different code.
- Each device signs in with its own random token; the server keeps only its SHA-256 and can revoke
  it. The recovery key (160 random bits) is split with HKDF into a login secret and a key that
  wraps the vault key.
- Device tokens are replaced every 30 days. The new token takes over the first time it is used,
  so a copied old token stops working and a lost reply never locks a device out.
- Each address gets a limited number of requests per minute (10 recovery attempts, 20 bad
  tokens), checked in the worker's memory before the database is touched.
- On the device, the vault key and the device token are sealed with DPAPI like every other secret.
- Updated devices check the worker version and vault state before pulling changes. A registered
  device receives a new vault key encrypted for its own ML-KEM-768 key, even if it was offline.
</details>

<br />

## Building from source

You need a recent stable Rust toolchain on Windows 10 or 11, macOS 11 or newer, or Linux. On
Debian and Ubuntu, also install the window-system headers:
`sudo apt install libxkbcommon-dev libgl1-mesa-dev libwayland-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev`.

```powershell
cargo run --release        # build and start
cargo test                 # unit and end-to-end tests
```

The binary is written to `target/release/octerm` (`octerm.exe` on Windows, with the app icon
embedded). It carries its own fonts and needs no installer.

<details>
<summary><b>Tests, packages and screenshots</b></summary>
<br />

**Tests.** The SSH tests start a small SSH and SFTP server inside the test process and drive the
real client code against it: password login and prompts, cancelling a login, terminal sessions,
key generation and install, key and passphrase logins, every SFTP operation, local and SOCKS port
forwards and a local shell. CI uses Node 24 for the sync tests. Local runs skip them only if Node
is missing. [`cloud/devserver.mjs`](cloud/devserver.mjs) runs the real worker on Node's built-in
SQLite. The tests cover set-up, pairing, merging, deletes, edits on both sides,
recovery, the main device rules, removing a device and starting over. One live test reaches the Cloudflare API and is
`#[ignore]`d:

```powershell
cargo test -- --ignored cloudflare_refuses_a_bad_token
```

The same local server can be started by hand (`node cloud\devserver.mjs 8787 sync-test.db`) to
look at the worker's API without Cloudflare.

**Windows packages.** With [Inno Setup 6](https://jrsoftware.org/isinfo.php) installed
(`winget install --id JRSoftware.InnoSetup -e`), this builds the installer, the portable zip and
their checksums into `dist\`:

```powershell
powershell -ExecutionPolicy Bypass -File packaging\package.ps1
```

Add `-NoInstaller` to build only the portable zip, or `-SkipBuild` to package the last build.

**macOS and Linux packages.** On a Mac, `packaging/package-macos.sh` builds `Octerm.app` for
Apple silicon and Intel (joined with `lipo`), signs it ad hoc and writes the `.dmg` and `.zip`. On
Linux, `packaging/package-linux.sh` writes the `.tar.gz` for the machine's architecture; build on
the oldest distribution you want to support.

**Releases.** [`.github/workflows/release.yml`](.github/workflows/release.yml) builds every
download on GitHub Actions when a `v*` tag is pushed (the tag must match the version in
`Cargo.toml`) and puts them, with `SHA256SUMS.txt`, in a draft release to review and publish.
[`ci.yml`](.github/workflows/ci.yml) builds and tests on all three systems for every push to `main`.

**Screenshots.** `octerm.exe --screenshot out.png` starts with sample data (your own data is not
read or written), renders one frame and exits. Options:

- `--page keys|forwards|snippets|known|history|history-access|settings|settings-terminal|settings-ssh|settings-data|settings-data-lock|settings-sync|settings-sync-on|settings-sync-member|settings-sync-old|settings-about|group|list|collapsed|locked|lock-missing|long`
- `--tab term|sftp|files`
- `--dialog host|host-login|host-advanced|newhost|palette|key|hostkey|changed|password|forward|snippet|import|find|snippets|editor|sync-setup|sync-existing|sync-key|sync-join|sync-join-wait|sync-recover|sync-add|sync-ask|sync-main|sync-update|sync-remove|sync-delete|replace|editor-discard|lock-set|lock-change|lock-off`
- `--dialog update-download|update-ready` for the update notifications
- `--light`

The pictures in `docs/screenshots` were made this way.

**Logo and icons.** The mark and wordmark are vector outlines in [`src/brand.rs`](src/brand.rs)
(the source artwork is in [`docs/brand`](docs/brand)); the app draws them at the exact size on
screen. The app icon is the mint mark alone (no tile), written from the same outlines:

```powershell
target\release\octerm.exe --export-brand assets
```

This rewrites `assets/icon.png` (256 px), `assets/octerm.ico` (16 to 256 px), `assets/octerm.icns`
(macOS, 16 to 1024 px) and `assets/icon-512.png` (Linux); the next build
embeds them.
</details>

<br />

## Keyboard shortcuts

| Shortcut | Action |
|---|---|
| `Ctrl+Shift+P` | Quick connect and command palette |
| `Enter` / `Shift+Enter` / `Ctrl+Enter` | Open Terminal / Files / SFTP for the highlighted server in Quick connect |
| `Ctrl+Shift+T` | New local terminal |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous tab (also `Ctrl+PgDn` / `Ctrl+PgUp`) |
| `Ctrl+Shift+W` | Close the current tab |
| `Ctrl+Shift+C` / `Ctrl+Shift+V` | Copy / paste in the terminal |
| `Ctrl+C` | Copy when text is selected, otherwise interrupt |
| `Ctrl+Shift+F` | Find in the scrollback |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` | Terminal font size |
| `Shift+PgUp` / `Shift+PgDn` | Scroll the scrollback |
| `Ctrl+,` | Settings |
| `Ctrl+Shift+B` | Show or hide the side menu |
| `Ctrl+Shift+L` | Lock Octerm (when an app password is set) |
| `Ctrl+X` / `Ctrl+V` | Cut and paste files on the server |
| `F6` | Switch between local and remote panes in SFTP |
| `Enter` / `Backspace` | Open the selected item / go up one folder in Files and SFTP |
| `F2`, `F5`, `Delete`, `Ctrl+A` | Rename, refresh, delete, select all visible items in Files and SFTP |
| `Ctrl+S` | Save to the server in the built-in editor |

App shortcuts use only keys that programs in a terminal never receive (`Ctrl+Shift` combinations,
`Ctrl+Tab`, `Ctrl+,`), the same set as Windows Terminal, so `Ctrl+K` in nano, `Ctrl+B` in tmux or
`Ctrl+R` in bash reach the server untouched. `Ctrl+C` copies only while text is selected.

<br />

## Where data is stored

Octerm keeps everything in one data folder, chosen in this order:

| Folder | When |
| --- | --- |
| `OCTERM_HOME` | The environment variable is set |
| `data` next to `Octerm.exe` | That folder exists, as in the portable zip |
| `%APPDATA%\Octerm` | Otherwise on Windows, including installed copies |
| `~/Library/Application Support/Octerm` | Otherwise on macOS |
| `$XDG_DATA_HOME/octerm` (`~/.local/share/octerm`) | Otherwise on Linux |

The data folder holds:

- `octerm.json` - servers, groups, keys, commands, tunnels, fingerprints, history and settings.
  Passwords, passphrases and private keys in it are encrypted, so only your account on this
  computer can read them. Windows uses DPAPI. macOS and Linux use AES-256-GCM with a random
  device key kept in the login Keychain or the Secret Service keyring (GNOME Keyring, KWallet);
  where there is no keyring, as on a server without a desktop session, the key is kept in
  `vault.key` in the data folder, readable only by you, the way ssh keeps its keys. Below,
  "sealed with DPAPI" means this protection on macOS and Linux.
- `sync.json` - only while sync is on: the sync server, this device's login and the vault key
  (both sealed with DPAPI), and what was last synced.
- `logs\` - session transcripts, when recording is on (Settings → SSH).
- `lock.json` - only with an app password: the data key, sealed with the password and DPAPI.

If Octerm cannot read your local data at startup, it pauses saving and sync. Check the file
permissions or put back a working copy of `octerm.json`, then choose **Try again**.

**App password** (Settings → Data & backup). Optional. When set, `octerm.json`, `sync.json` and
the transcripts are encrypted with a random data key (ChaCha20-Poly1305). That key is sealed with
one derived from the password (PBKDF2-HMAC-SHA256, 600 000 rounds) and then with DPAPI, so a
copied data folder needs both the password and your Windows account. Octerm asks for it at start
and after a chosen idle time (15 minutes by default; sessions keep running behind the lock), and
`Ctrl+Shift+L` locks at once. The password cannot be recovered: **Forgot password?** moves the
locked files into a `locked-…` folder and starts empty, then opens Settings → Sync to bring the
synced data back from another device or with the recovery key. If the encrypted files are there but `lock.json` is not, Octerm opens and saves nothing until
it is put back (or you start over), so the encrypted data is never overwritten. Transcripts still
being recorded when the password is set are encrypted as soon as they end.

A backup (Settings → Data & backup) is one JSON file. Secrets are left out unless you turn on
**Include secrets**, in which case they are written in plain text. Because DPAPI and the keychain
tie secrets to one account on one computer, moving a data folder to another computer keeps servers
but not their passwords and keys; use sync or a backup with secrets to move those.

**Restore a backup** checks the file and shows item counts before you confirm. Octerm saves a
protected copy of your current data in `octerm-before-restore.json` in the data folder. To undo
the restore, select that file in **Restore a backup**. With sync on, changes and deletions also
reach your other devices.

The installer puts the program in `%LOCALAPPDATA%\Programs\Octerm` (or `Program Files` for an
all-users install). Uninstalling removes the program but keeps the data folder, so a reinstall
picks up where you left off.

<br />

## Project layout

<details>
<summary><b>Source tree</b></summary>
<br />

```text
src/
  main.rs          window setup, command line, eframe glue
  app.rs           app state, tabs, actions, prompts, autosave
  shell.rs         window frame, sidebar, tab bar, shortcuts
  hosts.rs         server list and server editor
  pages.rs         keys, tunnels, commands, fingerprints, history
  settings.rs      the settings page
  update.rs        GitHub release checks and downloads
  updateview.rs    update settings, progress and installation prompts
  dialogs.rs       confirmations, prompts, host key checks, command palette
  termview.rs      terminal tab;  term.rs  SSH and local (ConPTY) backends
  sftpview.rs      Files and SFTP tabs;  sftp.rs  the SFTP worker
  syntax.rs        syntax colours for the editor
  conn.rs          connecting, jump servers, host keys, authentication
  forward.rs       port forwarding
  keys.rs          key generation, import and install;  sshconfig.rs  ~/.ssh/config import
  model.rs         data model;  store.rs  saving and loading;  vault.rs  DPAPI / keychain
  sync/            cloud sync: crypto, Cloudflare set-up, the sync cycle, pairing
  syncview.rs      Settings → Sync and its dialogs
  access.rs        the access log;  lock.rs  app password encryption;  lockview.rs  lock screen
  theme.rs  widgets.rs  icons.rs  motion.rs  scheme.rs  osicon.rs   look and feel
  brand.rs         the logo, wordmark and app icon, drawn from vector outlines
  fontscan.rs      finds the installed monospace fonts
  demo.rs          sample data for screenshots
  e2e.rs           end-to-end tests against an in-process SSH server
cloud/             the sync worker (worker.js) and a Node server that runs it locally
packaging/         Windows installer (Inno Setup) and packaging scripts for Windows, macOS and Linux
assets/            app icon and fonts
vendor/vt100/      terminal parser with Octerm's emoji width handling
docs/brand/        logo artwork (SVG): lockups for dark and light, icon variants
docs/screenshots/  README screenshots
```
</details>

<br />

---

<div align="center">
<sub>
Released under the <a href="LICENSE">MIT License</a>.
<br />
Fonts: <a href="https://github.com/rsms/inter">Inter</a>, SIL Open Font License 1.1; the wordmark is drawn from <a href="https://github.com/Outfitio/Outfit-Fonts">Outfit</a> (see <code>assets/fonts/LICENSES.txt</code>); Hack, MIT and Bitstream Vera licenses, through egui.
<br />
<a href="https://github.com/jdecked/twemoji/tree/v17.0.2">Twemoji</a> graphics by Twitter, Inc. and other contributors, licensed under <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a>.
</sub>
</div>
