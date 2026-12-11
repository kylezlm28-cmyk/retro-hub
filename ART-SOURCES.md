# Art sources

Provenance for the images shipped in this repository. Where no
source was recorded before this file existed, the entry says so
instead of guessing.

## Controller cutouts — `client/src/controllers/`

- `xbox360.png`, `snes.png`, `gba.png` — console/gamepad render
  cutouts used by the Windows client room screens and served by
  the admin panel (`/admin/assets/{system}.png`).
- Attribution recorded in the project (`server/src/admin.rs`):
  Evan-Amos public-domain cutouts — recorded in the project,
  per-file source not verified. No per-file licence document was
  kept in the repository before this file, so no per-file source
  link is asserted. Closest Wikimedia Commons pages found for
  the same hardware by the same photographer (same subject,
  not verified as the source of the bundled cutout):
  - SNES (`snes.png`): [File:SNES-Controller-Flat.jpg](https://commons.wikimedia.org/wiki/File:SNES-Controller-Flat.jpg)
    — same straight-on composition.
  - Xbox 360 (`xbox360.png`): [File:Xbox-360-Wireless-Controller-White.jpg](https://commons.wikimedia.org/wiki/File:Xbox-360-Wireless-Controller-White.jpg)
    — same white controller at a different angle; source page
    for the exact bundled picture not found.
  - GBA (`gba.png`): [File:Nintendo-Game-Boy-Advance-Purple-FL.png](https://commons.wikimedia.org/wiki/File:Nintendo-Game-Boy-Advance-Purple-FL.png)
    — indigo unit at a different angle; source page for the
    exact bundled picture not found.
- The depicted hardware carries its makers' brand marks, which
  remain trademarks of their respective owners.

There are no separate console photographs in the repository; the
controller cutouts above are the only hardware images.

## App icon — `client/src-tauri/icons/icon.ico`

- Placeholder icon shipped in the Windows app/installer: a
  single-colour 32x32 placeholder, no third-party art.

## Room music — `client/src/audio/`

- `*.ogg` tracks are recorded as CC0 1.0 in
  `client/src/audio/LICENSES.txt`, with per-file source, author
  and licence there (and in `manifest.json`). The upstream
  licence pages were not re-checked for this file.

## Removed: preview box art

Third-party game box art formerly kept under
`client/preview-covers/` for browser-preview mockups was
removed from the current tree; earlier commits still contain
them (no licence was recorded for it, and the MIT code licence
does not cover artwork). Preview mock games now render the neutral
title tile with no cover, and real covers are fetched by the
server at runtime from operator/scraper sources — they are never
bundled in this repository.
