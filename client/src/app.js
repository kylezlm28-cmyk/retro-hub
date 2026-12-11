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
// `cached` is optional too: true/false when the backend knows whether
// the game is already on this PC. Absent = the line stays silent.
// `art` (wide picture), `genre`, `year`, `developer`, `description` and
// `last_played_unix` are optional as well: what is missing is not shown.
const MOCK_GAMES = [
  { id: 1, title: "Halo 3", system_id: "xbox360", size_bytes: 7300000000, hash_state: "done", cached: true,
    genre: "Shooter", year: 2007, developer: "Bungie", last_played_unix: Math.floor(Date.now() / 1000) - 172800,
    description: "Master Chief returns to Earth to stop the Covenant and end the war." },
  { id: 2, title: "Bayonetta", system_id: "xbox360", size_bytes: 6900000000, hash_state: "done", cached: true, cover: "covers/bayonetta.png",
    genre: "Action", year: 2009, developer: "PlatinumGames", art: "covers/bayonetta-art.jpg", last_played_unix: Math.floor(Date.now() / 1000) - 18000,
    description: "A witch with guns on her heels fights angels to recover her lost memory." },
  { id: 3, title: "Portal 2", system_id: "xbox360", size_bytes: 6500000000, hash_state: "deferred", cached: false, cover: "covers/portal-2.png",
    genre: "Puzzle", year: 2011, developer: "Valve", art: "covers/portal-2-art.jpg",
    description: "Bend space with a portal gun to escape the ruins of Aperture Science, alone or with a friend." },
  { id: 4, title: "Dead Rising", system_id: "xbox360", size_bytes: 5800000000, hash_state: "done", cached: false, cover: "covers/dead-rising.png",
    genre: "Action", year: 2006, developer: "Capcom", art: "covers/dead-rising-art.jpg",
    description: "A photojournalist has 72 hours to survive a shopping mall full of zombies." },
  { id: 5, title: "Fable II", system_id: "xbox360", size_bytes: 6200000000, hash_state: "deferred", cached: false,
    genre: "Role-playing", year: 2008, developer: "Lionhead Studios",
    description: "Grow from a street child into the hero, or the villain, of Albion." },
  { id: 6, title: "Catherine", system_id: "xbox360", size_bytes: 7600000000, hash_state: "done", cached: false, cover: "covers/catherine.png",
    genre: "Puzzle", year: 2011, developer: "Atlus", art: "covers/catherine-art.jpg",
    description: "Climb collapsing towers by night, and sort out your love life by day." },
  { id: 7, title: "Dead or Alive 5", system_id: "xbox360", size_bytes: 6800000000, hash_state: "done", cached: true, cover: "covers/doa5.png",
    genre: "Fighting", year: 2012, developer: "Team Ninja", art: "covers/doa5-art.jpg", last_played_unix: Math.floor(Date.now() / 1000) - 777600,
    description: "Fast martial arts bouts in arenas that fall apart around the fighters." },
  { id: 8, title: "Final Fantasy XIII", system_id: "xbox360", size_bytes: 11000000000, hash_state: "done", cached: false, cover: "covers/ffxiii.png",
    genre: "Role-playing", year: 2010, developer: "Square Enix", art: "covers/ffxiii-art.jpg",
    description: "Lightning and five strangers turn against the gods who marked them." },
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
      const total = game.size_bytes;
      for (let p = 0; p <= 100 && !game.cached; p += 4) {
        mockEmit("download-progress", {
          gameId: game.id, fileName: game.title + ".iso", fileIndex: 0, fileCount: 1,
          downloadedBytes: (total * p) / 100, totalBytes: total,
        });
        await sleep(160);
      }
      await sleep(900);
      game.cached = true;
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
const statusEl = document.getElementById("status");
const bgEl = document.getElementById("bg");
const shelfEl = document.getElementById("shelf");
const detailText = document.getElementById("detail-text");
const factsEl = document.getElementById("facts");
const jobEl = document.getElementById("job");
const jobText = document.getElementById("job-text");
const jobFill = document.querySelector("#job-bar span");
const noticeEl = document.getElementById("notice");
const noticeTitleEl = document.getElementById("notice-title");
const noticeTextEl = document.getElementById("notice-text");
const noticeBtn = document.getElementById("notice-btn");
const previewBadge = document.getElementById("preview-badge");
const clockEl = document.getElementById("clock");
const profileBtn = document.getElementById("profile-btn");
const settingsBtn = document.getElementById("settings-btn");
const backBtn = document.getElementById("back-btn");
const detailTitle = document.getElementById("detail-title");
const libraryScreen = document.getElementById("screen-library");
const settingsScreen = document.getElementById("screen-settings");
const profileScreen = document.getElementById("screen-profile");
const installXeniaBtn = document.getElementById("install-xenia");
const pairBtn = document.getElementById("pair");

let playing = false;
// The game being prepared: { id, title, pct, text }. Progress belongs
// to it, not to whatever box has the focus. null when idle.
let job = null;
// Last play failure, shown under that game's title: { id, text }.
let playError = null;
// The game this session last started: certainly on this PC, even when
// the backend does not report `cached`.
let startedId = null;
// What the notice button (and A / Enter) does while a notice is up.
let noticeAction = null;
let hasToken = false;
let currentGames = [];
let focusedIndex = -1;
let currentScreen = "library";

// Flat, sober tile colors (no gradients/glow). The slot is picked
// deterministically from the title by RetroNav.tileColorIndex.
const TILE_COLORS = ["#3b5fa8", "#7b4a9e", "#1f7a6c", "#a85d34", "#4b7a38", "#9c3a58"];
const SETTINGS_COLOR = "#1b2a4a";

// Backdrop: the game's hue at one fixed, dark lightness, so white text
// reads on every game and the room still changes color.
function hexToRgb(hex) {
  return [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
}
function roomColor(rgb, light) {
  const [r, g, b] = rgb.map((v) => v / 255);
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;
  const l = (max + min) / 2;
  let h = 0;
  if (d > 0) {
    if (max === r) h = ((g - b) / d + 6) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
  }
  const sat = d === 0 ? 0 : d / (1 - Math.abs(2 * l - 1));
  const s = Math.min(0.68, sat * 2.2);
  const c = (1 - Math.abs(2 * light - 1)) * s;
  const ch = (n) => {
    const k = (n + h * 2) % 12;
    return Math.round(255 * (light - (c / 2) * Math.max(-1, Math.min(k - 3, 9 - k, 1))));
  };
  return [ch(0), ch(8), ch(4)];
}

// Strongest hue of a local cover: shrink to 24x24 on a canvas, sort the
// pixels into 12 hue groups and average the group with the most color.
// (A plain average turns a blue and orange cover grey.) Same-origin
// files only; any failure (tainted canvas, decode error) returns null
// and the palette color is used.
function dominantRgb(img) {
  try {
    const size = 24;
    const canvas = document.createElement("canvas");
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    ctx.drawImage(img, 0, 0, size, size);
    const data = ctx.getImageData(0, 0, size, size).data;
    const groups = Array.from({ length: 12 }, () => [0, 0, 0, 0]);
    for (let i = 0; i < data.length; i += 4) {
      const [r, g, b] = [data[i], data[i + 1], data[i + 2]];
      const d = Math.max(r, g, b) - Math.min(r, g, b);
      if (d === 0) continue;
      const max = Math.max(r, g, b);
      const h = max === r ? ((g - b) / d + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
      const group = groups[Math.round(h * 2) % 12];
      group[0] += r * d; group[1] += g * d; group[2] += b * d; group[3] += d;
    }
    const best = groups.reduce((a, b) => (b[3] > a[3] ? b : a));
    if (best[3] === 0) return [128, 128, 128];
    return best.slice(0, 3).map((v) => Math.round(v / best[3]));
  } catch (e) {
    return null;
  }
}
function tileColor(game) {
  return TILE_COLORS[RetroNav.tileColorIndex(game.title, TILE_COLORS.length)];
}

// Each change adds one opaque layer (room color plus the cover art over
// it, if any) that fades in above the ones on screen; the layers below
// go away when it is done. Quick moves neither flash nor dip to black.
let bgKey = "";
let bgTimer = 0;
const reducedMotion = window.matchMedia("(prefers-reduced-motion: reduce)");
function setBackdrop(rgb, art, kind, word) {
  const color = "rgb(" + roomColor(rgb, 0.19).join(",") + ")";
  const shade = roomColor(rgb, 0.05).join(",");
  const key = color + (art || "") + kind + (word || "");
  if (key === bgKey) return;
  bgKey = key;
  clearTimeout(bgTimer);
  // Running along the shelf: wait for the focus to rest, so blurred
  // layers do not pile up.
  if (bgEl.firstChild) bgTimer = setTimeout(showBackdrop, 120, color, shade, art, kind, word);
  else showBackdrop(color, shade, art, kind, word);
}

// kind: "wide" (made for the screen), "cover" (a small box scan, so it
// is blurred) or "plain" (color only).
function showBackdrop(color, shade, art, kind, word) {
  const layer = document.createElement("div");
  layer.className = "bg-layer " + kind;
  layer.style.setProperty("--shade", shade);
  if (word) {
    const el = document.createElement("span");
    el.className = "bg-word";
    el.textContent = word;
    layer.appendChild(el);
  }
  layer.style.backgroundColor = color;
  if (art) {
    const img = document.createElement("img");
    img.alt = "";
    img.src = art;
    layer.appendChild(img);
  }
  bgEl.appendChild(layer);
  const dropOlder = () => {
    while (layer.previousSibling) layer.previousSibling.remove();
  };
  if (reducedMotion.matches) {
    dropOlder();
  } else {
    layer.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 400, easing: "ease-out" })
      .onfinish = dropOlder;
  }
}

function setStatus(text) {
  statusEl.textContent = text;
}

// Full-screen state in place of the shelf (issue #5 part 2): token
// missing, server unreachable, 401, 503, empty library, first load.
// Always says what to do, and its one button does it.
function showNotice(title, text, label, action) {
  noticeTitleEl.textContent = title;
  noticeTextEl.textContent = text;
  noticeBtn.textContent = label || "";
  noticeBtn.hidden = !label;
  noticeAction = action || null;
  noticeEl.hidden = false;
  shelfEl.hidden = true;
  paintBackdrop();
}
function clearNotice() {
  noticeAction = null;
  noticeEl.hidden = true;
  shelfEl.hidden = false;
  paintBackdrop();
}
const openSettings = () => showScreen("settings");

function showTokenMissing() {
  showNotice(
    "Connect to your server",
    "The server window shows a one-time pairing code. Open Settings, type the " +
    "server URL and that code, then choose Pair with server.",
    "Open Settings",
    openSettings
  );
}

const EMPTY_LIBRARY_TEXT =
  "On the server PC, put an Xbox 360 game in one of these places " +
  "inside the library folder, then restart the server:\n" +
  "library\\xbox360\\MyGame.iso\n" +
  "library\\xbox360\\MyGame\\default.xex\n" +
  "library\\xbox360\\MyGame.data\\Data0000 (GOD package)";

function showLoadError(e) {
  const kind = e && typeof e === "object" ? e.kind : null;
  const message = e && typeof e === "object" && e.message ? String(e.message) : String(e);
  if (kind === "token_missing") {
    showTokenMissing();
  } else if (kind === "unauthorized") {
    showNotice("The server rejected the token", message, "Open Settings", openSettings);
  } else if (kind === "unreachable") {
    showNotice("Cannot reach the server", message.replace(/^Cannot reach the server at /i, "Tried "), "Try again", refreshGames);
  } else {
    showNotice("Could not load the library", message, "Try again", refreshGames);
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
    if (!cfg.hasToken) showTokenMissing();
  } catch (e) {
    showNotice("Could not read settings", String(e), "Open Settings", openSettings);
  }
}

// When each game was last started from this PC: { id: unix seconds }.
// Local only, like the profile. Storage may be off: then it is empty.
function readStore(key, fallback) {
  try { return JSON.parse(localStorage.getItem(key)) || fallback; } catch (e) { return fallback; }
}
function writeStore(key, value) {
  try { localStorage.setItem(key, JSON.stringify(value)); } catch (e) { /* not saved */ }
}
const lastPlayed = readStore("retro-hub.played", {});

function playedText(game) {
  const at = lastPlayed[game.id] || game.last_played_unix;
  if (!at) return "Never";
  const day = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const when = new Date(at * 1000);
  const days = Math.round((day(new Date()) - day(when)) / 86400000);
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  if (days < 30) return days + " days ago";
  return when.toLocaleDateString("en", { month: "short", year: "numeric" });
}

// Type size of a typeset cover, in design pixels: the longest word fits
// the 400-wide text area and the whole title fits its height.
function faceSize(title) {
  const longest = Math.max(1, ...title.split(/\s+/).map((w) => w.length));
  let size = Math.min(64, 250 / (longest * 0.64));
  while (size > 24 && Math.ceil((title.length * size * 0.64) / 225) * size * 1.04 > 250) size -= 2;
  return Math.max(24, Math.round(size));
}

function boxFace(game) {
  const face = document.createElement("div");
  face.className = "box-face";
  face.style.backgroundColor = tileColor(game);
  face.style.setProperty("--fs", faceSize(game.title));
  const system = document.createElement("span");
  system.className = "box-system";
  system.textContent = systemName(game.system_id);
  const title = document.createElement("span");
  title.className = "box-title";
  title.textContent = game.title;
  face.append(system, title);
  return face;
}

function renderGames(games) {
  const keepId = currentGames[focusedIndex] && currentGames[focusedIndex].id;
  // Like a console home: what was played last comes first, the rest
  // keeps the server's order. Sorted only here, never under the player.
  const playedAt = (game) => lastPlayed[game.id] || game.last_played_unix || 0;
  games = games.slice().sort((a, b) => playedAt(b) - playedAt(a));
  currentGames = games;
  gamesList.replaceChildren();
  games.forEach((game, idx) => {
    const box = document.createElement("li");
    box.className = "box";
    box.setAttribute("role", "option");
    box.setAttribute("aria-label", game.title);

    if (game.cover) {
      const img = document.createElement("img");
      img.alt = "";
      img.decoding = "async";
      img.addEventListener("load", () => {
        game._rgb = dominantRgb(img) || hexToRgb(tileColor(game));
        if (currentGames[focusedIndex] === game) paintBackdrop();
      });
      // The file failed to load: show the typeset cover instead.
      img.addEventListener("error", () => {
        game.cover = null;
        img.replaceWith(boxFace(game));
        if (currentGames[focusedIndex] === game) paintBackdrop();
      });
      img.src = game.cover;
      box.appendChild(img);
    } else {
      box.appendChild(boxFace(game));
    }

    if (game.art) new Image().src = game.art;

    const progress = document.createElement("div");
    progress.className = "box-progress";
    progress.appendChild(document.createElement("span"));
    box.appendChild(progress);

    box.addEventListener("click", () => {
      if (idx === focusedIndex) playCurrent();
      else selectGame(idx);
    });
    gamesList.appendChild(box);
  });
  // A refresh keeps the same game in focus, also when the list changed.
  const kept = games.findIndex((g) => g.id === keepId);
  selectGame(kept >= 0 ? kept : Math.max(0, focusedIndex));
}

function paintBackdrop() {
  const game = currentGames[focusedIndex];
  if (currentScreen !== "library" || !noticeEl.hidden || !game) {
    setBackdrop(hexToRgb(SETTINGS_COLOR), null, "plain");
  } else if (!game.cover) {
    setBackdrop(hexToRgb(tileColor(game)), game.art, game.art ? "wide" : "plain",
      game.art ? "" : systemName(game.system_id));
  } else if (game._rgb) {
    setBackdrop(game._rgb, game.art || game.cover, game.art ? "wide" : "cover");
  }
  // Cover still loading: keep the current color, its load event paints.
}

// Shelf geometry in design pixels: the focused box is 278 wide, the
// others 74% of that. The row only slides when the focus would leave
// the screen, and then keeps the next box in view.
const BOX = 278;
const SMALL = 0.74;
const STEP = BOX * SMALL + 22;
const ROW = 1728;
let rowScroll = 0;
function selectGame(index) {
  focusedIndex = RetroNav.clampIndex(index, currentGames.length);
  const count = currentGames.length;
  const left = focusedIndex * STEP;
  const peek = focusedIndex < count - 1 ? STEP : 0;
  rowScroll = Math.min(rowScroll, Math.max(0, left - STEP));
  rowScroll = Math.max(rowScroll, left + BOX + peek - ROW);
  rowScroll = Math.max(0, Math.min(rowScroll, (count - 1) * STEP + BOX - ROW));
  Array.from(gamesList.children).forEach((box, i) => {
    const x = i * STEP + (i > focusedIndex ? BOX * (1 - SMALL) : 0) - rowScroll;
    box.style.transform =
      "translateX(calc(" + x + " * var(--u))) scale(" + (i === focusedIndex ? 1 : SMALL) + ")";
    box.classList.toggle("focused", i === focusedIndex);
    box.classList.toggle("far", x < -900 || x > 2900);
    box.setAttribute("aria-selected", i === focusedIndex ? "true" : "false");
  });
  const game = currentGames[focusedIndex];
  detailTitle.textContent = game ? game.title : "";
  detailTitle.classList.toggle("long", !!game && game.title.length > 24);
  paintBackdrop();
  renderPlayState();
}

function factsOf(game) {
  const here = game.cached === true || game.id === startedId;
  const size = formatSize(game.size_bytes);
  return [
    ["System", systemName(game.system_id)],
    ["Genre", game.genre],
    ["Released", game.year],
    ["Developer", game.developer],
    ["Last played", playedText(game)],
    [here ? "On this PC" : game.cached === false ? "To download" : "Size", size],
  ].filter((fact) => fact[1]);
}

function renderFacts(game) {
  factsEl.replaceChildren(...(game ? factsOf(game) : []).map(([name, value]) => {
    const item = document.createElement("div");
    const dt = document.createElement("dt");
    const dd = document.createElement("dd");
    dt.textContent = name;
    dd.textContent = value;
    item.append(dt, dd);
    return item;
  }));
}

// Everything that depends on the running job, for the focused game and
// for the box that is downloading. Called on focus and on progress.
function renderPlayState() {
  const game = currentGames[focusedIndex];
  const mine = !!job && !!game && job.id === game.id;
  const failed = !job && !!playError && !!game && playError.id === game.id;
  detailText.textContent = failed ? playError.text : (game && game.description) || "";
  detailText.classList.toggle("error", failed);
  jobEl.hidden = !mine;
  factsEl.hidden = mine;
  if (mine) {
    jobText.textContent = job.text;
    jobFill.style.transform = "scaleX(" + job.pct / 100 + ")";
  } else {
    renderFacts(game);
  }
  Array.from(gamesList.children).forEach((box, i) => {
    const loading = !!job && currentGames[i].id === job.id;
    box.classList.toggle("loading", loading);
    if (loading) {
      box.querySelector(".box-progress span").style.transform = "scaleX(" + job.pct / 100 + ")";
    }
  });
}

// The library refreshes by itself when the player comes back to the
// app, so there is no Refresh button (Y and R still work). Quiet: no
// message, and a failure or an unchanged list leaves the shelf alone.
let lastList = "";
let lastRefresh = 0;
async function refreshQuietly() {
  if (playing || !hasToken || !currentGames.length || Date.now() - lastRefresh < 30000) return;
  lastRefresh = Date.now();
  try {
    const games = await invoke("list_games", { system: null });
    if (playing || !games.length || JSON.stringify(games) === lastList) return;
    lastList = JSON.stringify(games);
    renderGames(games);
  } catch (e) { /* the next refresh or Play reports it */ }
}

// Resolves true when the library loaded (also when it is empty).
async function refreshGames() {
  if (!requireTauri()) return false;
  if (!hasToken) {
    renderGames([]);
    showTokenMissing();
    return false;
  }
  if (currentGames.length) setStatus("Loading the library");
  else showNotice("Loading the library", "");
  try {
    const games = await invoke("list_games", { system: null });
    lastList = JSON.stringify(games);
    lastRefresh = Date.now();
    renderGames(games);
    if (games.length) clearNotice();
    else showNotice("No games yet", EMPTY_LIBRARY_TEXT, "Refresh", refreshGames);
    // Success needs no status line; the shelf is the proof.
    setStatus("");
    return true;
  } catch (e) {
    renderGames([]);
    showLoadError(e);
    setStatus("");
    return false;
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
  const library = name === "library";
  libraryScreen.hidden = !library;
  settingsScreen.hidden = name !== "settings";
  profileScreen.hidden = name !== "profile";
  profileBtn.hidden = !library;
  settingsBtn.hidden = !library;
  backBtn.hidden = library;
  setStatus("");
  if (library) {
    if (document.activeElement) document.activeElement.blur();
    selectGame(focusedIndex);
  } else {
    paintBackdrop();
    const first = (name === "settings" ? settingsScreen : profileScreen).querySelector("input");
    if (first) first.focus();
  }
}

// The icons above the shelf. While one has the focus the shelf keeps
// its place but loses its outline (CSS).
const topItems = [profileBtn, settingsBtn];
const topIndex = () => topItems.indexOf(document.activeElement);

// --- Profile: a name and a color, kept on this PC (no account) ---

const PROFILE_COLORS = ["#3f6fd1", "#8a55b5", "#1f8a78", "#c2682f", "#5a8f3e", "#b8436a"];
const profile = Object.assign({ name: "Player 1", color: 0 }, readStore("retro-hub.profile", {}));
const profileInput = document.getElementById("profile-input");
const profileColors = document.getElementById("profile-colors");
function renderProfile() {
  const name = profile.name || "Player 1";
  document.getElementById("profile-name").textContent = name;
  profileBtn.setAttribute("aria-label", "Profile: " + name);
  const color = PROFILE_COLORS[profile.color] || PROFILE_COLORS[0];
  document.querySelectorAll(".avatar").forEach((el) => { el.style.backgroundColor = color; });
  Array.from(profileColors.children).forEach((el, i) =>
    el.setAttribute("aria-pressed", i === profile.color ? "true" : "false"));
}
PROFILE_COLORS.forEach((color, i) => {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "swatch";
  btn.style.backgroundColor = color;
  btn.setAttribute("aria-label", "Color " + (i + 1));
  btn.addEventListener("click", () => {
    profile.color = i;
    writeStore("retro-hub.profile", profile);
    renderProfile();
  });
  profileColors.appendChild(btn);
});
profileInput.value = profile.name;
profileInput.addEventListener("input", () => {
  profile.name = profileInput.value.trim().slice(0, 16);
  writeStore("retro-hub.profile", profile);
  renderProfile();
});
renderProfile();

function settingsFocusables() {
  const screen = currentScreen === "profile" ? profileScreen : settingsScreen;
  return Array.from(screen.querySelectorAll("input, button")).filter(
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

// Up and down walk the fields; the color row is one stop, walked with
// left and right.
function movePanel(dir) {
  const at = document.activeElement;
  const swatches = Array.from(profileColors.children);
  const i = swatches.indexOf(at);
  if (dir === "left" || dir === "right") {
    if (i >= 0) swatches[RetroNav.clampIndex(i + (dir === "left" ? -1 : 1), swatches.length)].focus();
  } else if (currentScreen === "profile") {
    if (dir === "down") swatches[i >= 0 ? i : profile.color].focus();
    else profileInput.focus();
  } else {
    moveSettingsFocus(dir === "up" ? -1 : 1);
  }
}

function handleDirection(dir) {
  if (osk.open) {
    oskMove(dir);
    return;
  }
  if (currentScreen !== "library") {
    movePanel(dir);
    return;
  }
  const top = topIndex();
  if (top >= 0) {
    if (dir === "down") topItems[top].blur();
    else if (dir !== "up") topItems[RetroNav.clampIndex(top + (dir === "left" ? -1 : 1), topItems.length)].focus();
    return;
  }
  if (dir === "up") {
    topItems[0].focus();
    return;
  }
  if (dir === "down" || !noticeEl.hidden) return;
  selectGame(RetroNav.move(focusedIndex, dir, currentGames.length));
}

function activateFocused() {
  if (osk.open) {
    oskPressFocused();
    return;
  }
  if (currentScreen !== "library") {
    const el = document.activeElement;
    if (el && el.tagName === "INPUT") openOsk(el);
    else if (el && el.tagName === "BUTTON") el.click();
    else moveSettingsFocus(1);
    return;
  }
  if (topIndex() >= 0) document.activeElement.click();
  else playCurrent();
}

function goBack() {
  if (osk.open) {
    oskAction("back");
    return;
  }
  if (currentScreen !== "library") showScreen("library");
  else if (topIndex() >= 0) document.activeElement.blur();
}

function playCurrent() {
  if (!noticeEl.hidden) {
    if (noticeAction) noticeAction();
    return;
  }
  const game = currentGames[focusedIndex];
  if (game && !playing) play(game.id, game.title);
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
  if (currentScreen !== "library") {
    const sideways = event.key === "ArrowLeft" || event.key === "ArrowRight";
    if (event.key === "Escape") {
      event.preventDefault();
      goBack();
    } else if (event.key === "ArrowDown" || event.key === "ArrowUp" || (sideways && tag !== "INPUT")) {
      event.preventDefault();
      movePanel(event.key.slice(5).toLowerCase());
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
  } else if (event.key === "Escape") {
    goBack();
  } else if (event.key === "Tab") {
    event.preventDefault();
    showScreen("settings");
  } else if (event.key === "r" || event.key === "R") {
    if (!playing) refreshGames();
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
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, button)) {
      handleDirection(dir);
    }
  }
  if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 0)) {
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
    if (signed[dir] && !padAxisState[dir]) handleDirection(dir);
    padAxisState[dir] = signed[dir];
  }
}

function setJob(pct, text) {
  if (!job) return;
  job.pct = Math.max(0, Math.min(100, pct));
  job.text = text;
  renderPlayState();
}

async function play(gameId, title) {
  if (playing) return;
  playing = true;
  playError = null;
  job = { id: gameId, title, pct: 0, text: "Getting ready" };
  setStatus("");
  renderPlayState();
  try {
    const result = await invoke("play_game", { gameId });
    startedId = gameId;
    lastPlayed[gameId] = Math.floor(Date.now() / 1000);
    writeStore("retro-hub.played", lastPlayed);
    const game = currentGames.find((g) => g.id === gameId);
    if (game && game.cached === false) game.cached = true;
    const started = "Started " + result.title;
    setStatus(started);
    setTimeout(() => { if (statusEl.textContent === started) setStatus(""); }, 8000);
  } catch (e) {
    playError = { id: gameId, text: "Could not start: " + e };
    const focused = currentGames[focusedIndex];
    if (currentScreen !== "library" || !focused || focused.id !== gameId) {
      setStatus("Could not start " + title);
    }
  } finally {
    playing = false;
    job = null;
    renderPlayState();
  }
}

if (listen) {
  listen("xenia-progress", (event) => {
    const p = event.payload;
    const pct = p.totalBytes > 0 ? Math.round((100 * p.downloadedBytes) / p.totalBytes) : 0;
    const size = formatSize(p.downloadedBytes) + (p.totalBytes > 0 ? " of " + formatSize(p.totalBytes) : "");
    if (job) setJob(pct, "Downloading the Xenia emulator, " + size);
    else setStatus("Downloading the Xenia emulator, " + size);
  }).catch(() => {});

  listen("download-progress", (event) => {
    const p = event.payload;
    if (!job || p.gameId !== job.id || !(p.totalBytes > 0)) return;
    const pct = Math.round((100 * p.downloadedBytes) / p.totalBytes);
    setJob(pct, pct < 100
      ? "Downloading, " + formatSize(p.downloadedBytes) + " of " + formatSize(p.totalBytes)
      : "Checking the files");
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
    setStatus("Settings saved");
    // Nothing on the shelf yet: the new settings may be what it needed.
    if (!currentGames.length) {
      await refreshGames();
      setStatus("Settings saved");
    }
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
    const loaded = await refreshGames();
    setStatus(loaded ? "Paired. Your library is ready." : "Paired, but the library did not load.");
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

noticeBtn.addEventListener("click", playCurrent);
settingsBtn.addEventListener("click", openSettings);
profileBtn.addEventListener("click", () => showScreen("profile"));
backBtn.addEventListener("click", goBack);
window.addEventListener("focus", refreshQuietly);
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
