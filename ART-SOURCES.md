# Art sources

Provenance for the images shipped in this repository. Where no
source was recorded before this file existed, the entry says so
instead of guessing.

## Controller cutouts — `client/src/controllers/`

- `xbox360.png`, `snes.png`, `gba.png` — console/gamepad render
  cutouts used by the Windows client room screens and served by
  the admin panel (`/admin/assets/{system}.png`).
- Origin as recorded in this repository (`server/src/admin.rs`):
  Evan-Amos public-domain cutouts. No per-file licence document
  was kept in the repository before this file — origin not
  documented beyond that note.
- The depicted hardware carries its makers' brand marks, which
  remain trademarks of their respective owners.

There are no separate console photographs in the repository; the
controller cutouts above are the only hardware images.

## App icon — `client/src-tauri/icons/icon.ico`

- Project icon shipped in the Windows app/installer.
- No third-party source recorded; treated as project-original.
  Origin not documented.

## Room music — `client/src/audio/`

- `*.ogg` tracks are CC0 1.0. Per-file source, author and licence
  are recorded in `client/src/audio/LICENSES.txt` (and
  `manifest.json`).

## Removed: preview box art

Third-party game box art formerly kept under
`client/preview-covers/` for browser-preview mockups was removed
(no licence was recorded for it, and the MIT code licence does
not cover artwork). Preview mock games now render the neutral
title tile with no cover, and real covers are fetched by the
server at runtime from operator/scraper sources — they are never
bundled in this repository.
