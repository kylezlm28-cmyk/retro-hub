"use strict";

// Thin view over the Rust commands (get_config / save_config /
// list_games / play_game). Everything dynamic is written with
// textContent. The token is write-only here: the backend never
// sends it back, and this page never puts it in a URL.

// Invoke layer: real Tauri commands in the app; a self-contained
// mock when the same page runs in a plain browser (the preview
// build, issue #18 step 2). The mock never touches the network:
// get_config/list_games come from static fake data and play_game
// simulates xenia/download progress events locally.
const realInvoke = window.__TAURI__?.core?.invoke;
const realListen = window.__TAURI__?.event?.listen;
const isPreview = !realInvoke;

// `cover` is an optional field (relative image path). When it is
// absent the tile falls back to the title typeset on a color. The
// preview build ships a few third-party boxarts under covers/ for
// design mockups only (client/preview-covers/, copied by
// build-preview.sh, never part of the app bundle).
const MOCK_GAMES = [
  { id: 1, title: "Halo 3", system_id: "xbox360", size_bytes: 7300000000, hash_state: "done" },
  { id: 2, title: "Bayonetta", system_id: "xbox360", size_bytes: 6900000000, hash_state: "done", cover: "covers/bayonetta.png" },
  { id: 3, title: "Portal 2", system_id: "xbox360", size_bytes: 6500000000, hash_state: "deferred", cover: "covers/portal-2.png" },
  { id: 4, title: "Dead Rising", system_id: "xbox360", size_bytes: 5800000000, hash_state: "done", cover: "covers/dead-rising.png" },
  { id: 5, title: "Fable II", system_id: "xbox360", size_bytes: 6200000000, hash_state: "deferred" },
  { id: 6, title: "Catherine", system_id: "xbox360", size_bytes: 7600000000, hash_state: "done", cover: "covers/catherine.png" },
  { id: 7, title: "Dead or Alive 5", system_id: "xbox360", size_bytes: 6800000000, hash_state: "done", cover: "covers/doa5.png" },
  { id: 8, title: "Final Fantasy XIII", system_id: "xbox360", size_bytes: 11000000000, hash_state: "done", cover: "covers/ffxiii.png" },
];
const mockConfig = {
  serverUrl: "http://127.0.0.1:3000",
  xeniaPath: "",
  cacheDir: "C:\\Users\\Preview\\AppData\\Local\\Retro Hub\\cache\\games",
  cacheLimitMb: 20480,
  hasToken: true,
};
const mockListeners = {};
function mockEmit(event, payload) {
  for (const handler of mockListeners[event] || []) {
    try { handler({ payload }); } catch (e) { /* preview only */ }
  }
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function mockInvoke(cmd, args) {
  switch (cmd) {
    case "get_config":
      return { ...mockConfig };
    case "save_config":
      if (args.serverUrl) mockConfig.serverUrl = args.serverUrl;
      if (typeof args.xeniaPath === "string") mockConfig.xeniaPath = args.xeniaPath;
      if (typeof args.cacheLimitMb === "number") mockConfig.cacheLimitMb = args.cacheLimitMb;
      if (args.token) mockConfig.hasToken = true;
      return { ...mockConfig };
    case "list_games":
      return MOCK_GAMES.map((g) => ({ ...g }));
    case "install_xenia":
      for (let p = 0; p <= 100; p += 25) {
        mockEmit("xenia-progress", { downloadedBytes: (4975811 * p) / 100, totalBytes: 4975811 });
        await sleep(120);
      }
      mockConfig.xeniaPath = "C:\\Preview\\emulators\\xenia-02d2cb5\\xenia_canary.exe";
      return { ...mockConfig };
    case "pair_server":
      if (args.serverUrl) mockConfig.serverUrl = args.serverUrl;
      mockConfig.hasToken = true;
      return { ...mockConfig };
    case "play_game": {
      const game = MOCK_GAMES.find((g) => g.id === args.gameId) || MOCK_GAMES[0];
      for (let p = 0; p <= 100; p += 34) {
        mockEmit("xenia-progress", { downloadedBytes: (4975811 * p) / 100, totalBytes: 4975811 });
        await sleep(100);
      }
      const total = game.size_bytes;
      for (let p = 0; p <= 100; p += 20) {
        mockEmit("download-progress", {
          gameId: game.id, fileName: game.title + ".iso", fileIndex: 0, fileCount: 1,
          downloadedBytes: (total * p) / 100, totalBytes: total,
        });
        await sleep(160);
      }
      return {
        title: game.title,
        launchedPath: "C:\\Preview\\cache\\" + game.id + "\\default.xex",
        verified: true,
      };
    }
    default:
      throw new Error("mock: unknown command " + cmd);
  }
}
function mockListen(event, handler) {
  (mockListeners[event] = mockListeners[event] || []).push(handler);
  return Promise.resolve(() => {});
}

const invoke = isPreview ? mockInvoke : realInvoke;
const listen = isPreview ? mockListen : realListen;

const gamesList = document.getElementById("games");
const gamesEmpty = document.getElementById("games-empty");
const stateEl = document.getElementById("state-message");
const statusEl = document.getElementById("status");
const bgLayers = [document.getElementById("bg-a"), document.getElementById("bg-b")];
const railEl = document.getElementById("rail");
const pillFill = document.getElementById("pill-fill");
const pillLabel = document.getElementById("pill-label");
const bgWatermarkEl = document.getElementById("bg-watermark");
const hubCoverEl = document.getElementById("hub-cover");
const hubCardEl = document.getElementById("hub-card");
const hubCardMarkEl = document.getElementById("hub-card-mark");
const hubCardTitleEl = document.getElementById("hub-card-title");
const bgVeilEl = document.getElementById("bg-veil");
let bgArt = "";
// Each backdrop layer holds one <img> for the cover art (an <img>
// loads everywhere the tile covers do; a CSS url() may not).
bgLayers.forEach((layer) => {
  const img = document.createElement("img");
  img.alt = "";
  layer.appendChild(img);
});
const previewBadge = document.getElementById("preview-badge");
const clockEl = document.getElementById("clock");
const settingsBtn = document.getElementById("settings-btn");
const playPill = document.getElementById("play-btn");
const hintsLibrary = document.getElementById("hints-library");
const hintsSettings = document.getElementById("hints-settings");
const detailTitle = document.getElementById("detail-title");
const detailMeta = document.getElementById("detail-meta");
const chipSystemEl = document.getElementById("chip-system");
const chipSizeEl = document.getElementById("chip-size");
const railCountEl = document.getElementById("rail-count");
const progressLabel = document.getElementById("progress-label");
const libraryScreen = document.getElementById("screen-library");
const settingsScreen = document.getElementById("screen-settings");
const installXeniaBtn = document.getElementById("install-xenia");
const pairBtn = document.getElementById("pair");

let playing = false;
let hasToken = false;
let currentGames = [];
let focusedIndex = -1;
let currentScreen = "library";

// Flat, sober tile colors (no gradients/glow). The slot is picked
// deterministically from the title by RetroNav.tileColorIndex.
const TILE_COLORS = ["#3b5fa8", "#7b4a9e", "#1f7a6c", "#a85d34", "#4b7a38", "#9c3a58"];
const SETTINGS_COLOR = "#1b2a4a";

// Crossfade the full-screen backdrop to a new tint: the hidden
// layer takes the color, then the layers swap opacity.
let bgFront = 0;
let bgColor = "";
// The tile color is blended into the near-black base (about a
// quarter strength) so the backdrop stays deep and dark, only
// tinted by the focused game.
const BASE_RGB = [8, 14, 30];
function hexToRgb(hex) {
  return [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
}
function tint(rgb, amount) {
  const out = rgb.map((v, k) => Math.round(BASE_RGB[k] + (v - BASE_RGB[k]) * amount));
  return "rgb(" + out.join(",") + ")";
}

// Dominant color of a local cover: shrink to 24x24 on a canvas and
// average the pixels, weighting colorful ones so a white or black
// border does not win. Same-origin files only; any failure (tainted
// canvas, decode error) returns null and the palette color is used.
function dominantRgb(img) {
  try {
    const size = 24;
    const canvas = document.createElement("canvas");
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    ctx.drawImage(img, 0, 0, size, size);
    const data = ctx.getImageData(0, 0, size, size).data;
    let r = 0, g = 0, b = 0, weight = 0;
    for (let i = 0; i < data.length; i += 4) {
      const max = Math.max(data[i], data[i + 1], data[i + 2]);
      const min = Math.min(data[i], data[i + 1], data[i + 2]);
      const w = (max - min) / 255 + 0.03;
      r += data[i] * w; g += data[i + 1] * w; b += data[i + 2] * w; weight += w;
    }
    return [r / weight, g / weight, b / weight].map(Math.round);
  } catch (e) {
    return null;
  }
}
function gameRgb(game) {
  return game._rgb || hexToRgb(TILE_COLORS[RetroNav.tileColorIndex(game.title, TILE_COLORS.length)]);
}
function setBackdrop(rgb, cover) {
  const color = tint(rgb, 0.3);
  const art = cover || "";
  if (color === bgColor && art === bgArt) return;
  bgColor = color;
  bgArt = art;
  const next = 1 - bgFront;
  bgLayers[next].style.backgroundColor = color;
  const artImg = bgLayers[next].firstElementChild;
  if (art) {
    if (artImg.getAttribute("src") !== art) artImg.src = art;
  } else {
    artImg.removeAttribute("src");
  }
  bgLayers[next].classList.toggle("art", !!art);
  bgVeilEl.classList.toggle("on", !!art);
  bgLayers[next].classList.add("on");
  bgLayers[bgFront].classList.remove("on");
  bgFront = next;
}

function setStatus(text) {
  statusEl.textContent = text;
}

/// Prominent state box above the game list (issue #5 part 2):
/// token missing, server unreachable, 401, 503, empty library.
/// Text only; hidden when everything is fine.
function showState(text) {
  stateEl.textContent = text;
  stateEl.hidden = false;
}
function clearState() {
  stateEl.textContent = "";
  stateEl.hidden = true;
}

const TOKEN_MISSING_TEXT =
  "Token not set. Easiest: look at the server window for its " +
  "one-time pairing code, type the Server URL and that code in " +
  "Settings below, and press Pair with server. (Or paste a token " +
  "there if your server uses RETRO_HUB_TOKEN.) Without a token, " +
  "Play and downloads fail with 401/503.";

const EMPTY_LIBRARY_TEXT =
  "The library is empty: the server found no games. On the " +
  "server PC, put an Xbox 360 game in one of these layouts " +
  "inside the library folder, then restart the server:\n" +
  "  library\\xbox360\\MyGame.iso\n" +
  "  library\\xbox360\\MyGame\\default.xex\n" +
  "  library\\xbox360\\MyGame.data\\Data0000 (GOD package)";

function stateTextForError(e, fallback) {
  const kind = e && typeof e === "object" ? e.kind : null;
  const message = e && typeof e === "object" && e.message ? String(e.message) : null;
  if (message) return message;
  switch (kind) {
    case "token_missing": return TOKEN_MISSING_TEXT;
    case "unauthorized":
      return "The server rejected the token (401). Check the token in Settings matches RETRO_HUB_TOKEN on the server.";
    case "unavailable":
      return "The server is not configured for downloads (503). Start retro-hub-server with RETRO_HUB_TOKEN set.";
    case "unreachable":
      return "Cannot reach the server. Is retro-hub-server running? For a first test on one PC, the Server URL is http://127.0.0.1:3000.";
    default:
      return fallback + ": " + e;
  }
}

// Cache folder and token state sit on two lines: one fact per line.
function renderCacheInfo(cfg) {
  document.getElementById("cache-dir").textContent = "Cache folder: " + cfg.cacheDir;
  document.getElementById("token-state").textContent = cfg.hasToken
    ? "Server token: saved"
    : "Server token: not saved yet";
}

const SYSTEM_NAMES = { xbox360: "Xbox 360", snes: "SNES", gba: "GBA", ps1: "PS1" };
function systemName(id) {
  return SYSTEM_NAMES[id] || id;
}

function formatSize(bytes) {
  if (bytes >= 1024 ** 3) return (bytes / 1024 ** 3).toFixed(1) + " GB";
  if (bytes >= 1024 ** 2) return (bytes / 1024 ** 2).toFixed(1) + " MB";
  return bytes + " B";
}

function requireTauri() {
  if (!invoke) {
    setStatus("This page must run inside the Retro Hub app.");
    return false;
  }
  return true;
}

async function loadConfig() {
  if (!requireTauri()) return;
  try {
    const cfg = await invoke("get_config");
    hasToken = !!cfg.hasToken;
    document.getElementById("server-url").value = cfg.serverUrl;
    document.getElementById("xenia-path").value = cfg.xeniaPath;
    document.getElementById("cache-limit").value = cfg.cacheLimitMb;
    renderCacheInfo(cfg);
    if (!cfg.hasToken) {
      showState(TOKEN_MISSING_TEXT);
    }
  } catch (e) {
    setStatus("Could not read settings: " + e);
  }
}

function renderGames(games) {
  currentGames = games;
  gamesList.replaceChildren();
  games.forEach((game, idx) => {
    const row = document.createElement("li");
    const tile = document.createElement("div");
    tile.className = "tile";
    const fallbackColor = TILE_COLORS[RetroNav.tileColorIndex(game.title, TILE_COLORS.length)];
    if (!game.cover) tile.style.backgroundColor = fallbackColor;
    tile.setAttribute("aria-label", game.title);

    if (game.cover) {
      // Cover art fills the tile; if the file fails to load, drop the
      // image and show the typeset fallback instead.
      tile.classList.add("has-cover");
      const img = document.createElement("img");
      img.className = "tile-cover";
      img.alt = "";
      img.decoding = "async";
      img.addEventListener("load", () => {
        game._rgb = dominantRgb(img);
        if (game._rgb && currentGames[focusedIndex] === game) setBackdrop(game._rgb);
      });
      img.addEventListener("error", () => {
        game.cover = null;
        tile.style.backgroundColor = fallbackColor;
        tile.classList.remove("has-cover");
        img.remove();
        if (currentGames[focusedIndex] === game) selectGame(focusedIndex);
      });
      img.src = game.cover;
      tile.appendChild(img);
    }

    const mark = document.createElement("span");
    mark.className = "tile-mark";
    mark.textContent = RetroNav.initials(game.title);
    tile.appendChild(mark);

    const title = document.createElement("span");
    title.className = "tile-title";
    title.textContent = game.title;
    tile.appendChild(title);

    tile.addEventListener("click", () => {
      if (idx === focusedIndex) playCurrent();
      else selectGame(idx);
    });
    row.appendChild(tile);
    gamesList.appendChild(row);
  });
  focusedIndex = RetroNav.clampIndex(focusedIndex < 0 ? 0 : focusedIndex, games.length);
  selectGame(focusedIndex);
}

// Right side of the hub: the cover when there is one, else a typeset
// card in the tile color (same size, so nothing jumps). null hides both.
function setHubArt(game) {
  const cover = game && game.cover;
  hubCoverEl.hidden = !cover;
  hubCardEl.hidden = !game || !!cover;
  bgWatermarkEl.textContent = "";
  if (!game) return;
  if (cover) {
    if (hubCoverEl.getAttribute("src") !== cover) hubCoverEl.src = cover;
  } else {
    hubCardEl.style.backgroundColor =
      TILE_COLORS[RetroNav.tileColorIndex(game.title, TILE_COLORS.length)];
    hubCardMarkEl.textContent = RetroNav.initials(game.title);
    hubCardTitleEl.textContent = game.title;
  }
}

function selectGame(index) {
  focusedIndex = RetroNav.clampIndex(index, currentGames.length);
  const tiles = gamesList.querySelectorAll(".tile");
  tiles.forEach((tile, i) => tile.classList.toggle("focused", i === focusedIndex));
  const game = currentGames[focusedIndex];
  if (game) {
    detailTitle.textContent = game.title;
    // retro-hub-core serializes Game with snake_case field names.
    detailMeta.textContent = systemName(game.system_id) + " · " + formatSize(game.size_bytes);
    chipSystemEl.textContent = systemName(game.system_id);
    chipSizeEl.textContent = formatSize(game.size_bytes);
    railCountEl.textContent = focusedIndex + 1 + " of " + currentGames.length;
    setBackdrop(gameRgb(game), game.cover);
    setHubArt(game);
    positionRail(tiles[focusedIndex]);
  } else {
    detailTitle.textContent = "No game selected";
    detailMeta.textContent = "";
    chipSystemEl.textContent = "";
    chipSizeEl.textContent = "";
    railCountEl.textContent = "";
    setHubArt(null);
    setBackdrop(hexToRgb(SETTINGS_COLOR));
    gamesList.style.transform = "translateX(0)";
  }
}

// Keep the focused tile resting on the same left edge as the title
// above it: the track slides under it, never past either end, so
// no dead space opens on the right. Transform only.
function positionRail(focusedTile) {
  if (!focusedTile) return;
  const anchor = 116 * (railEl.clientWidth / 1920);
  const natural = focusedTile.offsetLeft;
  const maxShift = Math.max(0, gamesList.scrollWidth - railEl.clientWidth);
  const shift = Math.max(0, Math.min(maxShift, natural - anchor));
  gamesList.style.transform = "translateX(" + -shift + "px)";
}
window.addEventListener("resize", () => selectGame(focusedIndex));

async function refreshGames() {
  if (!requireTauri()) return;
  if (!hasToken) {
    currentGames = [];
    focusedIndex = -1;
    gamesList.replaceChildren();
    selectGame(-1);
    gamesEmpty.hidden = false;
    gamesEmpty.textContent = "No games loaded yet.";
    showState(TOKEN_MISSING_TEXT);
    setStatus("Token not set: pair with the server in Settings, then Refresh.");
    return;
  }
  clearState();
  setStatus("Loading library from the server...");
  try {
    const games = await invoke("list_games", { system: null });
    renderGames(games);
    gamesEmpty.hidden = games.length > 0;
    if (games.length === 0) {
      gamesEmpty.textContent = "The server library is empty.";
      showState(EMPTY_LIBRARY_TEXT);
    }
    // Success needs no status line; the rail is the proof.
    setStatus("");
  } catch (e) {
    currentGames = [];
    focusedIndex = -1;
    gamesList.replaceChildren();
    selectGame(-1);
    const text = stateTextForError(e, "Could not load the library");
    showState(text);
    setStatus(text);
  }
}

// --- On-screen keyboard (gamepad text entry for Settings) ---
// Opens from Settings with A on a text field. It only edits the
// field's value; nothing is saved until "Save settings".

const oskEl = document.getElementById("osk");
const oskLabelEl = document.getElementById("osk-label");
const oskValueEl = document.getElementById("osk-value");
const oskKeysEl = document.getElementById("osk-keys");
const osk = { open: false, input: null, text: "", shift: false, row: 0, col: 0, rows: [] };

function oskLayout(input) {
  const digitsOnly = input.type === "number" || input.dataset.osk === "code";
  const chars = (str) => Array.from(str, (c) => ({ kind: "char", ch: c }));
  const rows = [];
  if (digitsOnly) {
    // Pairing codes look like 4821-7730; the cache limit is a number.
    rows.push(chars(input.type === "number" ? "1234567890" : "1234567890-"));
    rows.push([
      { kind: "back", label: "Delete", grow: 2 },
      { kind: "clear", label: "Clear", grow: 2 },
      { kind: "done", label: "Done", grow: 2 },
    ]);
    return rows;
  }
  rows.push(chars("1234567890"));
  rows.push(chars("qwertyuiop"));
  rows.push(chars("asdfghjkl_"));
  rows.push(chars("zxcvbnm.-:"));
  rows.push(chars("/\\@?=&%+#~"));
  rows.push([
    { kind: "shift", label: "Shift", grow: 2 },
    { kind: "space", label: "Space", grow: 4 },
    { kind: "back", label: "Delete", grow: 2 },
    { kind: "clear", label: "Clear", grow: 2 },
    { kind: "done", label: "Done", grow: 2 },
  ]);
  return rows;
}

function oskKeyLabel(key) {
  if (key.kind !== "char") return key.label;
  return osk.shift ? key.ch.toUpperCase() : key.ch;
}

function oskRender() {
  oskKeysEl.replaceChildren();
  osk.rows.forEach((row, r) => {
    const rowEl = document.createElement("div");
    rowEl.className = "osk-row";
    row.forEach((key, c) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "osk-key" + (key.kind === "char" ? "" : " action") +
        (key.grow ? " grow-" + key.grow : "");
      btn.textContent = oskKeyLabel(key);
      btn.addEventListener("click", () => {
        osk.row = r;
        osk.col = c;
        oskPress(key);
      });
      key.el = btn;
      rowEl.appendChild(btn);
    });
    oskKeysEl.appendChild(rowEl);
  });
  oskRefreshShift();
}

function oskRefreshShift() {
  osk.rows.forEach((row) => row.forEach((key) => {
    if (key.kind === "char") key.el.textContent = oskKeyLabel(key);
    if (key.kind === "shift") key.el.classList.toggle("on", osk.shift);
  }));
}

function oskSync() {
  const input = osk.input;
  input.value = osk.text;
  input.dispatchEvent(new Event("input", { bubbles: true }));
  oskValueEl.textContent = input.type === "password" ? "•".repeat(osk.text.length) : osk.text;
}

function oskFocusKey() {
  const key = osk.rows[osk.row][osk.col];
  if (key) key.el.focus();
}

function openOsk(input) {
  const label = input.closest("label");
  const name = label
    ? Array.from(label.childNodes).filter((n) => n.nodeType === 3)
        .map((n) => n.textContent.trim()).join(" ").trim()
    : "";
  osk.open = true;
  osk.input = input;
  osk.text = input.value || "";
  osk.shift = false;
  osk.rows = oskLayout(input);
  osk.row = 0;
  osk.col = 0;
  oskLabelEl.textContent = name;
  oskEl.hidden = false;
  oskRender();
  oskSync();
  oskFocusKey();
}

function closeOsk() {
  if (!osk.open) return;
  osk.open = false;
  oskEl.hidden = true;
  const input = osk.input;
  osk.input = null;
  if (input) input.focus();
}

function oskPress(key) {
  switch (key.kind) {
    case "char":
      osk.text += osk.shift ? key.ch.toUpperCase() : key.ch;
      break;
    case "space":
      osk.text += " ";
      break;
    case "back":
      osk.text = osk.text.slice(0, -1);
      break;
    case "clear":
      osk.text = "";
      break;
    case "shift":
      osk.shift = !osk.shift;
      oskRefreshShift();
      return;
    case "done":
      closeOsk();
      return;
  }
  oskSync();
}

function oskPressFocused() {
  const key = osk.rows[osk.row][osk.col];
  if (key) oskPress(key);
}

function oskMove(dir) {
  const row = osk.rows[osk.row];
  if (dir === "left" || dir === "right") {
    osk.col = (osk.col + (dir === "left" ? -1 : 1) + row.length) % row.length;
  } else {
    // Up/down: land on the key nearest to the current horizontal center.
    const rect = row[osk.col].el.getBoundingClientRect();
    const cx = rect.left + rect.width / 2;
    osk.row = (osk.row + (dir === "up" ? -1 : 1) + osk.rows.length) % osk.rows.length;
    let best = 0;
    let bestDist = Infinity;
    osk.rows[osk.row].forEach((key, i) => {
      const r = key.el.getBoundingClientRect();
      const d = Math.abs(r.left + r.width / 2 - cx);
      if (d < bestDist) { best = i; bestDist = d; }
    });
    osk.col = best;
  }
  oskFocusKey();
}

function oskAction(kind) {
  const key = osk.rows.flat().find((k) => k.kind === kind);
  if (key) oskPress(key);
}

// --- Console navigation (issue #18): screens, keyboard, gamepad ---

function showScreen(name) {
  closeOsk();
  currentScreen = name;
  libraryScreen.hidden = name !== "library";
  settingsScreen.hidden = name !== "settings";
  hintsLibrary.hidden = name !== "library";
  hintsSettings.hidden = name !== "settings";
  if (name === "settings") {
    setBackdrop(hexToRgb(SETTINGS_COLOR));
    setHubArt(null);
  }
  if (name === "settings") {
    const first = settingsScreen.querySelector("input");
    if (first) first.focus();
  } else {
    selectGame(focusedIndex);
  }
}

function settingsFocusables() {
  return Array.from(settingsScreen.querySelectorAll("input, button")).filter(
    (el) => !el.disabled && el.offsetParent !== null
  );
}

function moveSettingsFocus(delta) {
  const items = settingsFocusables();
  if (items.length === 0) return;
  const at = items.indexOf(document.activeElement);
  const next = RetroNav.clampIndex(at < 0 ? 0 : at + delta, items.length);
  items[next].focus();
}

function handleDirection(dir) {
  if (osk.open) {
    oskMove(dir);
    return;
  }
  if (currentScreen === "settings") {
    if (dir === "up") moveSettingsFocus(-1);
    else if (dir === "down") moveSettingsFocus(1);
    return;
  }
  selectGame(RetroNav.move(focusedIndex, dir, currentGames.length));
}

function activateFocused() {
  if (osk.open) {
    oskPressFocused();
    return;
  }
  if (currentScreen === "settings") {
    const el = document.activeElement;
    if (el && el.tagName === "INPUT") openOsk(el);
    else if (el && el.tagName === "BUTTON") el.click();
    else moveSettingsFocus(1);
    return;
  }
  playCurrent();
}

function goBack() {
  if (osk.open) {
    oskAction("back");
    return;
  }
  if (currentScreen === "settings") showScreen("library");
}

function playCurrent() {
  const game = currentGames[focusedIndex];
  if (game && !playing) play(game.id, game.title, null);
}

document.addEventListener("keydown", (event) => {
  const tag = event.target && event.target.tagName;
  if (osk.open) {
    // Enter and Space press the focused key through its own click.
    const dirs = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
    if (dirs[event.key]) {
      event.preventDefault();
      oskMove(dirs[event.key]);
    } else if (event.key === "Escape") {
      event.preventDefault();
      closeOsk();
    } else if (event.key === "Backspace") {
      event.preventDefault();
      oskAction("back");
    }
    return;
  }
  if (currentScreen === "settings") {
    if (event.key === "Escape") {
      event.preventDefault();
      goBack();
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      moveSettingsFocus(1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      moveSettingsFocus(-1);
    }
    return;
  }
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
  if (tag === "BUTTON" && (event.key === "Enter" || event.key === " ")) return;
  const dirs = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
  if (dirs[event.key]) {
    event.preventDefault();
    handleDirection(dirs[event.key]);
  } else if (event.key === "Enter") {
    event.preventDefault();
    playCurrent();
  } else if (event.key === "Tab") {
    event.preventDefault();
    showScreen("settings");
  } else if (event.key === "r" || event.key === "R") {
    refreshGames();
  }
});

// Gamepad API polling: D-pad (buttons 12-15) and left stick move,
// A (0) activates, B (1) goes back. Everything is edge-triggered.
let padPrevButtons = [];
const padAxisState = { left: false, right: false, up: false, down: false };
function pollGamepad() {
  requestAnimationFrame(pollGamepad);
  if (!navigator.getGamepads) return;
  const pads = navigator.getGamepads();
  let pad = null;
  for (const p of pads) {
    if (p && p.connected) { pad = p; break; }
  }
  if (!pad) return;
  const dirs = [
    [14, "left"], [15, "right"], [12, "up"], [13, "down"],
  ];
  for (const [button, dir] of dirs) {
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, button) && !playing) {
      handleDirection(dir);
    }
  }
  if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 0) && !playing) {
    activateFocused();
  }
  if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 1)) {
    goBack();
  }
  if (osk.open) {
    // X types a space, Y toggles Shift, Menu closes the keyboard.
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 2)) oskAction("space");
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 3)) oskAction("shift");
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 9)) closeOsk();
  } else {
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 3) && currentScreen === "library" && !playing) {
      refreshGames();
    }
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 9)) {
      showScreen(currentScreen === "library" ? "settings" : "library");
    }
  }
  // Store normalized booleans: real entries are GamepadButton
  // objects (always truthy), so !!b would latch every button on.
  padPrevButtons = Array.from(pad.buttons, (b) => RetroNav.buttonPressed(b));
  const ax = pad.axes[0] || 0;
  const ay = pad.axes[1] || 0;
  // axisActive is magnitude-based, so split by sign for direction.
  const signed = {
    left: RetroNav.axisActive(ax, padAxisState.left) && ax < 0,
    right: RetroNav.axisActive(ax, padAxisState.right) && ax > 0,
    up: RetroNav.axisActive(ay, padAxisState.up) && ay < 0,
    down: RetroNav.axisActive(ay, padAxisState.down) && ay > 0,
  };
  for (const dir of Object.keys(signed)) {
    if (signed[dir] && !padAxisState[dir] && !playing) handleDirection(dir);
    padAxisState[dir] = signed[dir];
  }
}

