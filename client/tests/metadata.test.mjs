// Issue #21 phase 1: game images reach the UI as data: URLs, so
// the unchanged CSP must keep allowing data:/blob: images and must
// never allow http(s) image origins (server URLs stay out of the
// web view; bytes arrive through the paired Rust channel).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const RetroNav = require("../src/nav.js");

const here = dirname(fileURLToPath(import.meta.url));
const conf = JSON.parse(
  readFileSync(join(here, "..", "src-tauri", "tauri.conf.json"), "utf8"),
);
const fixture = JSON.parse(
  readFileSync(join(here, "fixtures", "games-metadata.json"), "utf8"),
);

test("CSP allows data:/blob: images and no http image origins", () => {
  const csp = conf.app.security.csp;
  const imgSrc = csp
    .split(";")
    .map((d) => d.trim())
    .find((d) => d.startsWith("img-src "));
  assert.ok(imgSrc, `no img-src directive in CSP: ${csp}`);
  const sources = imgSrc.split(/\s+/).slice(1);
  assert.ok(sources.includes("'self'"), `img-src: ${imgSrc}`);
  assert.ok(sources.includes("data:"), `img-src must allow data: URLs: ${imgSrc}`);
  assert.ok(sources.includes("blob:"), `img-src must allow blob: URLs: ${imgSrc}`);
  assert.ok(
    !sources.some((s) => /^https?:/.test(s) || s.includes("://")),
    `img-src must not allow server/http origins: ${imgSrc}`,
  );
});

test("fixture: full game keeps data: images, bare game stays imageless", () => {
  const { full, bare } = fixture;
  // Full data: every optional field present, images render as-is.
  assert.equal(full.genre, "Shooter");
  assert.equal(full.year, 2007);
  assert.equal(full.developer, "Example Studio");
  assert.equal(full.description, "One short sentence.");
  assert.equal(full.cached, true);
  assert.equal(full.last_played_unix, 1700000100);
  assert.equal(RetroNav.displayImageSrc(full.cover), full.cover);
  assert.equal(RetroNav.displayImageSrc(full.art), full.art);
  assert.ok(RetroNav.displayImageSrc(full.cover).startsWith("data:"));

  // No data: the optional fields are absent (not empty strings), so
  // the UI hides them and shows the typeset tile, exactly as before.
  for (const field of ["genre", "year", "developer", "description", "cover", "art", "last_played_unix"]) {
    assert.equal(bare[field], undefined, `bare game must omit ${field}`);
  }
  assert.equal(bare.cached, false);
  assert.equal(RetroNav.displayImageSrc(bare.cover), null);
  assert.equal(RetroNav.displayImageSrc(bare.art), null);
});

test("displayImageSrc only lets data:/blob: reach the UI", () => {
  assert.equal(RetroNav.displayImageSrc("data:image/jpeg;base64,/9j/"), "data:image/jpeg;base64,/9j/");
  assert.equal(RetroNav.displayImageSrc("blob:http://127.0.0.1/abc"), "blob:http://127.0.0.1/abc");
  // A server URL or bare server path must never reach cover/art in
  // the web view: the caller hides the image instead.
  assert.equal(RetroNav.displayImageSrc("http://127.0.0.1:3000/api/games/7/image/cover"), null);
  assert.equal(RetroNav.displayImageSrc("https://evil.example/cover.jpg"), null);
  assert.equal(RetroNav.displayImageSrc("/api/games/7/image/cover"), null);
  assert.equal(RetroNav.displayImageSrc(""), null);
  assert.equal(RetroNav.displayImageSrc(null), null);
  assert.equal(RetroNav.displayImageSrc(undefined), null);
});
