# Retro Hub

![CI](https://github.com/kylezlm28-cmyk/retro-hub/actions/workflows/ci.yml/badge.svg)

> [!WARNING]
> **Project status: early-stage and experimental. This is a personal project.**
>
> - Only pre-release test builds exist (tags like `v0.1.1-test` on the
>   Releases page). There is no stable release and no support promise.
> - Expect breaking changes and bugs.
> - **Not security-hardened.** The admin web UI is read-only and has a
>   single admin account (username and password, with host allowlist
>   and session login; see `docs/ADMIN-LOGIN.md`). It is meant for a
>   trusted home LAN only: never expose this server to the internet.
>   The server listens only on loopback (127.0.0.1, not configurable);
>   from another PC it is reached through a reverse proxy in front of
>   it (plain HTTP, unsupported and unhardened, never internet-facing),
>   or run the client on the same PC. See `docs/FIRST-RUN.md`.
> - The Windows installer is **unsigned**; a SmartScreen warning is
>   expected. Verify `SHA256SUMS.txt` before running anything.

**Works today**

- Server scans a ROM folder at startup into SQLite (Xbox 360, SNES,
  Game Boy, Game Boy Color and Game Boy Advance layouts), hashing
  small files and deferring large ones.
- Read-only admin UI (platforms, game grid, per-game overview,
  files and metadata) with a single admin account (username + password,
  first-run registration at `/admin/setup`), in English and Brazilian
  Portuguese, picked from the browser language or with `?lang=en` /
  `?lang=pt-BR`.
- Optional metadata sidecar file, optional Wikidata facts lookup,
  and optional keyless matching/covers via local DAT files,
  Hasheous and libretro-thumbnails (see Quick start: both online
  features are off by default; Wikidata lookups send game titles,
  Hasheous lookups send file hashes, and thumbnail fetches send
  canonical game names to those third parties).
- Windows client (Tauri) with a console-style library UI driven by
  keyboard or gamepad: pairing-code setup, ROM download to a local
  cache with resume and SHA-256 verification, cache size limit with
  oldest-first eviction, and Xbox 360 launch via Xenia (a pinned
  build the client downloads automatically after verifying its
  checksum).

**Planned / not yet**

- Save syncing between PCs (in the PRD scope, not implemented).
- Emulator install/launch beyond Xenia: Play works for Xbox 360
  only. SNES and GBA games can be browsed and matched, but Play
  hands them to Xenia, which cannot run them.
- General hardening, a signed installer, and stable releases.
- Non-Windows clients (out of scope for now; initial focus is
  Windows, see the PRD).

## What it is

Retro Hub is a self-hosted ROM server in Rust (axum + SQLite) that
keeps the ROM library on the server only, plus a native Windows
client (Tauri) that installs the emulator, downloads a ROM into a
local cache on Play, and launches the game. A web admin panel shows
the library and per-game metadata.

Unlike RomM (a library manager that does not install emulators or
run games) and RetroBat (which keeps everything on the local PC),
Retro Hub keeps ROMs only on the server and plays them from the
client's verified cache.

## Legal and ethics

- This project ships **no** ROMs, BIOS files, keys, or game art,
  and downloads nothing from piracy sources. When the optional
  keyless feature is enabled it downloads box art from the
  libretro-thumbnails repository at runtime. The only automatic
  emulator download is the pinned Xenia build from the
  `xenia-canary/xenia-canary-releases` repository (a community
  canary release repo), checksum-verified before use.
- Use only ROMs you legally obtained and are entitled to use.
- Retro Hub is not affiliated with or endorsed by Nintendo,
  Microsoft, Sony, or any emulator project. Third-party names and
  marks belong to their respective owners.
- Artwork shipped in this repository is documented in
  [ART-SOURCES.md](ART-SOURCES.md); the code is under the
  [MIT License](LICENSE).

## Quick start

### Server (from source)

Prerequisites: a current stable Rust toolchain.

```bash
mkdir -p library/xbox360
cargo run --locked -p retro-hub-server
```

The server scans `./library` at startup, creates `retro-hub.db`,
prints a single-use pairing code, and serves on
`http://127.0.0.1:3000` (admin UI at
`http://127.0.0.1:3000/admin`). On first access the admin asks you to
create the single admin account (username and password of at least 5
characters; a longer password is stronger) at `/admin/setup` from an
allowed admin host; later visits
sign in at `/admin/login`, and recovery is the `clear-admin-account`
command. See [ADMIN-LOGIN.md](docs/ADMIN-LOGIN.md). Restart it after
changing the library folder. On first run it generates its own download
token into `retro-hub-token.txt` (never printed); pairing is covered in
[FIRST-RUN.md](docs/FIRST-RUN.md).

Environment variables actually read by the server:

| Variable | Default | Meaning |
|---|---|---|
| `PORT` | `3000` | Listen port on `127.0.0.1` |
| `RETRO_HUB_LIBRARY_DIR` | `library` | Folder scanned at startup |
| `DATABASE_URL` | `sqlite://retro-hub.db?mode=rwc` | SQLite database |
| `RETRO_HUB_TOKEN` | unset | Fixed token; disables pairing when set |
| `RETRO_HUB_TOKEN_FILE` | `retro-hub-token.txt` | Where the generated token is stored |
| `RETRO_HUB_METADATA_FILE` | `library/.retro-hub/metadata.json` | Optional per-game metadata sidecar |
| `RETRO_HUB_METADATA_ONLINE` | unset | Set `1` to fill missing facts from Wikidata (sends game titles to wikidata.org) |
| `RETRO_HUB_METADATA_KEYLESS` | unset | Set `1`/`true`/`yes` to enable DAT + Hasheous matching and locally stored covers (sends file hashes and canonical game names to hasheous.org and to the libretro-thumbnails repository) |
| `RETRO_HUB_DAT_DIR` | `dats` next to the metadata file | Folder with operator-supplied DAT files (`.xml`/`.dat`) for keyless matching |
| `RETRO_HUB_ADMIN_HOSTS` | loopback only | Comma-separated `host` or `host:port` admin host allowlist (for example the LAN proxy address `192.168.2.4:8080` and the tailnet name); hosts outside it cannot reach the admin pages or register |
| `RETRO_HUB_ADMIN_ADDR` | unset | Loopback `IP:port` for the split admin listener (for example `127.0.0.1:3012` behind Tailscale Serve); the main listener then refuses `/admin` |

### Client

Download the Windows installer (`*-setup.exe`),
`retro-hub-server.exe` and `SHA256SUMS.txt` from the
[Releases page](https://github.com/kylezlm28-cmyk/retro-hub/releases),
verify the checksums, then follow
[FIRST-RUN.md](docs/FIRST-RUN.md) for server start, pairing and the
first Play. Building the client from source needs Windows, WebView2
and the Tauri toolchain; `.github/workflows/release.yml` is the
reference build (it also builds the server exe).

### Linux desktop (AppImage and .deb)

The Linux test build publishes `Retro.Hub_<version>_amd64.AppImage`,
`Retro.Hub_<version>_amd64.deb`, `retro-hub-server` and
`SHA256SUMS.txt` (verify with `sha256sum -c SHA256SUMS.txt`). It targets
64-bit x86_64 glibc desktops (X11 or Wayland).

- **AppImage (recommended portable build):** self-contained. It bundles
  WebKitGTK 4.1 and matching GStreamer media plugins
  (`bundleMediaFramework` in `tauri.conf.json`), and its AppRun hook
  points `GST_PLUGIN_SYSTEM_PATH_1_0` at the bundled plugin directory
  (`usr/lib/gstreamer-1.0`), so it does not depend on the distribution's
  GStreamer version or plugin path (Fedora's `/usr/lib64/gstreamer-1.0`
  plugins are a different ABI from the Ubuntu build libraries). It needs
  FUSE to self-mount, or run `./Retro.Hub_*.AppImage --appimage-extract-and-run`
  where FUSE is unavailable. The release workflow extracts every built
  AppImage and fails if the bundled GStreamer plugins or AppRun hook are
  missing.
- **.deb:** uses the system WebKitGTK 4.1 and GStreamer instead of
  bundling them. On Debian/Ubuntu install
  `libwebkit2gtk-4.1-0 gstreamer1.0-plugins-base gstreamer1.0-plugins-good`
  (the `.deb` declares its dependencies); Fedora equivalents are
  `webkit2gtk4.1`, `gstreamer1-plugins-base` and
  `gstreamer1-plugins-good`.
- **Audio guard:** at startup Rust tells the UI whether a GStreamer
  plugin directory with `appsink` and `autoaudiosink` was found
  (`audioAvailable`). If it is missing, background music and the
  synthesized interface sounds stay silent and the media elements are
  never loaded, so a missing GStreamer setup cannot crash the webview
  or blank the library; the library remains usable.

## Architecture

```text
Browser (admin UI, read-only, username + password login)
        |
        v
retro-hub-server (axum + SQLite) ---- scans ROM folder, serves games
        ^                                   |
        | pairing token (Bearer)            | optional, off by default
        |                                   v
Windows client (Tauri)              DATs / Hasheous / thumbnails,
  library UI, download cache        Wikidata (env-gated, cached)
  with resume + SHA-256 check,
  launches Xenia
```

| Folder | What it is |
|---|---|
| `core/` | Shared types between server and client (`retro-hub-core`) |
| `server/` | axum + SQLite server: library scan, admin panel, ROM download; admin UI in `server/admin/` |
| `client/` | Windows Tauri client: `src/` frontend, `src-tauri/` Rust shell |
| `docs/` | PRD (scope, in Portuguese) and FIRST-RUN guide |

## Tests and CI

```bash
cargo test --locked
cargo clippy --locked --workspace --exclude retro-hub-client --all-targets -- -D warnings
cargo fmt --all --check
node --test client/tests/*.mjs server/admin/tests/*.mjs
```

`cargo test` covers the core and server crates (the workspace
defaults); the Tauri client builds and tests in CI's Windows job.
GitHub Actions runs fmt, clippy + tests (Linux and Windows), node
tests, cargo-deny and gitleaks on every push and pull request, and
the release workflow builds the Windows NSIS installer and server
exe for `v*` tags.

## Roadmap

Scope and open decisions live in [docs/PRD.md](docs/PRD.md)
(Portuguese): server-held library with metadata, admin
configuration, automatic emulator install in the client, bounded
download cache, and save syncing are in scope; browser-based play,
multi-user accounts, non-Windows clients and external ROM sources
are out of scope for now.

## Contributing

Issues and bug reports are welcome; please include the exact error
text and the server console output (see FIRST-RUN.md). There is no
support promise (see the status notice at the top). `AGENTS.md`
contains internal working rules for automated coding tools in this
repository; human contributors can follow its spirit: small
changes, copy existing patterns, run the tests above.