// Progress lives inside the Play pill: a fill grows left to right.
function setPillProgress(pct) {
  pillFill.style.transform = "scaleX(" + Math.max(0, Math.min(100, pct)) / 100 + ")";
  playPill.setAttribute("aria-busy", pct > 0 ? "true" : "false");
}

async function play(gameId, title, playBtn) {
  if (playing) return;
  playing = true;
  if (playBtn) playBtn.disabled = true;
  playPill.disabled = true;
  pillLabel.textContent = "Preparing…";
  setPillProgress(0);
  progressLabel.hidden = false;
  progressLabel.textContent = "Getting " + title + " ready (Xenia Canary downloads first if needed)";
  setStatus("Preparing " + title + " (downloading Xenia Canary first if needed)...");
  try {
    const result = await invoke("play_game", { gameId });
    setStatus(
      "Launched " + result.title + (result.verified ? " (hash verified)" : "") + ": " + result.launchedPath
    );
  } catch (e) {
    setStatus("Play failed: " + e);
  } finally {
    playing = false;
    if (playBtn) playBtn.disabled = false;
    playPill.disabled = false;
    pillLabel.textContent = "Play";
    setPillProgress(0);
    progressLabel.hidden = true;
  }
}

if (listen) {
  listen("xenia-progress", (event) => {
    const p = event.payload;
    progressLabel.hidden = false;
    if (p.totalBytes > 0) {
      const pct = Math.round((100 * p.downloadedBytes) / p.totalBytes);
      setPillProgress(pct);
      pillLabel.textContent = pct + "%";
      progressLabel.textContent = "Downloading Xenia Canary";
      setStatus(
        "Downloading Xenia Canary (automatic, checksum-verified) - " +
        pct + "% (" + formatSize(p.downloadedBytes) + " / " + formatSize(p.totalBytes) + ")"
      );
    } else {
      progressLabel.textContent = "Downloading Xenia Canary";
      setStatus("Downloading Xenia Canary (" + formatSize(p.downloadedBytes) + ")...");
    }
  }).catch(() => {});

  listen("download-progress", (event) => {
    const p = event.payload;
    if (p.totalBytes > 0) {
      const pct = Math.round((100 * p.downloadedBytes) / p.totalBytes);
      setPillProgress(pct);
      progressLabel.hidden = false;
      pillLabel.textContent = pct + "%";
      progressLabel.textContent =
        "Downloading " + p.fileName + " (file " + (p.fileIndex + 1) + "/" + p.fileCount + ")";
      setStatus(
        "Downloading " + p.fileName + " (file " + (p.fileIndex + 1) + "/" + p.fileCount +
        ") - " + pct + "% (" + formatSize(p.downloadedBytes) + " / " + formatSize(p.totalBytes) + ")"
      );
    }
  }).catch(() => {});
}

