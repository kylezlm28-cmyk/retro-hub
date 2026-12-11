#!/bin/sh
# Browser preview (issue #18 step 2): copies the static client UI
# into client/preview-dist/. Open preview-dist/index.html in any
# browser, or serve that folder statically (e.g. \
#   python3 -m http.server --directory client/preview-dist
# ). With no Tauri bridge present, app.js switches to built-in mock
# data (fake games, fake Xenia/download progress) — no network
# calls, no build server, no bundler.
set -eu
cd "$(dirname "$0")"
rm -rf preview-dist
mkdir preview-dist
cp src/*.html src/*.js src/*.css preview-dist/
# Shipped controller cutouts (also in the app bundle, from 'self').
mkdir preview-dist/controllers
cp src/controllers/*.png preview-dist/controllers/
# Shipped room-music tracks (also in the app bundle, from 'self').
mkdir preview-dist/audio
cp src/audio/*.ogg src/audio/LICENSES.txt src/audio/manifest.json preview-dist/audio/
# Third-party boxarts for design mockups only: preview, never the app bundle.
mkdir preview-dist/covers
cp preview-covers/*.png preview-covers/*.jpg preview-dist/covers/
echo "Preview ready: client/preview-dist/ (open index.html or serve the folder statically)"
