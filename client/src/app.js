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

const MOCK_GAMES = [
  { id: 1, title: "Halo 3", system_id: "xbox360", size_bytes: 7300000000, hash_state: "done" },
  { id: 2, title: "Gears of War 2", system_id: "xbox360", size_bytes: 6900000000, hash_state: "done" },
  { id: 3, title: "Forza Motorsport 3", system_id: "xbox360", size_bytes: 6500000000, hash_state: "deferred" },
  { id: 4, title: "Fable II", system_id: "xbox360", size_bytes: 5800000000, hash_state: "done" },
  { id: 5, title: "Ninja Gaiden II", system_id: "xbox360", size_bytes: 6200000000, hash_state: "deferred" },
  { id: 6, title: "Lost Odyssey", system_id: "xbox360", size_bytes: 11000000000, hash_state: "done" },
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
const progressEl = document.getElementById("progress");
const refreshBtn = document.getElementById("refresh");
const installXeniaBtn = document.getElementById("install-xenia");
const pairBtn = document.getElementById("pair");

let playing = false;
let hasToken = false;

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
    document.getElementById("cache-dir").textContent =
      "Cache folder: " + cfg.cacheDir +
      (cfg.hasToken ? " (token saved)" : " (no token saved)");
    if (!cfg.hasToken) {
      showState(TOKEN_MISSING_TEXT);
    }
  } catch (e) {
    setStatus("Could not read settings: " + e);
  }
}

async function refreshGames() {
  if (!requireTauri()) return;
  if (!hasToken) {
    gamesList.replaceChildren();
    gamesEmpty.hidden = false;
    gamesEmpty.textContent = "No games loaded yet.";
    showState(TOKEN_MISSING_TEXT);
    setStatus("Token not set: add it in Settings, save, then Refresh.");
    return;
  }
  clearState();
  setStatus("Loading library from the server...");
  try {
    const games = await invoke("list_games", { system: null });
    gamesList.replaceChildren();
    gamesEmpty.hidden = games.length > 0;
    if (games.length === 0) {
      gamesEmpty.textContent = "The server library is empty.";
      showState(EMPTY_LIBRARY_TEXT);
    }
    for (const game of games) {
      const row = document.createElement("li");

      const title = document.createElement("span");
      title.className = "title";
      title.textContent = game.title;
      row.appendChild(title);

      const meta = document.createElement("span");
      meta.className = "meta";
      // retro-hub-core serializes Game with snake_case field names.
      meta.textContent =
        game.system_id + " · " + formatSize(game.size_bytes) +
        (game.hash_state === "deferred" ? " · hash on first download" : "");
      row.appendChild(meta);

      const playBtn = document.createElement("button");
      playBtn.type = "button";
      playBtn.textContent = "Play";
      playBtn.disabled = playing;
      playBtn.addEventListener("click", () => play(game.id, game.title, playBtn));
      row.appendChild(playBtn);

      gamesList.appendChild(row);
    }
    setStatus(games.length + " game(s) loaded.");
  } catch (e) {
    const text = stateTextForError(e, "Could not load the library");
    showState(text);
    setStatus(text);
  }
}

async function play(gameId, title, playBtn) {
  if (playing) return;
  playing = true;
  playBtn.disabled = true;
  progressEl.hidden = false;
  progressEl.value = 0;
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
    playBtn.disabled = false;
    progressEl.hidden = true;
  }
}

if (listen) {
  listen("xenia-progress", (event) => {
    const p = event.payload;
    if (p.totalBytes > 0) {
      const pct = Math.round((100 * p.downloadedBytes) / p.totalBytes);
      setStatus(
        "Downloading Xenia Canary (automatic, checksum-verified) - " +
        pct + "% (" + formatSize(p.downloadedBytes) + " / " + formatSize(p.totalBytes) + ")"
      );
    } else {
      setStatus("Downloading Xenia Canary (" + formatSize(p.downloadedBytes) + ")...");
    }
  }).catch(() => {});

  listen("download-progress", (event) => {
    const p = event.payload;
    if (p.totalBytes > 0) {
      const pct = Math.round((100 * p.downloadedBytes) / p.totalBytes);
      progressEl.value = pct;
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
    document.getElementById("cache-dir").textContent =
      "Cache folder: " + cfg.cacheDir + (cfg.hasToken ? " (token saved)" : " (no token saved)");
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
    document.getElementById("cache-dir").textContent =
      "Cache folder: " + cfg.cacheDir + (cfg.hasToken ? " (token saved)" : " (no token saved)");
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

refreshBtn.addEventListener("click", refreshGames);
loadConfig();