document.getElementById("settings").addEventListener("submit", async (ev) => {
  ev.preventDefault();
  if (!requireTauri()) return;
  const tokenValue = document.getElementById("token").value;
  try {
    const cfg = await invoke("save_config", {
      serverUrl: document.getElementById("server-url").value,
      xeniaPath: document.getElementById("xenia-path").value,
      cacheLimitMb: Number(document.getElementById("cache-limit").value || 0),
      // null = keep the saved token; the backend never echoes it back.
      token: tokenValue ? tokenValue : null,
    });
    document.getElementById("token").value = "";
    hasToken = !!cfg.hasToken;
    renderCacheInfo(cfg);
    if (cfg.hasToken) {
      clearState();
    } else {
      showState(TOKEN_MISSING_TEXT);
    }
    setStatus("Settings saved.");
  } catch (e) {
    setStatus("Could not save settings: " + e);
  }
});

pairBtn.addEventListener("click", async () => {
  if (!requireTauri()) return;
  const serverUrl = document.getElementById("server-url").value;
  const code = document.getElementById("pair-code").value;
  pairBtn.disabled = true;
  setStatus("Pairing with the server...");
  try {
    const cfg = await invoke("pair_server", { serverUrl, code });
    document.getElementById("pair-code").value = "";
    hasToken = !!cfg.hasToken;
    renderCacheInfo(cfg);
    clearState();
    setStatus("Paired: token saved (it is never shown). Loading the library...");
    await refreshGames();
  } catch (e) {
    setStatus("Pairing failed: " + e);
  } finally {
    pairBtn.disabled = false;
  }
});

installXeniaBtn.addEventListener("click", async () => {
  if (!requireTauri()) return;
  installXeniaBtn.disabled = true;
  setStatus("Downloading Xenia Canary (automatic, checksum-verified)...");
  try {
    const cfg = await invoke("install_xenia");
    document.getElementById("xenia-path").value = cfg.xeniaPath;
    setStatus("Xenia Canary ready: " + cfg.xeniaPath);
  } catch (e) {
    setStatus("Xenia download failed: " + e);
  } finally {
    installXeniaBtn.disabled = false;
  }
});

playPill.addEventListener("click", playCurrent);
settingsBtn.addEventListener("click", () => showScreen("settings"));
if (isPreview) previewBadge.hidden = false;
function updateClock() {
  const now = new Date();
  clockEl.textContent =
    String(now.getHours()).padStart(2, "0") + ":" + String(now.getMinutes()).padStart(2, "0");
}
updateClock();
setInterval(updateClock, 20000);
showScreen("library");
if (navigator.getGamepads) pollGamepad();
loadConfig().then(() => {
  if (hasToken) refreshGames();
});
