# Art sources

Provenance for the images shipped in this repository. Where no
source was recorded before this file existed, the entry says so
instead of guessing.

## Controller renders — `client/src/controllers/`

- `xbox360.png`, `snes.png`, `gba.png` — console/gamepad renders
  used by the Windows client room screens and served by the
  admin panel (`/admin/assets/{system}.png`).
- All three are AI-generated renders (created 2026-12-11 by the
  project team), keyed from a flat magenta background to
  transparent PNG, cropped to content, checked on green. They
  are not photographs and not cutouts of third-party photos.
- `snes.png`: generated with OpenAI GPT Image, using a real
  photo as shape reference ([File:Nintendo-Super-NES-Controller.jpg](https://commons.wikimedia.org/wiki/File:Nintendo-Super-NES-Controller.jpg),
  Evan-Amos, public domain — shape reference only) plus the
  Xbox render as style reference. The render keeps the SNES
  wordmark and button labels.
- `xbox360.png`: AI-generated render, front-top view, magenta
  fringe under the inner grip cleaned afterwards. Exact
  model/tool, prompt and reference photo: not recorded.
- `gba.png`: AI-generated render keyed from an earlier render,
  no bezel wordmark. Exact model/tool, prompt and reference:
  not recorded.
- The depicted hardware resembles real products and
  carries/mimics makers' brand marks (SNES wordmark, Xbox
  logo), which remain trademarks of their respective owners.

There are no separate console photographs in the repository; the
controller renders above are the only hardware images.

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
