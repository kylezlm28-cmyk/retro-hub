// Issue #21 phase 1: game images reach the UI as data: URLs, so
// the unchanged CSP must keep allowing data:/blob: images and must
// never allow http(s) image origins (server URLs stay out of the
// web view; bytes arrive through the paired Rust channel).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const conf = JSON.parse(
  readFileSync(join(here, "..", "src-tauri", "tauri.conf.json"), "utf8"),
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
