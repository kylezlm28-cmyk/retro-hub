"use strict";

// Thin view over the Rust commands (get_config / save_config /
// list_games / play_game). Everything dynamic is written with
// textContent. The token is write-only here: the backend never
// sends it back, and this page never puts it in a URL.

const invoke = window.__TAURI__?.core?.invoke;
const listen = window.__TAURI__?.event?.listen;

const gamesList = document.getElementById("games");
const gamesEmpty = document.getElementById("games-empty");
const statusEl = document.getElementById("status");
const progressEl = document.getElementById("progress");
const refreshBtn = document.getElementById("refresh");

let playing = false;

function setStatus(text) {
  statusEl.textContent = text;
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
    document.getElementById("server-url").value = cfg.serverUrl;
    document.getElementById("xenia-path").value = cfg.xeniaPath;
    document.getElementById("cache-limit").value = cfg.cacheLimitMb;
    document.getElementById("cache-dir").textContent =
      "Cache folder: " + cfg.cacheDir +
      (cfg.hasToken ? " (token saved)" : " (no token saved)");
  } catch (e) {
    setStatus("Could not read settings: " + e);
  }
}

async function refreshGames() {
  if (!requireTauri()) return;
  setStatus("Loading library from the server...");
  try {
    const games = await invoke("list_games", { system: null });
    gamesList.replaceChildren();
    gamesEmpty.hidden = games.length > 0;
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
    setStatus("Could not load the library: " + e);
  }
}

async function play(gameId, title, playBtn) {
  if (playing) return;
  playing = true;
  playBtn.disabled = true;
  progressEl.hidden = false;
  progressEl.value = 0;
  setStatus("Preparing " + title + "...");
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
    document.getElementById("cache-dir").textContent =
      "Cache folder: " + cfg.cacheDir + (cfg.hasToken ? " (token saved)" : " (no token saved)");
    setStatus("Settings saved.");
  } catch (e) {
    setStatus("Could not save settings: " + e);
  }
});

refreshBtn.addEventListener("click", refreshGames);
loadConfig();
