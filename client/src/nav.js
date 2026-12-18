"use strict";

// Pure navigation/visual helpers for the console-style library
// (issue #18). No DOM access here: app.js owns rendering and input
// events, this file only computes indices, tile art data, and
// gamepad edge detection, so it is unit-testable under Node
// (client/tests/nav.test.mjs) and in the browser as RetroNav.

(function (global) {
  // Translation helper: in the browser i18n.js loads first and all
  // user-facing copy comes from RetroI18n; under the Node unit tests
  // (which require nav.js alone) the English fallback keeps the pure
  // helpers deterministic.
  function tr(key, vars, fallback) {
    const i18n = (typeof RetroI18n !== "undefined" && RetroI18n)
      || (global && global.RetroI18n) || null;
    if (i18n && typeof i18n.t === "function") return i18n.t(key, vars || undefined);
    if (typeof fallback === "function") return fallback();
    return fallback !== undefined ? fallback : key;
  }

  function clampIndex(index, count) {
    if (count <= 0) return -1;
    return Math.max(0, Math.min(count - 1, index));
  }

  // Move a focus index along the single-row carousel (issue #18
  // redo). Left/right step by one and WRAP around both ends, like
  // a console carousel; up/down mirror left/right so either axis
  // on a stick or arrow cluster browses the same row.
  function move(index, dir, count) {
    if (count <= 0) return -1;
    const i = clampIndex(index < 0 ? 0 : index, count);
    switch (dir) {
      case "left":
      case "up":
        return (i - 1 + count) % count;
      case "right":
      case "down":
        return (i + 1) % count;
      default:
        return i;
    }
  }

  // Deterministic sober palette slot for a generated tile.
  function tileColorIndex(title, paletteSize) {
    let sum = 0;
    const text = String(title || "");
    for (let i = 0; i < text.length; i++) sum += text.charCodeAt(i);
    return paletteSize > 0 ? sum % paletteSize : 0;
  }

  // "Halo 3" -> "H3", "Gears of War 2" -> "GO", "" -> "?"
  function initials(title) {
    const words = String(title || "")
      .split(/\s+/)
      .filter((w) => /[A-Za-z0-9]/.test(w));
    if (words.length === 0) return "?";
    let out = words[0].charAt(0).toUpperCase();
    if (words.length > 1) out += words[1].charAt(0).toUpperCase();
    return out;
  }

  // Stick axis with hysteresis: engages past 0.5, releases below 0.35.
  function axisActive(value, wasActive) {
    const magnitude = Math.abs(value || 0);
    return wasActive ? magnitude > 0.35 : magnitude > 0.5;
  }

  // One gamepad button entry, normalized to a plain boolean.
  // Real Gamepad.buttons entries are GamepadButton objects
  // ({pressed, value, touched}) and are always truthy, so they
  // must be read via .pressed; booleans/numbers (stored previous
  // state, test fakes) are tolerated as-is.
  function buttonPressed(entry) {
    if (entry == null) return false;
    if (typeof entry === "object") {
      if ("pressed" in entry) return !!entry.pressed;
      if ("value" in entry) return entry.value > 0;
      return false;
    }
    if (typeof entry === "number") return entry > 0;
    return !!entry;
  }

  // Rising-edge detection for a gamepad button across polls.
  function edgePressed(prevButtons, buttons, index) {
    const now = buttonPressed(buttons && buttons[index]);
    const before = buttonPressed(prevButtons && prevButtons[index]);
    return now && !before;
  }

  // Group games by the system they belong to (issue #24): only
  // systems that actually have games appear. Systems named in
  // `order` come first in that order; unknown ids follow, sorted
  // by id. Games inside a system are newest-played first, using
  // the caller's playedAt(game) timestamp (seconds, 0 = never).
  function groupSystems(games, order, playedAt) {
    const played = typeof playedAt === "function" ? playedAt : (g) => g.last_played_unix || 0;
    const rank = (id) => {
      const i = (order || []).indexOf(id);
      return i >= 0 ? i : (order || []).length;
    };
    const groups = new Map();
    for (const game of games || []) {
      if (!groups.has(game.system_id)) groups.set(game.system_id, []);
      groups.get(game.system_id).push(game);
    }
    return Array.from(groups, ([id, list]) => ({
      id,
      games: list.slice().sort((a, b) => played(b) - played(a)),
    })).sort((a, b) => rank(a.id) - rank(b.id) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0));
  }

  // Index of the system whose newest game was played most recently
  // (0 when there are no systems or nothing was ever played).
  function lastPlayedSystemIndex(systems, playedAt) {
    const played = typeof playedAt === "function" ? playedAt : (g) => (g && g.last_played_unix) || 0;
    let best = 0;
    (systems || []).forEach((s, i) => {
      const bestGame = systems[best] && systems[best].games[0];
      if (s.games[0] && played(s.games[0]) > (bestGame ? played(bestGame) : 0)) best = i;
    });
    return best;
  }

  // Which system keeps the focus when the list refreshes (#29/#32),
  // DOM-free so app.js applies exactly what the tests cover: on the
  // picker the focused system (sysIndex) wins, even over a library
  // opened before; inside a library the open system wins. Returns
  // null when there is nothing to keep.
  function keptSystemId(state) {
    const { screen, systems, sysIndex, activeSystem } = state || {};
    if (screen === "systems") {
      const sys = (systems || [])[sysIndex];
      return sys ? sys.id : null;
    }
    return activeSystem || null;
  }

  // Entering a screen (#32 Low1): the picker owns no open library,
  // so landing there clears the opened system and its games,
  // whichever path got there (B/Esc, the top-bar Systems button, a
  // stale-library fallback). Other screens leave the state untouched.
  function clearedForScreen(state, name) {
    if (name !== "systems") return { ...state };
    return { ...state, activeSystem: null, currentGames: [] };
  }

  // Background music (issue #28): one CC0 track per system room,
  // shipped under client/src/audio/ (see audio/LICENSES.txt and
  // audio/manifest.json). A system with no entry stays silent — the
  // client never falls back to another console's music.
  const MUSIC_TRACKS = {
    nes: "audio/nes.ogg",
    snes: "audio/snes.ogg",
    gba: "audio/gba.ogg",
    n64: "audio/n64.ogg",
    gamecube: "audio/gamecube.ogg",
    ps1: "audio/ps1.ogg",
    ps2: "audio/ps2.ogg",
    xbox360: "audio/xbox360.ogg",
    // The client system id is "genesis" (app.js SYSTEM_INFO), even
    // though the shipped file kept the master's megadrive name.
    genesis: "audio/megadrive.ogg",
  };

  function musicTrackFor(systemId) {
    return MUSIC_TRACKS[systemId] || null;
  }

  // Music settings live in the profile store (issue #28): on by
  // default at a moderate level. Volume is a percentage; the
  // Settings row steps through MUSIC_VOLUME_STEPS.
  const MUSIC_VOLUME_STEPS = [0, 25, 50, 75, 100];
  const MUSIC_DEFAULT_VOLUME = 50;

  function normalizeMusicSettings(raw) {
    const src = raw && typeof raw === "object" ? raw : {};
    const musicOn = typeof src.musicOn === "boolean" ? src.musicOn : true;
    let musicVolume = Number(src.musicVolume);
    if (!Number.isFinite(musicVolume)) musicVolume = MUSIC_DEFAULT_VOLUME;
    musicVolume = Math.max(0, Math.min(100, Math.round(musicVolume)));
    return { musicOn, musicVolume };
  }

  // Next step up from `current`, wrapping past the top back to the
  // first step. Non-step values snap up to the following step.
  function nextVolumeStep(current) {
    const value = Number(current);
    for (const step of MUSIC_VOLUME_STEPS) {
      if (step > value) return step;
    }
    return MUSIC_VOLUME_STEPS[0];
  }

  // Interface sounds (issue #98): short synthesized clicks built
  // with Web Audio in app.js, no audio files. Each kind is a tiny
  // tone list (freq in Hz, delay/duration in ms, gain 0..1 kept
  // low); unknown kinds stay silent.
  const UI_SOUND_SPECS = {
    move: [{ freq: 660, delayMs: 0, durationMs: 45, gain: 0.06 }],
    confirm: [
      { freq: 523, delayMs: 0, durationMs: 45, gain: 0.07 },
      { freq: 784, delayMs: 55, durationMs: 60, gain: 0.07 },
    ],
    back: [
      { freq: 392, delayMs: 0, durationMs: 50, gain: 0.07 },
      { freq: 262, delayMs: 55, durationMs: 70, gain: 0.06 },
    ],
  };

  function uiSoundSpec(kind) {
    const spec = UI_SOUND_SPECS[kind];
    return spec ? spec.map((tone) => ({ ...tone })) : null;
  }

  // Interface-sound setting rides along with the profile like the
  // music settings: on by default unless the stored profile says
  // otherwise.
  function normalizeUiSoundSettings(raw) {
    const src = raw && typeof raw === "object" ? raw : {};
    const uiSoundsOn = typeof src.uiSoundsOn === "boolean" ? src.uiSoundsOn : true;
    return { uiSoundsOn };
  }

  // The gate app.js checks before creating any Web Audio node:
  // the setting must be on AND the user must have unlocked audio
  // with a first input, so nothing can sound before that input.
  function uiSoundAllowed(raw, unlocked) {
    return unlocked === true && normalizeUiSoundSettings(raw).uiSoundsOn;
  }

  // Local user picker (#79 slice 8): profiles are name+color
  // pairs kept on this PC only. Normalization drops anything
  // that is not a usable name (trimmed, capped like the profile
  // name) and keeps the color inside the caller's palette.
  function normalizeUsers(raw, colorCount) {
    const list = Array.isArray(raw) ? raw : [];
    const out = [];
    for (const entry of list) {
      if (!entry || typeof entry !== "object") continue;
      const name = String(entry.name || "").trim().slice(0, 16);
      if (!name) continue;
      let color = Math.trunc(Number(entry.color));
      if (!Number.isFinite(color) || color < 0) color = 0;
      if (colorCount > 0) color %= colorCount;
      out.push({ name, color });
    }
    return out;
  }

  function clampedUserIndex(index, count) {
    const value = Math.trunc(Number(index));
    if (!Number.isFinite(value) || count <= 0) return 0;
    return Math.max(0, Math.min(count - 1, value));
  }

  // Append one user; null when the name is empty or that exact
  // name+color pair already exists. Returns a new list.
  function withUserAdded(list, name, color, colorCount) {
    const users = normalizeUsers(list, colorCount);
    const added = normalizeUsers([{ name, color }], colorCount)[0];
    if (!added) return null;
    if (users.some((u) => u.name === added.name && u.color === added.color)) return null;
    return [...users, added];
  }

  // First-access pairing helpers (issue #158): pure so the form
  // rules, the XXXX-XXXX formatting and the status/url extraction
  // from pair_server messages are unit-tested without a DOM.
  //
  // Server address: trimmed, http(s) only, no whitespace, real host.
  // Mirrors config::normalize_server_url plus a URL parse so a bare
  // "http://" is rejected before it reaches the backend.
  function isValidServerUrl(raw) {
    const url = String(raw || "").trim();
    if (!url || /\s/.test(url)) return false;
    if (!/^https?:\/\//i.test(url)) return false;
    try {
      const parsed = new URL(url);
      return (parsed.protocol === "http:" || parsed.protocol === "https:") && !!parsed.hostname;
    } catch (e) {
      return false;
    }
  }

  // Pairing codes are 8 digits, shown as XXXX-XXXX on the server.
  // The field formats while typing: digits only, hyphen after the
  // fourth, never longer than 8 digits.
  function formatPairingCode(raw) {
    const digits = String(raw || "").replace(/\D/g, "").slice(0, 8);
    return digits.length > 4 ? digits.slice(0, 4) + "-" + digits.slice(4) : digits;
  }

  function pairingCodeDigits(raw) {
    return String(raw || "").replace(/\D/g, "");
  }

  function isPairingCodeComplete(raw) {
    const digits = pairingCodeDigits(raw);
    return digits.length === 8;
  }

  // HTTP status in a pair_server message ("... (404)." / "answered 500"),
  // so the server-error state can say which status came back.
  function pairingErrorStatus(err) {
    const text = err && typeof err === "object" ? String(err.message || "") : String(err || "");
    const match = text.match(/\((\d{3})\)/) || text.match(/answered\s+(\d{3})/i);
    return match ? match[1] : "";
  }

  // URL recovered from the Rust "Cannot reach the server at {url}."
  // message, for the friendly unreachable line.
  function pairingErrorUrl(err) {
    const text = err && typeof err === "object" ? String(err.message || "") : String(err || "");
    const match = text.match(/cannot reach the server at\s+(\S+?)[.?]?(?:\s|$)/i);
    return match ? match[1].replace(/[.,;]+$/, "") : "";
  }

  // Wording for the library states the user can act on in Settings
  // (not paired, pairing rejected, pairing unavailable). Returns
  // null for states app.js already phrases itself (unreachable,
  // generic load failures), so their messages pass through.
  function loadErrorCopy(kind) {
    switch (kind) {
      case "token_missing":
        return {
          title: tr("loadError.tokenMissing.title", null, "Connect to your server"),
          text: tr("loadError.copy.tokenMissing.text", null,
            "Not paired yet, pair with the server in Settings. " +
            "The server window shows a one-time pairing code."),
          action: "settings",
        };
      case "unauthorized":
        return {
          title: tr("loadError.unauthorized.title", null, "Pairing expired or invalid"),
          text: tr("loadError.copy.unauthorized.text", null,
            "Pairing expired or invalid, pair again with a new code in Settings."),
          action: "settings",
        };
      case "unavailable":
        return {
          title: tr("loadError.unavailable.title", null, "Pairing is disabled on this server"),
          text: tr("loadError.copy.unavailable.text", null,
            "Pairing is disabled on this server. " +
            "Use Advanced sign-in in Settings if the server owner gave you a sign-in value."),
          action: "settings",
        };
      default:
        return null;
    }
  }

  // Pairing failures (issue #158): pair_server currently rejects
  // with a message string, so classify it into the states the
  // first-access form shows (invalid input, unreachable, rejected
  // code, locked, pairing disabled, unexpected server reply).
  function pairErrorKind(message) {
    const text = String(message || "").toLowerCase();
    if (text.includes("server url must look like")) return "invalid_url";
    if (text.includes("pairing code must be 8 digits")) return "invalid_code";
    if (text.includes("too many wrong pairing codes") || text.includes("(429)")) return "rate_limited";
    if (text.includes("expired or invalid") || text.includes("(401)")) return "unauthorized";
    if (text.includes("pairing is disabled") || text.includes("(503)")) return "unavailable";
    if (text.includes("cannot reach the server")) return "unreachable";
    if (text.includes("cannot read pairing response") || text.includes("without a sign-in value")) return "bad_response";
    if (text.includes("not found") || text.includes("(404)")) return "not_found";
    return "server_error";
  }

  // Full-screen load-error copy for a paired (or failing) client
  // (issue #158): every state names its cause and offers Retry and
  // Settings; login/expired/unavailable prefer Settings because
  // re-pairing or the sign-in override lives there.
  function loadErrorScreen(kind, message) {
    const msg = typeof message === "string" ? message.trim() : "";
    const screen = (title, text, icon, primary) => ({
      kind: kind || "error",
      title,
      text,
      icon,
      actions: ["retry", "settings"],
      primary,
    });
    // Server errors from Rust arrive in English; the pt-BR copy keeps
    // only the technical bits (URL, HTTP status) and never leaks a
    // whole English sentence onto a Portuguese screen.
    const statusCode = (msg.match(/\b(\d{3})\b/) || [])[1];
    const url = pairingErrorUrl(msg);
    switch (kind) {
      case "token_missing":
        return {
          kind,
          title: tr("loadError.tokenMissing.title", null, "Not paired"),
          text: tr("loadError.tokenMissing.text", null,
            "Enter the server URL and pairing code from the server window to connect."),
          icon: "link",
          actions: ["settings"],
          primary: "settings",
        };
      case "unauthorized":
        return screen(
          tr("loadError.unauthorized.title", null, "Pairing expired or invalid"),
          tr("loadError.unauthorized.text", null,
            "The server rejected this PC's pairing. Open Settings > Server > Advanced, choose Re-pair this PC, then pair with a new code."),
          "lock",
          "settings",
        );
      case "unavailable":
        return screen(
          tr("loadError.unavailable.title", null, "Pairing is disabled on this server"),
          tr("loadError.unavailable.text", null,
            "Pairing is disabled on this server. Open Settings > Server > Advanced, choose Re-pair this PC or Disconnect this PC, then use advanced sign-in on the pairing screen if the server owner gave you a sign-in value."),
          "lock",
          "settings",
        );
      case "unreachable":
        return screen(
          tr("loadError.unreachable.title", null, "Cannot reach the server"),
          msg && url
            ? tr("loadError.unreachable.tried", { url }, () => msg.replace(/^Cannot reach the server at /i, "Tried "))
            : tr("loadError.unreachable.text", null,
              msg || "The server did not answer. Check that retro-hub-server is running and the server address in Settings."),
          "offline",
          "retry",
        );
      case "server_error":
        return screen(
          tr("loadError.server.title", null, "Server error"),
          tr("loadError.server.textCode", { code: statusCode ? " (" + statusCode + ")" : "" },
            msg || "The server answered with an error."),
          "alert",
          "retry",
        );
      case "bad_response":
        return screen(
          tr("loadError.badResponse.title", null, "Unexpected response from the server"),
          tr("loadError.badResponse.text", null,
            msg || "The server answered with data this app could not read."),
          "alert",
          "retry",
        );
      case "not_found":
        return screen(
          tr("loadError.notFound.title", null, "Server path not found"),
          tr("loadError.notFound.text", null,
            msg || "The server answered not found. Check the server address in Settings."),
          "alert",
          "settings",
        );
      case "config_error":
        return screen(
          tr("loadError.config.title", null, "Could not read settings"),
          tr("loadError.config.text", null, msg || "The app could not read its settings file."),
          "alert",
          "retry",
        );
      default:
        return screen(
          tr("loadError.generic.title", null, "Could not load the library"),
          tr("loadError.generic.text", null, msg || "The library could not be loaded."),
          "alert",
          "retry",
        );
    }
  }

  // Launch steps (issue #94, slice 7 of #79), as words on the
  // existing play_game progress events: Preparing covers emulator
  // and game downloads, Checking starts the moment the progress
  // text says it, Opening is any later progress after checking
  // finished (the backend emits nothing between verify and spawn
  // today, so the view closes from Checking straight to Started).
  const LAUNCH_STEPS = ["Preparing", "Checking the game files", "Opening the emulator"];

  function launchStepFor(job) {
    if (!job) return 0;
    const text = typeof job.text === "string" ? job.text : "";
    const checking = /^(Checking|Conferindo)/.test(text);
    if (/^(Opening|Abrindo)/.test(text)) return 2;
    if (job.seenChecking && !checking) return 2;
    if (checking) return 1;
    return 0;
  }

  // Full-screen state icon selection (issue #94): the notice
  // screen shows exactly one SVG per state kind. Unknown kinds
  // fall back to the generic alert, never to nothing.
  function noticeIconFor(kind) {
    switch (kind) {
      case "empty": return "folder";
      case "unreachable": return "offline";
      case "token_missing": return "link";
      case "unauthorized": return "lock";
      case "unavailable": return "lock";
      case "loading": return "clock";
      default: return "alert";
    }
  }

  // Launch-failure copy (issue #94): the plain reassurance first,
  // the backend's own error text second (only when there is one).
  // "The game did not start" covers download/verify failures too,
  // not only the final emulator spawn. "Library and saves" because a
  // failed download/install can leave a partial cached copy behind;
  // the library and the saves are untouched in every path (#94 QA).
  function launchFailureCopy(errorText) {
    const detail = typeof errorText === "string" ? errorText.trim() : "";
    return {
      message: tr("launch.failure", null, "The game did not start. Your library and saves are safe."),
      detail: detail && detail !== "Could not start: " ? detail : "",
    };
  }

  // A launch stopped on purpose by pause/cancel from the Downloads
  // screen or the launch view (issue #175): the Rust job state maps
  // to the plain message played back by play_game. These are not
  // launch failures, so the UI returns to the library with a status
  // line instead of the Try again / Back failure view.
  function downloadStopKind(errorText) {
    const text = typeof errorText === "string" ? errorText.trim() : "";
    if (text === "Download cancelled") return "cancelled";
    if (text === "Download paused") return "paused";
    if (text === "Download stopped") return "stopped";
    return null;
  }

  // Modal launch view (issue #94, QA): while #launch-view is visible
  // it sits over every screen, so Tab and the pad Menu/Start button
  // must not open Settings underneath it. While the steps run there
  // is nothing to focus, so Tab is ignored; on the failure view Tab
  // traps between its two buttons (Try again / Back). A hidden
  // launch view intercepts nothing (null: normal Tab/Menu handling).
  function launchTabAction(state) {
    if (!state || !state.launchVisible) return null;
    return state.failureOpen ? "trap" : "ignore";
  }

  // Whether the visible launch view blocks opening Settings/Profile
  // (keyboard Tab, pad Menu, or a still-focused top-bar button).
  function settingsBlockedByLaunch(launchVisible) {
    return !!launchVisible;
  }

  // Game image source the UI may actually render (issue #21): the
  // Rust shell inlines server cover/art bytes as data: URLs (blob:
  // is allowed by the CSP too), so only those schemes may reach an
  // <img>. Anything else (a server http URL, a bare server path, an
  // empty value) returns null and the caller hides the image and
  // shows the typeset fallback instead. Pure, so it is unit-testable
  // without a DOM.
  function displayImageSrc(src) {
    if (typeof src !== "string") return null;
    const value = src.trim();
    return /^(data|blob):/i.test(value) ? value : null;
  }

  // Element gain for a settings object: 0 when music is off or the
  // volume is 0, else the percentage as a 0..1 gain.
  function musicGain(raw) {
    const settings = normalizeMusicSettings(raw);
    return settings.musicOn ? settings.musicVolume / 100 : 0;
  }

  // Control hints (issue #81): which legend family the last
  // deliberate input used. A connected but idle controller never
  // overrides the keyboard or mouse; only deliberate pad input
  // (a pressed button or a stick past the deadzone, which app.js
  // reports as last="gamepad") switches to pad hints, and the
  // layout comes from the first connected pad. Unknown layouts
  // fall back to "generic" (the Xbox-style glyphs, which match
  // the button positions pollGamepad assumes), and with no pad
  // connected the fallback is "keyboard".
  function padLayout(pad) {
    if (!pad) return "generic";
    const id = String(pad.id || "").toLowerCase();
    // Xbox first: Bluetooth Xbox pads report ids like "Xbox Wireless
    // Controller", and Sony's DualShock reports a bare "Wireless
    // Controller" plus its vendor id (054c) — matching on the
    // ambiguous words alone swapped the two families (QA high).
    // Vendor ids are the reliable signal: 045e is Microsoft/Xbox,
    // 054c is Sony. Ambiguous names fall through to generic.
    if (/xbox|xinput|microsoft|045e/.test(id)) return "xbox";
    if (/playstation|dualsense|dualshock|sony|054c/.test(id)) return "playstation";
    return "generic";
  }

  function hintMode(input) {
    const state = input || {};
    const pads = (state.pads || []).filter((p) => p && p.connected !== false);
    if (state.last === "keyboard" || state.last === "mouse") return state.last;
    if (state.last === "gamepad") return pads.length ? padLayout(pads[0]) : "keyboard";
    return pads.length ? padLayout(pads[0]) : "keyboard";
  }

  // Letter index (issue #93, #79 slice 4): a sheet grid over
  // A-Z plus "#" for titles not starting with a letter. Shown
  // only at 8+ games in the open library; activating a letter
  // jumps to the first game with that initial. Pure helpers so
  // app.js applies exactly what the tests cover.
  const LETTER_KEYS = "ABCDEFGHIJKLMNOPQRSTUVWXYZ#".split("");
  const LETTER_MIN_GAMES = 8;

  function letterOfTitle(title) {
    const c = String(title || "").trim().charAt(0).toUpperCase();
    return /[A-Z]/.test(c) ? c : "#";
  }

  function letterIndexVisible(count) {
    return Number(count) >= LETTER_MIN_GAMES;
  }

  // Keys that have at least one game, in grid order. Letters
  // absent here are the dimmed, disabled ones in the sheet.
  function presentLetters(games) {
    const have = new Set((games || []).map((g) => letterOfTitle(g && g.title)));
    return LETTER_KEYS.filter((k) => have.has(k));
  }

  function firstIndexForLetter(games, letter) {
    return (games || []).findIndex((g) => letterOfTitle(g && g.title) === letter);
  }

  // Move a grid focus index (default 7 columns, as drawn),
  // wrapping around both axes and skipping disabled cells
  // (`enabled` is a boolean array indexed like the keys).
  // Left/right walk the flat key list and wrap end to end.
  // Up/down stay in the same column: they step row by row in that
  // column, skipping disabled cells and cells past the end of a
  // short last row, and wrap from the last row to the first (down)
  // or the first to the last (up). A flat +/-cols cycle is wrong
  // at row edges, where it lands one column over (#95 review).
  // Unknown directions and all-disabled grids stay put.
  function moveLetterGrid(index, dir, cols, enabled) {
    const list = Array.isArray(enabled) ? enabled : [];
    const count = list.length;
    if (count <= 0 || !(cols > 0)) return index;
    const i = clampIndex(index, count);
    if (dir === "left" || dir === "right") {
      const step = dir === "right" ? 1 : -1;
      let j = i;
      for (let n = 0; n < count; n++) {
        j = (((j + step) % count) + count) % count;
        if (list[j]) return j;
      }
      return index;
    }
    if (dir !== "up" && dir !== "down") return index;
    const row = Math.floor(i / cols);
    const col = i % cols;
    const rowCount = Math.ceil(count / cols);
    for (let n = 1; n <= rowCount; n++) {
      const r = dir === "down"
        ? (row + n) % rowCount
        : (((row - n) % rowCount) + rowCount) % rowCount;
      const j = r * cols + col;
      if (j < count && list[j]) return j;
    }
    return index;
  }

  // Downloads screen (issue #104): job states come from the Rust
  // registry (downloads.rs). These pure helpers decide what the
  // screen shows and what A (primary) / X (secondary) do per
  // state: A pauses a running download or resumes a stopped
  // one; X cancels a live one or clears a finished entry.
  // Cancel/clear never touch disk (Rust side enforces it too).
  const DOWNLOAD_STATE_LABELS = {
    waiting: "Waiting",
    downloading: "Downloading",
    paused: "Paused",
    cancelled: "Cancelled",
    done: "Done",
    failed: "Failed",
  };

  function downloadStateLabel(state) {
    if (!state || !Object.prototype.hasOwnProperty.call(DOWNLOAD_STATE_LABELS, state)) return null;
    return tr("download.state." + state, null, DOWNLOAD_STATE_LABELS[state]);
  }

  function downloadActionFor(state, kind) {
    if (kind === "primary") {
      if (state === "downloading") return "pause";
      if (state === "paused" || state === "cancelled" || state === "failed") return "resume";
      return null;
    }
    if (kind === "secondary") {
      if (state === "waiting" || state === "downloading" || state === "paused") return "cancel";
      if (state === "cancelled" || state === "done" || state === "failed") return "clear";
      return null;
    }
    return null;
  }

  // Downloads re-render throttle (issue #108): progress events
  // arrive per megabyte, so the screen re-renders at most once
  // per DOWNLOAD_REFRESH_MS (plus one trailing refresh, owned by
  // app.js). Pure in its timestamps so the tests pin the edge.
  const DOWNLOAD_REFRESH_MS = 250;

  function downloadRefreshDue(lastMs, nowMs) {
    if (typeof lastMs !== "number" || !Number.isFinite(lastMs) || lastMs <= 0) return true;
    if (typeof nowMs !== "number" || !Number.isFinite(nowMs)) return true;
    return Math.max(0, nowMs - lastMs) >= DOWNLOAD_REFRESH_MS;
  }

  // "2 downloading · 1 waiting" summary line; "" when nothing
  // is queued or active (finished entries do not count).
  function downloadSummary(jobs) {
    const counts = {};
    for (const job of jobs || []) counts[job.state] = (counts[job.state] || 0) + 1;
    const parts = [];
    for (const state of ["downloading", "waiting", "paused"]) {
      const n = counts[state];
      if (!n) continue;
      const fallback = () => n + " " + state;
      if (state === "paused") {
        parts.push(tr(n === 1 ? "downloads.summary.pausedOne" : "downloads.summary.paused", { n }, fallback));
      } else {
        parts.push(tr("downloads.summary." + state, { n }, fallback));
      }
    }
    return parts.join(" · ");
  }

  // Relative day words shared by "Last played" (app.js) and the
  // read-only saves list dates (issue #105): Today / Yesterday /
  // "N days ago" within a month, else "Mon YYYY". Pure in its
  // `nowMs` so the tests pin the boundaries without a clock.
  function relativeDayText(atUnix, nowMs) {
    const now = typeof nowMs === "number" && Number.isFinite(nowMs) ? nowMs : Date.now();
    const day = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate());
    const when = new Date(atUnix * 1000);
    const days = Math.round((day(new Date(now)) - day(when)) / 86400000);
    if (days <= 0) return tr("time.today", null, "Today");
    if (days === 1) return tr("time.yesterday", null, "Yesterday");
    if (days < 30) return tr("time.daysAgo", { n: days }, () => days + " days ago");
    const locale = (global && global.RetroI18n && global.RetroI18n.lang === "pt-BR") ? "pt-BR" : "en";
    return when.toLocaleDateString(locale, { month: "short", year: "numeric" });
  }

  // Save count wording for the options sheet row and the library
  // facts line (issue #105): singular at exactly 1, null when the
  // count is not known (unknown data stays absent, never "0").
  function saveCountText(count) {
    if (typeof count !== "number" || !Number.isFinite(count) || count < 0) return null;
    return count === 1 ? tr("saves.countOne", null, "1 save") : tr("saves.count", { n: count }, count + " saves");
  }

  // Vertical menu rows (the game options sheet, issue #105):
  // up/left step back, down/right step forward, clamped at both
  // ends like the cache dialog. Pure so the sheet focus is tested.
  function menuRowAfter(index, dir, count) {
    if (count <= 0) return -1;
    const delta = dir === "left" || dir === "up" ? -1 : 1;
    return clampIndex(clampIndex(index, count) + delta, count);
  }

  // Information rows for the options sheet (issue #105): only
  // fields the client already has, and a field with no data does
  // not appear. `opts` carries the app-computed display values
  // (system name, formatted size, where the game lives, last
  // played words, save count text); `game` carries the raw
  // optional fields. Pure, so the node tests pin every omission.
  function gameInformationRows(game, opts) {
    const g = game || {};
    const o = opts || {};
    // "Checked on server" only when the server actually stored a
    // hash for this game: hash_state done with no sha256 (hash
    // computed but not kept) must not claim a check (#105 QA).
    const hashText = g.hash_state === "done" && typeof g.sha256 === "string" && g.sha256.trim()
      ? tr("hash.checked", null, "Checked on server")
      : g.hash_state === "done" || g.hash_state === "deferred" ? tr("hash.notChecked", null, "Not checked yet") : null;
    const status = o.here === true
      ? tr("where.onDevice", null, "On this device")
      : o.here === false ? tr("where.onServer", null, "On the server") : null;
    return [
      [tr("fact.system", null, "System"), o.systemName],
      [tr("fact.size", null, "Size"), o.sizeText],
      [tr("fact.status", null, "Status"), status],
      [tr("fact.hash", null, "Hash"), hashText],
      [tr("fact.genre", null, "Genre"), g.genre],
      [tr("fact.released", null, "Released"), g.year],
      [tr("fact.developer", null, "Developer"), g.developer],
      [tr("fact.lastPlayed", null, "Last played"), o.lastPlayedText],
      [tr("fact.saves", null, "Saves"), o.savesText],
    ].filter((row) => row[1] !== null && row[1] !== undefined && row[1] !== "")
      .map(([label, value]) => [label, String(value)]);
  }

  const RetroNav = {
    relativeDayText,
    saveCountText,
    menuRowAfter,
    gameInformationRows,
    padLayout,
    hintMode,
    LETTER_KEYS,
    LETTER_MIN_GAMES,
    letterOfTitle,
    letterIndexVisible,
    presentLetters,
    firstIndexForLetter,
    moveLetterGrid,
    clampIndex,
    move,
    tileColorIndex,
    initials,
    axisActive,
    buttonPressed,
    edgePressed,
    groupSystems,
    lastPlayedSystemIndex,
    keptSystemId,
    clearedForScreen,
    MUSIC_TRACKS,
    musicTrackFor,
    MUSIC_VOLUME_STEPS,
    MUSIC_DEFAULT_VOLUME,
    normalizeMusicSettings,
    nextVolumeStep,
    musicGain,
    UI_SOUND_SPECS,
    uiSoundSpec,
    normalizeUiSoundSettings,
    uiSoundAllowed,
    normalizeUsers,
    clampedUserIndex,
    withUserAdded,
    loadErrorCopy,
    pairErrorKind,
    loadErrorScreen,
    isValidServerUrl,
    formatPairingCode,
    pairingCodeDigits,
    isPairingCodeComplete,
    pairingErrorStatus,
    pairingErrorUrl,
    LAUNCH_STEPS,
    launchStepFor,
    noticeIconFor,
    launchFailureCopy,
    downloadStopKind,
    launchTabAction,
    settingsBlockedByLaunch,
    displayImageSrc,
    DOWNLOAD_STATE_LABELS,
    downloadStateLabel,
    downloadActionFor,
    downloadSummary,
    DOWNLOAD_REFRESH_MS,
    downloadRefreshDue,
  };

  if (typeof module !== "undefined" && module.exports) {
    module.exports = RetroNav;
  }
  global.RetroNav = RetroNav;
})(typeof window !== "undefined" ? window : globalThis);
