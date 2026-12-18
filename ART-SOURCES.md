# Art sources

Provenance for the images shipped in this repository. Where no
source was recorded before this file existed, the entry says so
instead of guessing.

## System art family — `client/src/systems/`

- `xbox360.svg`, `snes.svg`, `gba.svg`, `gb.svg`, `gbc.svg`,
  `nds.svg`, `psp.svg` — original flat vector illustrations
  created for Retro Hub (#182) by the UI Designer. One style,
  one shared palette (`#eef1f5` shell, `#c9d1db` shade,
  `#9aa5b4` mid detail, `#2d3340` dark detail, `#161a22` glass)
  and one accent per system.
- Drawn from scratch as simple geometric shapes in a 560x400
  viewBox: no photographs, no traced third-party assets, no
  maker names, wordmarks or logos, no scripts, no external
  references. They depict generic hardware layouts rather than
  any specific product's branded design.
- Used by the Windows client system picker (`systems/<id>.svg`)
  and embedded by the server for the admin platform cards
  (`/admin/assets/<id>.svg`). Preview builds copy the same files.

There are no separate console photographs in the repository; the
SVG family above is the only hardware art. The earlier AI-generated
controller renders (`client/src/controllers/*.png`, which carried
maker wordmarks) were removed in #182.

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
