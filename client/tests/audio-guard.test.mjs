// Linux AppImage audio guard (issue #161): the AppImage must bundle
// matching GStreamer plugins, and a missing/failed audio stack must
// disable music/UI sounds instead of crashing the webview.
// Run: node --test client/tests/audio-guard.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, existsSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import vm from "node:vm";

const here = dirname(fileURLToPath(import.meta.url));
const repo = join(here, "..", "..");
const src = join(here, "..", "src");
const app = readFileSync(join(src, "app.js"), "utf8");
const conf = JSON.parse(readFileSync(join(src, "..", "src-tauri", "tauri.conf.json"), "utf8"));
const rustMain = readFileSync(join(src, "..", "src-tauri", "src", "main.rs"), "utf8");
const workflowPath = join(repo, ".github", "workflows", "release.yml");
const readme = readFileSync(join(repo, "README.md"), "utf8");

test("AppImage config bundles matching GStreamer media plugins (#161)", () => {
  assert.equal(conf.bundle?.linux?.appimage?.bundleMediaFramework, true, "bundleMediaFramework enabled");
  assert.equal(conf.bundle?.targets?.includes("appimage"), true, "AppImage target kept");
});

test("release workflow verifies bundled GStreamer plugins and AppRun hook in the AppImage", () => {
  assert.ok(existsSync(workflowPath), "release workflow exists");
  const wf = readFileSync(workflowPath, "utf8");
  assert.ok(wf.includes("verify AppImage bundles GStreamer audio plugins (#161)"), "verification step exists");
  assert.ok(wf.includes("--appimage-extract"), "extracts the produced AppImage");
  assert.ok(wf.includes("usr/lib/gstreamer-1.0"), "checks bundled plugin directory");
  assert.ok(wf.includes("libgstapp.so*"), "checks appsink plugin");
  assert.ok(wf.includes("libgstautodetect.so*"), "checks autoaudiosink plugin");
  assert.ok(wf.includes("linuxdeploy-plugin-gstreamer.sh"), "checks GStreamer AppRun hook");
  assert.ok(wf.includes("GST_PLUGIN_SYSTEM_PATH_1_0"), "checks hook points at bundled plugins");
});

test("Rust exposes audioAvailable from the GStreamer plugin probe", () => {
  assert.ok(rustMain.includes("audio_available: bool"), "ConfigView carries audioAvailable");
  assert.ok(rustMain.includes("audio_available: audio_plugins_available()"), "view fills the field");
  assert.ok(rustMain.includes("libgstapp.so"), "probe looks for appsink plugin");
  assert.ok(rustMain.includes("libgstautodetect.so"), "probe looks for autoaudiosink plugin");
  assert.ok(rustMain.includes("/usr/lib64/gstreamer-1.0"), "probe covers Fedora's plugin dir");
  assert.ok(rustMain.includes("GST_PLUGIN_SYSTEM_PATH_1_0"), "probe honors the AppRun hook env");
  assert.ok(rustMain.includes("audio_plugin_probe_requires_appsink_and_autoaudiosink"), "probe has a unit test");
});

test("frontend disables audio when Rust reports it unavailable (#161)", () => {
  assert.ok(app.includes("audioAvailable = cfg.audioAvailable !== false;"), "loadConfig reads audioAvailable");
  assert.ok(app.includes("if (!audioAvailable) disableAudio();"), "missing plugins disable audio on load");
  assert.ok(app.includes("audioAvailable: true,"), "preview mock reports audio available");
  const sync = app.slice(app.indexOf("function syncMusic()"), app.indexOf("function unlockMusic()"));
  assert.ok(sync.includes("if (!audioAvailable) return;"), "syncMusic stays silent without audio");
  const play = app.slice(app.indexOf("function playMusicEl("), app.indexOf("function syncMusic()"));
  assert.ok(play.includes("if (!audioAvailable) return;"), "playMusicEl stays silent without audio");
  const ui = app.slice(app.indexOf("function playUiSound(kind)"), app.indexOf("field(\"music-toggle\")"));
  assert.ok(ui.includes("if (!audioAvailable) return false;"), "UI sounds stay silent without audio");
  assert.ok(app.includes('el.addEventListener("error", () => { if (el.getAttribute("src")) disableAudio(); });'), "media error disables audio");
});

test("disableAudio pauses and clears media, closes the AudioContext and is idempotent (#161)", () => {
  const start = app.indexOf("let audioAvailable = true;");
  const end = app.indexOf("function musicSettingsNow()", start);
  assert.ok(start >= 0 && end > start, "audio guard block found in app.js");
  const block = app.slice(start, end);
  const events = [];
  const makeEl = () => ({
    src: "audio/snes.ogg",
    paused: false,
    pauseCalls: 0,
    cleared: 0,
    loads: 0,
    pause() { this.pauseCalls += 1; this.paused = true; },
    removeAttribute(name) { if (name === "src") { this.cleared += 1; this.src = ""; } },
    load() { this.loads += 1; },
    getAttribute(name) { return name === "src" ? this.src : null; },
    addEventListener(type, fn) { events.push({ type, fn }); },
  });
  const els = [makeEl(), makeEl()];
  const sandbox = {
    musicEls: els,
    uiAudioCtx: { closed: 0, close() { this.closed += 1; } },
  };
  vm.createContext(sandbox);
  vm.runInContext(
    block + "\nthis.__disable = disableAudio; this.__available = () => audioAvailable;",
    sandbox,
  );
  assert.equal(sandbox.__available(), true, "starts enabled");
  assert.equal(events.length, 2, "both music elements listen for media errors");
  sandbox.__disable();
  assert.equal(sandbox.__available(), false, "audio marked unavailable");
  for (const el of els) {
    assert.equal(el.pauseCalls, 1);
    assert.equal(el.cleared, 1);
    assert.equal(el.loads, 1);
    assert.equal(el.src, "");
  }
  assert.equal(sandbox.uiAudioCtx, null, "AudioContext released");
  sandbox.__disable();
  assert.equal(sandbox.__available(), false, "calling again stays disabled");
});

test("README documents Linux AppImage/deb runtime dependencies and audio fallback", () => {
  assert.ok(readme.includes("Linux desktop (AppImage and .deb)"), "Linux desktop section");
  assert.ok(readme.includes("bundleMediaFramework"), "explains bundled GStreamer media plugins");
  assert.ok(readme.includes("gstreamer1.0-plugins-base"), "deb runtime dependency named");
  assert.ok(readme.includes("gstreamer1.0-plugins-good"), "deb runtime dependency named");
  assert.ok(readme.includes("webkit2gtk4.1"), "Fedora equivalent named");
  assert.ok(readme.includes("--appimage-extract-and-run"), "FUSE-free AppImage run documented");
  assert.ok(readme.includes("Audio guard"), "audio fallback documented");
});
