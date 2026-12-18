"use strict";

// Thin view over the Rust commands (get_config / save_config /
// list_games / play_game). Everything dynamic is written with
// textContent. The sign-in secret is write-only here: the backend
// never sends it back, and this page never puts it in a URL.

// Invoke layer: real Tauri commands in the app; a self-contained
// mock when the same page runs in a plain browser (the preview
// build, issue #18 step 2). The mock never touches the network:
// get_config/list_games come from static fake data and play_game
// simulates xenia/download progress events locally.
const realInvoke = window.__TAURI__?.core?.invoke;
const realListen = window.__TAURI__?.event?.listen;
const isPreview = !realInvoke;

// `cover` is an optional field (relative image path). When it is
// absent the tile falls back to the title typeset on a color —
// the neutral slot. Real covers arrive from the server at runtime
// (scraper/sidecar metadata), never from files bundled here, so
// the preview mock games below intentionally carry no cover/art.
// `cached` is optional too: true/false when the backend knows whether
// the game is already on this PC. Absent = the line stays silent.
// `art` (wide picture), `genre`, `year`, `developer`, `description` and
// `last_played_unix` are optional as well: what is missing is not shown.
const MOCK_GAMES = [
  { id: 1, title: "Halo 3", system_id: "xbox360", size_bytes: 7300000000, hash_state: "done", cached: true,
    genre: "Shooter", year: 2007, developer: "Bungie", last_played_unix: Math.floor(Date.now() / 1000) - 172800,
    description: "Master Chief returns to Earth to stop the Covenant and end the war." },
  { id: 2, title: "Bayonetta", system_id: "xbox360", size_bytes: 6900000000, hash_state: "done", cached: true,
    genre: "Action", year: 2009, developer: "PlatinumGames", last_played_unix: Math.floor(Date.now() / 1000) - 18000,
    description: "A witch with guns on her heels fights angels to recover her lost memory." },
  { id: 3, title: "Portal 2", system_id: "xbox360", size_bytes: 6500000000, hash_state: "deferred", cached: false,
    genre: "Puzzle", year: 2011, developer: "Valve",
    description: "Bend space with a portal gun to escape the ruins of Aperture Science, alone or with a friend." },
  { id: 4, title: "Dead Rising", system_id: "xbox360", size_bytes: 5800000000, hash_state: "done", cached: false,
    genre: "Action", year: 2006, developer: "Capcom",
    description: "A photojournalist has 72 hours to survive a shopping mall full of zombies." },
  { id: 5, title: "Fable II", system_id: "xbox360", size_bytes: 6200000000, hash_state: "deferred", cached: false,
    genre: "Role-playing", year: 2008, developer: "Lionhead Studios",
    description: "Grow from a street child into the hero, or the villain, of Albion." },
  { id: 6, title: "Catherine", system_id: "xbox360", size_bytes: 7600000000, hash_state: "done", cached: false,
    genre: "Puzzle", year: 2011, developer: "Atlus",
    description: "Climb collapsing towers by night, and sort out your love life by day." },
  { id: 7, title: "Dead or Alive 5", system_id: "xbox360", size_bytes: 6800000000, hash_state: "done", cached: true,
    genre: "Fighting", year: 2012, developer: "Team Ninja", last_played_unix: Math.floor(Date.now() / 1000) - 777600,
    description: "Fast martial arts bouts in arenas that fall apart around the fighters." },
  { id: 8, title: "Final Fantasy XIII", system_id: "xbox360", size_bytes: 11000000000, hash_state: "done", cached: false,
    genre: "Role-playing", year: 2010, developer: "Square Enix",
    description: "Lightning and five strangers turn against the gods who marked them." },
];
// Preview-only download jobs (#104): one per state, so the
// Downloads screen can be designed and screenshotted without a
// server. The mock commands below mutate this list like the
// Rust registry does.
let mockDownloads = [
  { gameId: 3, title: "Portal 2", state: "paused", downloadedBytes: 2700000000, totalBytes: 6500000000, error: null },
  { gameId: 4, title: "Dead Rising", state: "downloading", downloadedBytes: 46500000, totalBytes: 5800000000, error: null },
  { gameId: 5, title: "Fable II", state: "waiting", downloadedBytes: 0, totalBytes: 6200000000, error: null },
  { gameId: 1, title: "Halo 3", state: "done", downloadedBytes: 7300000000, totalBytes: 7300000000, error: null },
  { gameId: 6, title: "Catherine", state: "failed", downloadedBytes: 1200000000, totalBytes: 7600000000, error: "download interrupted: connection closed" },
  { gameId: 2, title: "Bayonetta", state: "cancelled", downloadedBytes: 900000000, totalBytes: 6900000000, error: null },
];
// Preview only: more systems, to design the system picker. Facts are
// real; sizes and play dates are samples.
const ago = (days) => Math.floor(Date.now() / 1000) - days * 86400;
MOCK_GAMES.push(
  { id: 101, title: "Super Metroid", system_id: "snes", size_bytes: 3145728, hash_state: "done", cached: true,
    genre: "Action-adventure", year: 1994, developer: "Nintendo R&D1", last_played_unix: ago(3),
    description: "Samus Aran returns to planet Zebes to recover a stolen Metroid hatchling." },
  { id: 102, title: "Chrono Trigger", system_id: "snes", size_bytes: 4194304, hash_state: "done", cached: true,
    genre: "Role-playing", year: 1995, developer: "Square", last_played_unix: ago(9),
    description: "A teenage inventor and his friends travel through time to stop a world-ending threat." },
  { id: 103, title: "Super Mario World", system_id: "snes", size_bytes: 524288, hash_state: "done", cached: false,
    genre: "Platformer", year: 1990, developer: "Nintendo EAD",
    description: "Mario and Yoshi cross Dinosaur Land to rescue Princess Toadstool." },
  { id: 104, title: "The Legend of Zelda: A Link to the Past", system_id: "snes", size_bytes: 1048576, hash_state: "done", cached: false,
    genre: "Action-adventure", year: 1991, developer: "Nintendo EAD",
    description: "Link travels between two worlds to stop a sorcerer and save Hyrule." },
  { id: 105, title: "Donkey Kong Country", system_id: "snes", size_bytes: 4194304, hash_state: "done", cached: false,
    genre: "Platformer", year: 1994, developer: "Rare",
    description: "Donkey Kong and Diddy Kong chase the thieves who stole their banana hoard." },
  { id: 201, title: "Metroid Fusion", system_id: "gba", size_bytes: 8388608, hash_state: "done", cached: true,
    genre: "Action-adventure", year: 2002, developer: "Nintendo R&D1", last_played_unix: ago(1),
    description: "Samus is hunted aboard a research station by the parasite that took her suit." },
  { id: 202, title: "Advance Wars", system_id: "gba", size_bytes: 4194304, hash_state: "done", cached: false,
    genre: "Strategy", year: 2001, developer: "Intelligent Systems",
    description: "Command armies in turn-based battles across a grid of cities and roads." },
  { id: 203, title: "Golden Sun", system_id: "gba", size_bytes: 16777216, hash_state: "done", cached: false,
    genre: "Role-playing", year: 2001, developer: "Camelot",
    description: "Young adepts set out to stop a sealed power from being released." },
  { id: 204, title: "Pokémon Emerald", system_id: "gba", size_bytes: 16777216, hash_state: "done", cached: false,
    genre: "Role-playing", year: 2004, developer: "Game Freak",
    description: "Catch and train creatures across the Hoenn region." },
  { id: 301, title: "Tetris", system_id: "gb", size_bytes: 32768, hash_state: "done", cached: true,
    genre: "Puzzle", year: 1989, developer: "Nintendo R&D1",
    description: "Stack the falling blocks and clear lines on the little grey screen." },
  { id: 302, title: "Super Mario Land", system_id: "gb", size_bytes: 65536, hash_state: "done", cached: false,
    genre: "Platformer", year: 1989, developer: "Nintendo R&D1",
    description: "Mario's first handheld outing, through the Sarasaland Kingdom." },
  { id: 401, title: "Link's Awakening DX", system_id: "gbc", size_bytes: 524288, hash_state: "done", cached: true,
    genre: "Action-adventure", year: 1998, developer: "Nintendo EAD",
    description: "The color remake of the island adventure, with a bonus dungeon." },
  { id: 402, title: "Pokémon Gold", system_id: "gbc", size_bytes: 1048576, hash_state: "done", cached: false,
    genre: "Role-playing", year: 1999, developer: "Game Freak",
    description: "A new region, a new day-and-night cycle, in glorious color." },
);
const mockConfig = {
  serverUrl: "http://127.0.0.1:3000",
  xeniaPath: "",
  cacheDir: "C:\\Users\\Preview\\AppData\\Local\\Retro Hub\\cache\\games",
  cacheLimitMb: 20480,
  hasToken: true,
  audioAvailable: true,
};
// Preview-only pairing states (issue #158): ?unpaired opens on the
// first-access pairing screen; ?pairfail=401|429|503|404|500|unreachable|baddata|slow
// makes the mock pair_server fail with the same text Rust returns (slow keeps
// the loading state up for 6 s); ?listfail=unreachable|401|500|empty exercises
// the post-pair library screen. Nothing here runs inside the Tauri app.
const previewQuery = new URLSearchParams(location.search);
if (previewQuery.has("unpaired")) mockConfig.hasToken = false;
if (previewQuery.get("server")) mockConfig.serverUrl = previewQuery.get("server");
const previewPairFail = previewQuery.get("pairfail") || "";
const previewListFail = previewQuery.get("listfail") || "";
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
      if (args.token && previewPairFail === "401") {
        throw new Error("Pairing expired or invalid, pair again with a new code (401). Restart the server to print a new code, then try again.");
      }
      if (args.serverUrl) mockConfig.serverUrl = args.serverUrl;
      if (typeof args.xeniaPath === "string") mockConfig.xeniaPath = args.xeniaPath;
      if (typeof args.cacheLimitMb === "number") mockConfig.cacheLimitMb = args.cacheLimitMb;
      if (args.token) mockConfig.hasToken = true;
      return { ...mockConfig };
    case "list_games":
      if (previewListFail === "unreachable") {
        throw { kind: "unreachable", message: "Cannot reach the server at " + mockConfig.serverUrl + ". Is retro-hub-server running? For a first test on one PC use http://127.0.0.1:3000." };
      }
      if (previewListFail === "401") {
        throw { kind: "unauthorized", message: "Could not load the library: Pairing expired or invalid, pair again with a new code in Settings (401)." };
      }
      if (previewListFail === "500") {
        throw { kind: "server_error", message: "Could not load the library: server answered 500." };
      }
      if (previewListFail === "empty") return [];
      return MOCK_GAMES.map((g) => ({ ...g }));
    case "list_game_saves": {
      // Preview samples (issue #105): cached RetroArch games carry
      // two fake local saves. An uncached game has none, exactly
      // like the real command (no cached target, no saves; #108).
      const game = MOCK_GAMES.find((g) => g.id === args.gameId);
      if (!game || game.cached !== true
        || (game.system_id !== "snes" && game.system_id !== "gba"
          && game.system_id !== "gb" && game.system_id !== "gbc"
          && game.system_id !== "nds")) return [];
      const now = Math.floor(Date.now() / 1000);
      return [
        { name: game.title + ".srm", sizeBytes: 32768, mtimeUnix: now - 86400 },
        { name: game.title + ".state.auto", sizeBytes: 1048576, mtimeUnix: now - 172800 },
      ];
    }
    case "list_save_versions": {
      // Preview samples (issue #6 history slice): two kept
      // versions, one from this PC and one from another.
      const game = MOCK_GAMES.find((g) => g.id === args.gameId);
      if (!game) return [];
      const now = Math.floor(Date.now() / 1000);
      const stem = game.title + ".srm";
      return [
        { machineId: "preview-this-pc", version: 2, playedUnix: now - 86400, isThisPc: true,
          files: [{ name: stem, sizeBytes: 32768, sha256: "preview-new" }] },
        { machineId: "preview-other-pc", version: 1, playedUnix: now - 7 * 86400, isThisPc: false,
          files: [{ name: stem, sizeBytes: 16384, sha256: "preview-old" }] },
      ];
    }
    case "restore_save_version":
      return { uploaded: true, isLatest: true, backedUp: 1 };
    case "install_xenia":
      for (let p = 0; p <= 100; p += 25) {
        mockEmit("xenia-progress", { downloadedBytes: (4975811 * p) / 100, totalBytes: 4975811 });
        await sleep(120);
      }
      mockConfig.xeniaPath = "C:\\Preview\\emulators\\xenia-02d2cb5\\xenia_canary.exe";
      return { ...mockConfig };
    case "pair_server": {
      await sleep(previewPairFail === "slow" ? 6000 : 120);
      if (previewPairFail === "401") throw new Error("Pairing expired or invalid, pair again with a new code (401). Restart the server to print a new code, then try again.");
      if (previewPairFail === "429") throw new Error("Too many wrong pairing codes: the server locked pairing for a few minutes. Wait, then try the code printed by the server.");
      if (previewPairFail === "503") throw new Error("Pairing is disabled on this server (503). Use Advanced sign-in in Settings if the server owner gave you a sign-in value.");
      if (previewPairFail === "404") throw new Error("Pairing failed: not found on the server (404).");
      if (previewPairFail === "500") throw new Error("Pairing failed: server answered 500 Internal Server Error.");
      if (previewPairFail === "unreachable") throw new Error("Cannot reach the server at " + (args.serverUrl || mockConfig.serverUrl) + ". Is retro-hub-server running? For a first test on one PC use http://127.0.0.1:3000.");
      if (previewPairFail === "baddata") throw new Error("cannot read pairing response: expected value");
      if (args.serverUrl) mockConfig.serverUrl = args.serverUrl;
      mockConfig.hasToken = true;
      return { ...mockConfig };
    }
    case "unpair_server":
      mockConfig.hasToken = false;
      return { ...mockConfig };
    case "check_for_update":
      return { state: "current", currentVersion: "0.1.0", candidate: null, message: "You're on the latest version (0.1.0)" };
    case "download_update":
      for (let p = 0; p <= 100; p += 25) {
        mockEmit("update-progress", { downloadedBytes: (4998615 * p) / 100, totalBytes: 4998615 });
        await sleep(120);
      }
      return {
        tag: args.tag, version: "0.1.1-test", fileName: args.installerName,
        path: "C:\\Preview\\Temp\\retro-hub-update\\v0.1.1-test\\" + args.installerName,
        sizeBytes: 4998615, sha256: "preview",
      };
    case "show_update_file":
      return null;
    case "install_update":
      // Preview only: the real command starts the installer and
      // exits the app; the mock records nothing and stays open.
      return null;
    case "list_downloads":
      return mockDownloads.map((j) => ({ ...j }));
    case "pause_download": {
      const job = mockDownloads.find((j) => j.gameId === args.gameId);
      if (job) job.state = "paused";
      return job ? { ...job } : null;
    }
    case "resume_download": {
      const job = mockDownloads.find((j) => j.gameId === args.gameId);
      if (job) { job.state = "downloading"; job.error = null; }
      return job ? { ...job } : null;
    }
    case "cancel_download": {
      const job = mockDownloads.find((j) => j.gameId === args.gameId);
      if (job) job.state = "cancelled";
      return job ? { ...job } : null;
    }
    case "clear_download":
      mockDownloads = mockDownloads.filter((j) => j.gameId !== args.gameId);
      return null;
    case "remove_game_from_device": {
      const game = MOCK_GAMES.find((g) => g.id === args.gameId);
      if (game) game.cached = false;
      return null;
    }
    case "resolve_save_conflict":
      return null;
    case "play_game": {
      const game = MOCK_GAMES.find((g) => g.id === args.gameId) || MOCK_GAMES[0];
      if (game.system_id === "psp") {
        for (let p = 0; p <= 100; p += 25) {
          mockEmit("ppsspp-progress", { downloadedBytes: (27658759 * p) / 100, totalBytes: 27658759 });
          await sleep(120);
        }
      }
      if (["snes", "gba", "gb", "gbc", "nds"].includes(game.system_id)) {
        for (let p = 0; p <= 100; p += 50) {
          mockEmit("retroarch-progress", { downloadedBytes: (202509078 * p) / 100, totalBytes: 202509078, stage: "emulator" });
          await sleep(120);
        }
        mockEmit("retroarch-progress", { downloadedBytes: 229761684, totalBytes: 229761684, stage: "cores" });
        await sleep(120);
      }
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

// Motion duration multiplier (1 = real time; the design preview
// stretched this to review animations frame by frame).
const SLOW = 1;
const invoke = isPreview ? mockInvoke : realInvoke;
const listen = isPreview ? mockListen : realListen;

const gamesList = document.getElementById("games");
const statusEl = document.getElementById("status");
const bgEl = document.getElementById("bg");
const appEl = document.getElementById("app");
const systemsScreen = document.getElementById("screen-systems");
const systemsList = document.getElementById("systems");
const sysInfoEl = document.getElementById("sys-info");
const sysTitle = document.getElementById("sys-title");
const sysText = document.getElementById("sys-text");
const sysCount = document.getElementById("sys-count");
const sysGameCount = document.getElementById("sys-game-count");
const sysLocalCount = document.getElementById("sys-local-count");
const sysDots = document.getElementById("sys-dots");
let sysDotMarker = null;
const systemBtn = document.getElementById("system-btn");
const systemNameEl = document.getElementById("system-name");
const infoEl = document.getElementById("info");
const detailText = document.getElementById("detail-text");
const factsEl = document.getElementById("facts");
const detailWhereEl = document.getElementById("detail-where");
const detailWhereTextEl = document.getElementById("detail-where-text");
const detailWhereDeviceEl = document.getElementById("detail-where-device");
const detailWhereServerEl = document.getElementById("detail-where-server");
const jobEl = document.getElementById("job");
const jobText = document.getElementById("job-text");
const jobFill = document.querySelector("#job-bar span");
const noticeEl = document.getElementById("notice");
const noticeTitleEl = document.getElementById("notice-title");
const noticeTextEl = document.getElementById("notice-text");
const noticeBtn = document.getElementById("notice-btn");
const noticeSecondaryBtn = document.getElementById("notice-secondary");
const clockEl = document.getElementById("clock");
const profileBtn = document.getElementById("profile-btn");
const quickProfileEl = document.getElementById("quick-profile");
const quickProfileNameEl = document.getElementById("quick-profile-name");
const quickServerStatusEl = document.getElementById("quick-server-status");
const quickActions = [...quickProfileEl.querySelectorAll("[data-profile-action]")];
const serverStatusEl = document.getElementById("server-status");
const serverStatusLabelEl = document.getElementById("server-status-label");
const sysArrowsEl = document.getElementById("sys-arrows");
const backBtn = document.getElementById("back-btn");
const detailTitle = document.getElementById("detail-title");
const libraryActionEl = document.getElementById("library-action");
const letterSheetEl = document.getElementById("letter-sheet");
const letterGridEl = document.getElementById("letter-grid");
const letterSubEl = document.getElementById("letter-sub");
const legendLettersEl = document.getElementById("legend-letters");
const downloadsEl = document.getElementById("downloads-dialog");
const downloadsListEl = document.getElementById("downloads-list");
const downloadsSubEl = document.getElementById("downloads-sub");
const downloadsEmptyEl = document.getElementById("downloads-empty");
const downloadsErrorEl = document.getElementById("downloads-error");
const optionsSheetEl = document.getElementById("options-sheet");
const saveConflictEl = document.getElementById("save-conflict-dialog");
const saveConflictSubEl = document.getElementById("save-conflict-sub");
const conflictLocalMetaEl = document.getElementById("conflict-local-meta");
const conflictRemoteMetaEl = document.getElementById("conflict-remote-meta");
const conflictLatestMetaEl = document.getElementById("conflict-latest-meta");
const saveConflictRows = [...saveConflictEl.querySelectorAll("[data-choice]")];
const optionsMenuViewEl = document.getElementById("options-menu-view");
const optionsSavesViewEl = document.getElementById("options-saves-view");
const optionsInfoViewEl = document.getElementById("options-info-view");
const optionsTitleEl = document.getElementById("options-title");
const optionsSubEl = document.getElementById("options-sub");
const optPlayBtn = document.getElementById("opt-play");
const optPlayLabelEl = document.getElementById("opt-play-label");
const optPlayIconPlayEl = document.getElementById("opt-play-icon-play");
const optPlayIconDownEl = document.getElementById("opt-play-icon-down");
const optSavesBtn = document.getElementById("opt-saves");
const optSavesCountEl = document.getElementById("opt-saves-count");
const optInfoBtn = document.getElementById("opt-info");
const optRemoveBtn = document.getElementById("opt-remove");
const removeConfirmEl = document.getElementById("remove-confirm-dialog");
const removeConfirmSubEl = document.getElementById("remove-confirm-sub");
const removeKeepBtn = document.getElementById("remove-keep");
const removeConfirmBtn = document.getElementById("remove-confirm");
const savesSubEl = document.getElementById("saves-sub");
const savesListEl = document.getElementById("saves-list");
const savesEmptyEl = document.getElementById("saves-empty");
const savesVersionsTitleEl = document.getElementById("saves-versions-title");
const savesVersionsListEl = document.getElementById("saves-versions-list");
const savesVersionsEmptyEl = document.getElementById("saves-versions-empty");
const savesVersionsErrorEl = document.getElementById("saves-versions-error");
const savesVersionsNoteEl = document.getElementById("saves-versions-note");
const savesRestoreConfirmEl = document.getElementById("saves-restore-confirm");
const savesRestoreSubEl = document.getElementById("saves-restore-sub");
const savesRestoreCancelBtn = document.getElementById("saves-restore-cancel");
const savesRestoreBtn = document.getElementById("saves-restore-confirm-btn");
const savesBackBtn = document.getElementById("saves-back");
const infoSubEl = document.getElementById("info-sub");
const infoDescriptionEl = document.getElementById("info-description");
const infoRowsEl = document.getElementById("info-rows");
const infoBackBtn = document.getElementById("info-back");
const libraryScreen = document.getElementById("screen-library");
const settingsScreen = document.getElementById("screen-settings");
const installXeniaBtn = document.getElementById("install-xenia");
const pairingScreen = document.getElementById("screen-pairing");
const pairingForm = document.getElementById("pairing-form");
const pairingTitleEl = document.getElementById("pairing-title");
const pairingStepsEl = document.getElementById("pairing-steps");
const pairingCardTitleEl = document.getElementById("pairing-card-title");
const pairingUrlInput = document.getElementById("pairing-url");
const pairingCodeInput = document.getElementById("pairing-code");
const pairingManualInput = document.getElementById("pairing-manual");
const pairingCodeField = document.getElementById("pairing-code-field");
const pairingManualField = document.getElementById("pairing-manual-field");
const pairingErrorEl = document.getElementById("pairing-error");
const pairingErrorTextEl = document.getElementById("pairing-error-text");
const pairingErrorDetailEl = document.getElementById("pairing-error-detail");
const pairingErrorAction = document.getElementById("pairing-error-action");
const pairingSubmit = document.getElementById("pairing-submit");
const pairingSubmitLabelEl = document.getElementById("pairing-submit-label");
const pairingModeToggleEl = document.getElementById("pairing-mode-toggle");
const pairingBackLegendEl = document.getElementById("pairing-back-legend");
const rePairConfirmEl = document.getElementById("re-pair-confirm-dialog");
const rePairTitleEl = document.getElementById("re-pair-title");
const rePairBodyEl = document.getElementById("re-pair-body");
const rePairCancelBtn = document.getElementById("re-pair-cancel");
const rePairConfirmBtn = document.getElementById("re-pair-confirm");
const rePairConfirmLabelEl = document.getElementById("re-pair-confirm-label");
const updateCurrentEl = document.getElementById("update-current-version");
const updateStateEl = document.getElementById("update-state");
const updateNotesEl = document.getElementById("update-notes");
const updateProgressEl = document.getElementById("update-progress");
const updateDetailEl = document.getElementById("update-detail");
const updateCheckBtn = document.getElementById("update-check");
const updateDownloadBtn = document.getElementById("update-download");
const updateShowBtn = document.getElementById("update-show");
const updateInstallBtn = document.getElementById("update-install");
const installConfirmEl = document.getElementById("update-install-dialog");
const installConfirmSubEl = document.getElementById("update-install-sub");
const installLaterBtn = document.getElementById("update-install-later");
const installNowBtn = document.getElementById("update-install-confirm");
const updateBtn = document.getElementById("update-btn");
// Last available update candidate + verified download (issue #35).
// Slice 2: the installer runs only from the explicit Install-now
// confirm below, never automatically.
let updateCandidate = null;
let downloadedUpdate = null;
let installConfirmOpen = false;
let installConfirmBusy = false;
let updateDownloadInFlight = false;
let lastUpdateProgress = null;
let lastUpdateStatus = null;
const noticeIconEl = document.getElementById("notice-icon");
const launchViewEl = document.getElementById("launch-view");
const launchCoverEl = document.getElementById("launch-cover");
const launchCoverImgEl = document.getElementById("launch-cover-img");
const launchCoverSystemEl = document.getElementById("launch-cover-system");
const launchCoverNameEl = document.getElementById("launch-cover-name");
const launchTitleEl = document.getElementById("launch-title");
const launchSystemEl = document.getElementById("launch-system");
const launchStepsEl = document.getElementById("launch-steps");
const launchDetailEl = document.getElementById("launch-detail");
const launchProgressRowEl = document.getElementById("launch-progress-row");
const launchProgressEl = document.getElementById("launch-progress");
const launchProgressPctEl = document.getElementById("launch-progress-pct");
const launchCancelBtn = document.getElementById("launch-cancel");
const launchFailEl = document.getElementById("launch-fail");
const launchFailTextEl = document.getElementById("launch-fail-text");
const launchFailDetailEl = document.getElementById("launch-fail-detail");
const launchRetryBtn = document.getElementById("launch-retry");
const launchBackBtn = document.getElementById("launch-back");
const launchLegendEl = document.getElementById("launch-legend");
const launchLegendRetryEl = document.getElementById("launch-legend-retry");
const launchLegendBackEl = document.getElementById("launch-legend-back");
const launchLegendDownloadsEl = document.getElementById("launch-legend-downloads");
const launchLegendCancelEl = document.getElementById("launch-legend-cancel");

let playing = false;
// The game being prepared: { id, title, pct, text, hasProgress,
// cancellable }. Progress belongs to it, not to whatever box has
// the focus. null when idle.
let job = null;
let launchCancelBusy = false;
// Last play failure, shown under that game's title: { id, text }.
let playError = null;
// The game this session last started: certainly on this PC, even when
// the backend does not report `cached`.
let startedId = null;
// What the notice button (and A / Enter) does while a notice is up.
let noticeAction = null;
let paired = false;
// True after the server answered with an empty (but reachable)
// library: the normal home screen stays, with only the inline hint.
let emptyLibrary = false;
let currentGames = [];
let focusedIndex = -1;
// "systems" (first screen), "library", "settings" or "profile".
let currentScreen = "systems";
// Where Settings / Profile return to.
let panelFrom = "systems";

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

// --- Motion (design round R1). Transform and opacity only; nothing here
// changes layout. Under reduced motion every helper does nothing, so
// each change is instant. Values are in MOTION.md.
const EASE_OUT = "cubic-bezier(0.2, 0.7, 0.2, 1)";
const EASE_IN = "cubic-bezier(0.4, 0, 1, 1)";
function motion(el, frames, ms, easing, extra) {
  if (!el || reducedMotion.matches) return null;
  return el.animate(frames, Object.assign({ duration: ms * SLOW, easing }, extra));
}
// New content arrives: fades in while rising `dy` px into place.
function rise(el, dy, ms, delay) {
  return motion(el, [
    { opacity: 0, translate: "0 " + dy + "px" },
    { opacity: 1, translate: "0 0" },
  ], ms, EASE_OUT, { delay: (delay || 0) * SLOW, fill: "backwards" });
}
// The info block changed (another game or system): text arrives, not jumps.
function swapIn(el) {
  if (el._swap) el._swap.cancel();
  el._swap = rise(el, 10, 240);
}
// Boxes or tiles of a screen that just opened, one after another.
function stagger(list, dy) {
  Array.from(list.children).filter((el) => !el.classList.contains("far")).slice(0, 7)
    .forEach((el, i) => rise(el, dy, 320, 50 + i * 35));
}
function showTop(el, visible) {
  const appearing = visible && el.hidden;
  el.hidden = !visible;
  if (appearing) motion(el, [{ opacity: 0 }, { opacity: 1 }], 160, EASE_OUT);
}

// --- Systems: what the first screen lists. Static facts about each
// system (name, maker, year, cover shape, tile color) live here; the
// server only says which systems have games. A system the table does
// not know still works: its id is the name.
const SYSTEM_INFO = {
  xbox360: { name: "Xbox 360", maker: "Microsoft", year: 2005, aspect: 0.815, color: "#4b7a38", trim: true },
  snes: { name: "Super Nintendo", maker: "Nintendo", year: 1990, aspect: 1.43, color: "#7b4a9e" },
  gba: { name: "Game Boy Advance", maker: "Nintendo", year: 2001, aspect: 1.0, color: "#3b5fa8" },
  gb: { name: "Game Boy", maker: "Nintendo", year: 1989, aspect: 1.11, color: "#6d7c5f" },
  gbc: { name: "Game Boy Color", maker: "Nintendo", year: 1998, aspect: 1.11, color: "#a87f2d" },
  nds: { name: "Nintendo DS", maker: "Nintendo", year: 2004, aspect: 0.85, color: "#8f4a3d" },
  psp: { name: "PlayStation Portable", maker: "Sony", year: 2004, aspect: 0.75, color: "#2f6f9f" },
  ps1: { name: "PlayStation", maker: "Sony", year: 1994, aspect: 1.0, color: "#a85d34" },
  ps2: { name: "PlayStation 2", maker: "Sony", year: 2000, aspect: 0.72, color: "#2e5f8f" },
  n64: { name: "Nintendo 64", maker: "Nintendo", year: 1996, aspect: 1.43, color: "#1f7a6c" },
  genesis: { name: "Mega Drive", maker: "Sega", year: 1988, aspect: 0.72, color: "#9c3a58" },
  nes: { name: "Nintendo Entertainment System", maker: "Nintendo", year: 1983, aspect: 0.8, color: "#8a7a2c" },
  gamecube: { name: "GameCube", maker: "Nintendo", year: 2001, aspect: 0.8, color: "#5e4d9e" },
};
function sysInfo(id) {
  return SYSTEM_INFO[id] || { name: id, maker: "", year: null, aspect: 0.815, color: "#3b5fa8" };
}
const STAGE_ROOMS = {
  xbox360: ["#10301a", "#4f8f46"],
  snes: ["#3a3236", "#9a8d92"],
  gba: ["#140d3c", "#7388dc"],
  gb: ["#20261c", "#8a9a7b"],
  gbc: ["#2b2110", "#c9a94f"],
  nds: ["#2b1a16", "#b07a63"],
  psp: ["#17263a", "#7fb2d9"],
  ps1: ["#3a1d12", "#a85a36"],
  ps2: ["#1d5199", "#aad0fb"],
  n64: ["#0f3333", "#3a9088"],
  genesis: ["#5a1a2e", "#ffc2d2"],
  nes: ["#3a2c0a", "#9a7a2c"],
  gamecube: ["#2e1240", "#b48ad4"],
};
function setBackdrop(rgb, art, kind, word, stageLight) {
  // No art (v3 darkened fallback, #138): a neutral dark room at
  // 5% lightness, never the saturated tile colour wash. Real
  // art kinds keep their brighter treatment.
  const color = "rgb(" + (kind === "menu" ? rgb : roomColor(rgb, kind === "plain" || kind === "stage" ? 0.05 : 0.19)).join(",") + ")";
  const shade = roomColor(rgb, 0.05).join(",");
  const key = color + (art || "") + kind + (word || "") + (stageLight || "");
  if (key === bgKey) return;
  bgKey = key;
  clearTimeout(bgTimer);
  // Running along the shelf: wait for the focus to rest, so blurred
  // layers do not pile up.
  if (bgEl.firstChild && !reducedMotion.matches) bgTimer = setTimeout(showBackdrop, 120, color, shade, art, kind, word, stageLight);
  else showBackdrop(color, shade, art, kind, word, stageLight);
}

// kind: "wide" (made for the screen), "cover" (a small box scan, so it
// is blurred) or "plain" (color only).
function showBackdrop(color, shade, art, kind, word, stageLight) {
  const layer = document.createElement("div");
  layer.className = "bg-layer " + kind;
  layer.style.setProperty("--shade", shade);
  if (stageLight) layer.style.setProperty("--stage-light", stageLight);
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
    layer.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 400 * SLOW, easing: "ease-out" })
      .onfinish = dropOlder;
  }
}

function setStatus(text) {
  if (currentScreen === "settings") {
    statusEl.textContent = "";
    if (text) menuFeedback(text);
    return;
  }
  statusEl.textContent = text;
  if (text) motion(statusEl, [{ opacity: 0, translate: "0 -6px" }, { opacity: 1, translate: "0 0" }], 200, EASE_OUT);
}

// Full-screen state in place of the shelf (issue #94): empty
// library, offline, denied, error, unpaired, first load. Each
// state shows its SVG icon (issue #94) and says what to do; its
// one button does it.
function setNoticeIcon(kind) {
  const wanted = RetroNav.noticeIconFor(kind);
  noticeIconEl.querySelectorAll("[data-notice-icon]").forEach((svg) => {
    // Attribute, not the property: an SVG element's hidden
    // property does not reflect, and the [hidden] CSS rule
    // matches the attribute only.
    svg.toggleAttribute("hidden", svg.dataset.noticeIcon !== wanted);
  });
}
let noticeRepaint = null;
function showNotice(title, text, label, action, iconKind, secondaryLabel = "", secondaryAction = null, repaint = null) {
  noticeRepaint = repaint || null;
  setNoticeIcon(iconKind);
  noticeTitleEl.textContent = title;
  noticeTextEl.textContent = text;
  noticeBtn.textContent = label || "";
  noticeBtn.hidden = !label;
  noticeAction = action || null;
  noticeSecondaryBtn.textContent = secondaryLabel || "";
  noticeSecondaryBtn.hidden = !secondaryLabel;
  noticeSecondaryAction = secondaryAction || null;
  noticeActive = true;
  syncNotice();
  // Issue #102 Low 1: notice screens used to leave focus on
  // body, so Tab fell through to the Settings shortcut. Land
  // focus on the primary notice button when one is showing.
  if (!noticeEl.hidden && !noticeBtn.hidden) noticeBtn.focus();
}
let noticeSecondaryAction = null;
function clearNotice() {
  const was = noticeActive;
  noticeAction = null;
  noticeSecondaryAction = null;
  noticeSecondaryBtn.hidden = true;
  noticeActive = false;
  syncNotice();
  // First entry: the home screen arrives instead of popping in.
  if (was && (currentScreen === "systems" || currentScreen === "library")) enterAnimation(currentScreen);
}
let noticeActive = false;
function syncNotice() {
  const home = currentScreen === "systems" || currentScreen === "library";
  noticeEl.hidden = !(noticeActive && home);
  appEl.classList.toggle("has-notice", noticeActive && home);
  paintBackdrop();
}
const openSettings = () => openMenu("settings");

function showNotPaired() {
  // Unpaired is a state of its own, never a notice pointing at Settings:
  // the first-access pairing screen is where pairing happens now (#158).
  paired = false;
  setServerState("notPaired");
  openPairing("first");
}

// Empty-library flag (issue #94): an empty answer now shows the
// full-screen empty notice (see refreshGames); the flag still
// records that state for the A/refresh paths.
function setEmptyLibrary(empty) {
  emptyLibrary = empty;
}

function showLoadError(e) {
  const kind = e && typeof e === "object" ? e.kind : null;
  const message = e && typeof e === "object" && e.message ? String(e.message) : String(e);
  // A missing pairing is not a library error: show the pairing screen.
  if (kind === "token_missing") { showNotPaired(); return; }
  const tr = (key, fallback) => (typeof t === "function" ? t(key) : fallback);
  const paint = () => {
    const screen = RetroNav.loadErrorScreen(kind, message);
    const retry = kind === "config_error" ? retryStartupLoad : refreshGames;
    const primaryRetry = screen.primary === "retry";
    const retryLabel = tr("common.retry", "Retry");
    const settingsLabel = tr("common.openSettings", "Open Settings");
    showNotice(
      screen.title,
      screen.text,
      primaryRetry ? retryLabel : settingsLabel,
      primaryRetry ? retry : openSettings,
      kind || "error",
      primaryRetry ? settingsLabel : retryLabel,
      primaryRetry ? openSettings : retry,
      paint,
    );
  };
  paint();
}

// Retry after a config read failure: reload settings and, when paired,
// load the library right away; otherwise show the first-access screen.
async function retryStartupLoad() {
  const ok = await loadConfig();
  if (ok && paired) return refreshGames();
  return ok;
}


// --- First-access pairing (issue #158) ---
// The unpaired client opens on #screen-pairing. Pairing lives only
// here: Settings shows the paired server and hides re-pair behind
// Advanced + a confirmation. View: "first" (unpaired, no back) or
// "repair" (opened from Settings; B returns there). Method: "code"
// (server URL + XXXX-XXXX code) or "manual" (advanced sign-in value
// for servers where pairing is turned off).
let pairingView = "first";
let pairingMethod = "code";
let pairingBusy = false;
let pairingErrorKey = "";
let pairingErrorVars = null;
let pairingErrorDetail = "";
let pairingErrorActionKey = "";
let pairingErrorActionKind = "";
let rePairConfirmOpen = false;
let rePairReturnFocus = null;
let serverAction = "repair"; // "repair" | "disconnect"
let serverActionBusy = false;

function t(key, vars) {
  return window.RetroI18n ? RetroI18n.t(key, vars || undefined) : key;
}

function pairingFocusable() {
  return [...pairingForm.querySelectorAll("input, button")]
    .filter((el) => !el.hidden && !el.closest("[hidden]") && !el.disabled);
}

function paintPairingError() {
  if (!pairingErrorKey) {
    pairingErrorEl.hidden = true;
    pairingErrorTextEl.textContent = "";
    pairingErrorDetailEl.hidden = true;
    pairingErrorDetailEl.textContent = "";
    pairingErrorAction.hidden = true;
    pairingErrorAction.textContent = "";
    if (pairingModeToggleEl) pairingModeToggleEl.hidden = false;
    return;
  }
  pairingErrorTextEl.textContent = t(pairingErrorKey, pairingErrorVars);
  pairingErrorDetailEl.textContent = pairingErrorDetail;
  pairingErrorDetailEl.hidden = !pairingErrorDetail;
  pairingErrorAction.textContent = pairingErrorActionKey ? t(pairingErrorActionKey) : "";
  pairingErrorAction.hidden = !pairingErrorActionKey;
  // When the error carries its own next step (503 -> use advanced
  // sign-in), that pill replaces the quiet bottom toggle until the
  // error clears, so there is one target instead of two.
  if (pairingModeToggleEl) pairingModeToggleEl.hidden = !!pairingErrorActionKey;
  pairingErrorEl.hidden = false;
}

function clearPairingError() {
  pairingErrorKey = "";
  pairingErrorVars = null;
  pairingErrorDetail = "";
  pairingErrorActionKey = "";
  pairingErrorActionKind = "";
  paintPairingError();
  [pairingUrlInput, pairingCodeInput, pairingManualInput].forEach((el) => el.removeAttribute("aria-invalid"));
}

function showPairingError(key, opts = {}) {
  pairingErrorKey = key;
  pairingErrorVars = opts.vars || null;
  pairingErrorDetail = opts.detail || "";
  pairingErrorActionKey = opts.actionKey || "";
  pairingErrorActionKind = opts.actionKind || "";
  paintPairingError();
}

// Dynamic pairing copy (card title, submit label, mode toggle, error
// line, repair-only Back legend). Called on open, on view/method/busy
// changes and whenever the language is (re)applied.
function paintPairingCopy() {
  const manual = pairingMethod === "manual";
  // Manual sign-in mode has its own heading and steps (no pairing code
  // is involved there); the code view keeps the pairing copy including
  // the repair card title.
  if (pairingTitleEl) pairingTitleEl.textContent = t(manual ? "pairing.manual.title" : "pairing.title");
  if (pairingStepsEl) {
    [...pairingStepsEl.querySelectorAll("li > span")].forEach((span, i) => {
      span.textContent = t((manual ? "pairing.manual.step" : "pairing.step") + (i + 1));
    });
  }
  pairingCardTitleEl.textContent = t(manual
    ? "pairing.manual.card"
    : pairingView === "repair" ? "pairing.card.repair" : "pairing.card");
  pairingSubmitLabelEl.textContent = pairingBusy
    ? t(manual ? "pairing.manual.busy" : "pairing.submit.busy")
    : t(manual ? "pairing.manual.submit" : "pairing.submit");
  pairingModeToggleEl.textContent = t(manual ? "pairing.manual.back" : "pairing.manual.toggle");
  pairingBackLegendEl.hidden = pairingView !== "repair";
  paintPairingError();
}

function applyPairingText() {
  if (window.RetroI18n) RetroI18n.apply(pairingScreen);
  paintPairingCopy();
}

function setPairingMethod(method, focus = true) {
  pairingMethod = method === "manual" ? "manual" : "code";
  pairingCodeField.hidden = pairingMethod !== "code";
  pairingManualField.hidden = pairingMethod !== "manual";
  clearPairingError();
  paintPairingCopy();
  if (focus) (pairingMethod === "manual" ? pairingManualInput : pairingCodeInput).focus();
}

function setPairingBusy(on) {
  pairingBusy = on;
  pairingForm.setAttribute("aria-busy", on ? "true" : "false");
  pairingSubmit.setAttribute("aria-disabled", on ? "true" : "false");
  pairingSubmit.dataset.busy = on ? "true" : "false";
  pairingModeToggleEl.setAttribute("aria-disabled", on ? "true" : "false");
  [pairingUrlInput, pairingCodeInput, pairingManualInput].forEach((el) => { el.readOnly = on; });
  paintPairingCopy();
}

// First focus lands on the address (the prefilled default often has to
// be changed to the server PC's IP); repair mode already knows the
// server and goes straight to the new code.
function focusPairingStart() {
  if (pairingMethod === "manual") { pairingManualInput.focus(); return; }
  if (pairingView === "repair") { pairingCodeInput.focus(); return; }
  pairingUrlInput.focus();
}

function movePairingFocus(dir) {
  if (pairingBusy) return;
  const items = pairingFocusable();
  if (!items.length) return;
  const at = document.activeElement;
  if (at && at.tagName === "INPUT" && (dir === "left" || dir === "right")) return;
  const idx = items.indexOf(at);
  const delta = dir === "up" || dir === "left" ? -1 : 1;
  const next = idx < 0 ? items[0] : items[Math.max(0, Math.min(items.length - 1, idx + delta))];
  if (!next || next === at) return;
  playUiSound("move");
  next.focus();
}

function openPairing(view = "first") {
  if (busy) return;
  if (currentScreen === "pairing") {
    applyPairingText();
    return;
  }
  pairingView = view === "repair" ? "repair" : "first";
  pairingMethod = "code";
  pairingCodeField.hidden = false;
  pairingManualField.hidden = true;
  pairingCodeInput.value = "";
  pairingManualInput.value = "";
  pairingUrlInput.value = field("server-url").value || pairingUrlInput.value;
  clearPairingError();
  setPairingBusy(false);
  paintPairingCopy();
  navigate("pairing", pairingView === "repair" ? "deeper" : null);
}

function pairingFieldError(target, kind) {
  const input = target === "url" ? pairingUrlInput : target === "code" ? pairingCodeInput : pairingManualInput;
  clearPairingError();
  input.setAttribute("aria-invalid", "true");
  showPairingError("pairing.error." + target + "." + kind);
  input.focus();
  if (target !== "manual") input.select();
}

function showPairingInvokeError(e) {
  const raw = e && typeof e === "object" ? String(e.message || e) : String(e || "");
  const kind = RetroNav.pairErrorKind(raw);
  clearPairingError();
  if (kind === "unreachable") {
    const url = RetroNav.pairingErrorUrl(raw) || pairingUrlInput.value.trim();
    pairingUrlInput.setAttribute("aria-invalid", "true");
    showPairingError("pairing.error.unreachable", { vars: { url } });
    pairingUrlInput.focus();
    return;
  }
  if (kind === "unauthorized") {
    const input = pairingMethod === "manual" ? pairingManualInput : pairingCodeInput;
    input.setAttribute("aria-invalid", "true");
    showPairingError(pairingMethod === "manual" ? "pairing.error.manual.rejected" : "pairing.error.expired");
    input.focus();
    input.select();
    return;
  }
  if (kind === "rate_limited") {
    pairingCodeInput.setAttribute("aria-invalid", "true");
    showPairingError("pairing.error.locked");
    pairingSubmit.focus();
    return;
  }
  if (kind === "unavailable") {
    showPairingError("pairing.error.unavailable", { actionKey: "pairing.error.use_manual", actionKind: "manual" });
    pairingErrorAction.focus();
    return;
  }
  if (kind === "invalid_url") {
    pairingUrlInput.setAttribute("aria-invalid", "true");
    showPairingError("pairing.error.url.invalid");
    pairingUrlInput.focus();
    pairingUrlInput.select();
    return;
  }
  if (kind === "invalid_code") {
    pairingCodeInput.setAttribute("aria-invalid", "true");
    showPairingError("pairing.error.code.invalid");
    pairingCodeInput.focus();
    return;
  }
  if (kind === "bad_response") {
    showPairingError("pairing.error.unknown");
    pairingSubmit.focus();
    return;
  }
  // not_found / server_error: name the HTTP status when the message has one.
  const status = RetroNav.pairingErrorStatus(raw);
  showPairingError("pairing.error.server", { vars: { code: status ? " (" + status + ")" : "" } });
  pairingSubmit.focus();
}

// Pairing success goes straight to the library (issue #158): the
// pairing screen closes, the home screen opens and refreshGames()
// loads the games immediately, with no manual R / restart. If that
// load fails, refreshGames() shows the named cause with Retry /
// Settings. A repair returns to the home screen the user came from.
async function finishPairing(config) {
  const view = pairingView;
  paired = Boolean(config && config.hasToken);
  if (config) {
    field("server-url").value = config.serverUrl || "";
    renderMenuConfig(config);
  }
  pairingCodeInput.value = "";
  pairingManualInput.value = "";
  setPairingBusy(false);
  clearPairingError();
  closeQuickProfile(false);
  const landing = panelFrom === "library" ? "library" : "systems";
  applyScreen(landing);
  const ok = await refreshGames();
  if (ok) enterAnimation(landing);
  if (view === "first") maybeShowUserPickerAtStartup();
}

async function submitPairing(event) {
  if (event) event.preventDefault();
  if (pairingBusy) return;
  const url = pairingUrlInput.value.trim();
  const digits = RetroNav.pairingCodeDigits(pairingCodeInput.value);
  const manual = pairingManualInput.value.trim();
  clearPairingError();
  if (!url) { pairingFieldError("url", "required"); return; }
  if (!RetroNav.isValidServerUrl(url)) { pairingFieldError("url", "invalid"); return; }
  if (pairingMethod === "code") {
    if (!digits) { pairingFieldError("code", "required"); return; }
    if (!RetroNav.isPairingCodeComplete(digits)) { pairingFieldError("code", "invalid"); return; }
  } else if (!manual) {
    pairingFieldError("manual", "required");
    return;
  }
  playUiSound("confirm");
  setPairingBusy(true);
  setServerState("pairing");
  try {
    const config = pairingMethod === "code"
      ? await invoke("pair_server", { serverUrl: url, code: RetroNav.formatPairingCode(digits) })
      : await invoke("save_config", {
        serverUrl: url,
        xeniaPath: field("xenia-path").value,
        cacheLimitMb: Number(field("cache-limit").value || 0),
        token: manual,
      });
    if (!config || !config.hasToken) throw new Error("server answered pairing without a sign-in value");
    await finishPairing(config);
  } catch (e) {
    // Already left the pairing screen (finishPairing succeeded and a
    // later step failed): nothing to show here.
    if (currentScreen !== "pairing") return;
    setPairingBusy(false);
    setServerState(paired ? "online" : "notPaired");
    showPairingInvokeError(e);
  }
}

function moveRePairConfirmFocus(dir) {
  playUiSound("move");
  const items = [rePairCancelBtn, rePairConfirmBtn];
  const next = RetroNav.menuRowAfter(items.indexOf(document.activeElement), dir, items.length);
  if (next >= 0) items[next].focus();
}

// One confirm dialog for both secondary Server actions (#158): Re-pair
// (keeps the current pairing until the new code succeeds) and
// Disconnect (clears the pairing via unpair_server). Cancel holds the
// initial focus and nothing changes until the second pill is chosen.
function paintServerConfirm() {
  const repair = serverAction === "repair";
  rePairTitleEl.textContent = t(repair ? "repair.title" : "disconnect.title");
  rePairBodyEl.textContent = t(repair ? "repair.body" : "disconnect.body");
  rePairCancelBtn.textContent = t("repair.cancel");
  rePairConfirmLabelEl.textContent = serverActionBusy
    ? t("disconnect.busy")
    : t(repair ? "repair.confirm" : "disconnect.confirm");
  rePairConfirmBtn.setAttribute("aria-disabled", serverActionBusy ? "true" : "false");
  rePairConfirmEl.dataset.action = serverAction;
}

function openServerConfirm(action, trigger) {
  if (rePairConfirmOpen || pendingAction || serverActionBusy) return;
  pendingBack = false;
  playUiSound("confirm");
  serverAction = action === "disconnect" ? "disconnect" : "repair";
  rePairReturnFocus = trigger || document.activeElement;
  rePairConfirmOpen = true;
  paintServerConfirm();
  rePairConfirmEl.hidden = false;
  rise(rePairConfirmEl.firstElementChild, 12, 240);
  rePairCancelBtn.focus();
}

function closeRePairConfirm(restoreFocus = true) {
  if (!rePairConfirmOpen || serverActionBusy) return;
  rePairConfirmOpen = false;
  rePairConfirmEl.hidden = true;
  const target = rePairReturnFocus;
  rePairReturnFocus = null;
  if (restoreFocus && target && !target.closest("[hidden]")) target.focus();
}

async function confirmServerAction() {
  if (!rePairConfirmOpen || serverActionBusy) return;
  if (serverAction === "repair") {
    playUiSound("confirm");
    closeRePairConfirm(false);
    openPairing("repair");
    return;
  }
  // Disconnect: Rust clears the stored pairing and keeps the server URL.
  serverActionBusy = true;
  paintServerConfirm();
  rePairConfirmBtn.setAttribute("aria-disabled", "true");
  try {
    const config = await invoke("unpair_server");
    serverActionBusy = false;
    paired = Boolean(config && config.hasToken);
    if (config) renderMenuConfig(config);
    setServerState("notPaired");
    closeRePairConfirm(false);
    if (config && config.serverUrl) pairingUrlInput.value = config.serverUrl;
    openPairing("first");
  } catch (e) {
    serverActionBusy = false;
    closeRePairConfirm(false);
    menuFeedback(String(e || t("settings.error.disconnect")), true);
  }
}

function paintLanguageRow() {
  const valueEl = field("language-value");
  if (!valueEl) return;
  valueEl.textContent = (window.RetroI18n && RetroI18n.lang === "pt-BR") ? t("language.ptBR") : t("language.en");
}

function paintMenuChrome() {
  if (menuTitle) menuTitle.textContent = menuMode === "profile" ? t("settings.profileTitle") : t("settings.title");
  if (saveButton) saveButton.textContent = menuMode === "profile" ? t("settings.saveProfile") : t("settings.save");
  const profileHeading = field("panel-profile");
  if (profileHeading) profileHeading.textContent = menuMode === "profile" ? t("settings.appearance.title") : t("settings.profile.title");
  if (saveState) saveState.textContent = t("settings." + (saveState.dataset.dirty || "saved"));
  paintLanguageRow();
  syncSaveBar();
}

// Re-renders the update pane in the active language after a language
// switch without losing its state: a live download keeps its progress
// bar/value and last byte counts, and a verified download keeps its
// path row visible (#185 review).
function repaintUpdateStatus() {
  if (!lastUpdateStatus) return;
  if (updateDownloadInFlight) {
    updateDetailEl.hidden = false;
    updateDetailEl.textContent = lastUpdateProgress
      ? t("update.downloadingProgress", {
          done: formatSize(lastUpdateProgress.downloadedBytes),
          total: lastUpdateProgress.totalBytes > 0
            ? t("update.of", { total: formatSize(lastUpdateProgress.totalBytes) })
            : "",
        })
      : t("update.downloading");
    return;
  }
  renderUpdateStatus(lastUpdateStatus);
  if (downloadedUpdate && !updateInstallBtn.hidden) {
    updateDetailEl.textContent = t("update.downloadedDetail", { path: downloadedUpdate.path });
    updateDetailEl.hidden = false;
    updateProgressEl.value = 100;
    updateProgressEl.hidden = false;
  }
}

// Applies the current language to the whole page plus every dynamic
// label the open state owns (server indicator, Settings chrome, back
// label, pairing card states, notices, open sheets). Called at boot
// and whenever Settings > About > Language changes the language.
function applyLanguage() {
  if (window.RetroI18n) RetroI18n.apply(document);
  if (serverStatusEl) setServerState(serverStatusEl.dataset.state || "checking");
  const stamp = field("pair-state");
  if (stamp) stamp.textContent = t(isPaired ? "settings.paired" : "settings.notPaired");
  syncMenuBackLabel();
  applyPairingText();
  if (rePairConfirmOpen) paintServerConfirm();
  paintMenuChrome();
  drawProfile();
  syncRows();
  if (currentScreen === "systems" && systems.length) {
    renderSystems();
    selectSystem(sysIndex);
  } else if (currentScreen === "library" && systems.length) {
    if (activeSystem) systemNameEl.textContent = systemName(activeSystem);
    selectGame(focusedIndex);
  }
  if (noticeActive && noticeRepaint) {
    const active = document.activeElement;
    noticeRepaint();
    if (active && active !== document.body && document.contains(active) && !isHome(currentScreen)) active.focus();
  }
  if (downloadsOpen) renderDownloads();
  if (userPickerOpen) renderUserPicker();
  if (optionsOpen && optionsGame) {
    optionsSubEl.textContent = systemName(optionsGame.system_id) + " · " + formatSize(optionsGame.size_bytes);
    renderSavesList(optionsGame);
    if (optionsView === "saves" && !restoreConfirmOpen) renderVersions(optionsGame);
    renderInfoView(optionsGame);
    updateOptionsSavesCount();
    if (restoreConfirmOpen && restoreTarget) {
      savesRestoreSubEl.textContent = t("saves.restoreConfirm", {
        when: saveVersionWhen(restoreTarget) + " · " + saveVersionPc(restoreTarget),
      });
    }
  }
  repaintUpdateStatus();
}

function setAppLanguage(lang) {
  if (!window.RetroI18n) return;
  RetroI18n.setLanguage(lang);
  applyLanguage();
  const row = field("language-toggle");
  if (row && document.activeElement === row && row.dataset.help) menuFeedback(row.dataset.help);
}

function syncMenuBackLabel() {
  field("menu-back-label").textContent = panelFrom === "library" ? t("nav.library")
    : panelFrom === "pairing" ? t("settings.backPairing") : t("nav.systems");
}

function renderCacheInfo(cfg) {
  renderMenuConfig(cfg);
}

function systemName(id) {
  return sysInfo(id).name;
}

function formatSize(bytes) {
  const sep = (typeof window !== "undefined" && window.RetroI18n && RetroI18n.lang === "pt-BR") ? "," : ".";
  const one = (value) => value.toFixed(1).replace(".", sep);
  if (bytes >= 1024 ** 3) return one(bytes / 1024 ** 3) + " GB";
  if (bytes >= 1024 ** 2) return one(bytes / 1024 ** 2) + " MB";
  if (bytes >= 1024) return one(bytes / 1024) + " KB";
  return bytes + " B";
}

function requireTauri() {
  if (!invoke) {
    setStatus(t("status.mustRunInApp"));
    return false;
  }
  return true;
}

async function loadConfig() {
  if (!requireTauri()) return false;
  try {
    const cfg = await invoke("get_config");
    paired = !!cfg.hasToken;
    // Issue #161: without GStreamer audio plugins WebKitGTK can crash
    // its web process on media init; stay silent and keep the UI alive.
    audioAvailable = cfg.audioAvailable !== false;
    if (!audioAvailable) disableAudio();
    document.getElementById("server-url").value = cfg.serverUrl;
    pairingUrlInput.value = cfg.serverUrl || "";
    document.getElementById("xenia-path").value = cfg.xeniaPath;
    document.getElementById("cache-limit").value = cfg.cacheLimitMb;
    renderCacheInfo(cfg);
    if (!cfg.hasToken) showNotPaired();
    return true;
  } catch (e) {
    paired = false;
    isPaired = false;
    setServerState("notPaired");
    showLoadError({ kind: "config_error", message: String(e) });
    return false;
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
// Local save lists/counts fetched read-only (issue #105), filled
// by ensureSavesLoaded below; numbers only ever come from the
// Rust list, never guessed here.
const saveLists = {};
const saveCounts = {};
const savesLoading = new Set();
// Server save versions per game (issue #6 history slice), filled
// by ensureVersionsLoaded; an error stays an error, never an
// empty history that looks like "no versions yet".
const saveVersions = {};
const saveVersionsError = {};
const versionsLoading = new Set();
let restoreConfirmOpen = false;
let restoreBusy = false;
let restoreTarget = null;
let restoreReturnEl = null;

function playedText(game) {
  const at = lastPlayed[game.id] || game.last_played_unix;
  if (!at) return t("common.never");
  return RetroNav.relativeDayText(at);
}

function saveDateText(unix) {
  return unix ? RetroNav.relativeDayText(unix) : "";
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
  // Neutral grey typeset cover (v3 round 5): no per-game colour.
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

const playedAt = (game) => lastPlayed[game.id] || game.last_played_unix || 0;

// ---- Systems (first screen) ----

let allGames = [];
// [{ id, games }] in a fixed order; games newest-played first.
let systems = [];
let sysIndex = 0;
let activeSystem = null;
let systemsDirty = true;

function buildSystems() {
  systems = RetroNav.groupSystems(allGames, Object.keys(SYSTEM_INFO), playedAt);
}

// The system played most recently opens focused; the order never moves.
function lastPlayedSystem() {
  return RetroNav.lastPlayedSystemIndex(systems, playedAt);
}

// Controller cutouts shipped with the client, from 'self' only
// (client/src/controllers/). Systems without one fall back to a
// typeset tile. Metrics are the preview placements (design px).
const CONTROLLERS = {
  xbox360: { src: "controllers/xbox360.png", width: 775, left: -387.5, bottom: 6.08, shadowHalf: 319, lift: 0.08 },
  snes: { src: "controllers/snes.png", width: 798.36, left: -399.18, bottom: 36.12, shadowHalf: 319, lift: 42.38 },
  gba: { src: "controllers/gba.png", width: 796.78, left: -398.12, bottom: 18.3, shadowHalf: 319, lift: 23.45 },
};
function stageFallback(info) {
  const span = document.createElement("span");
  span.className = "stage-fallback";
  span.textContent = RetroNav.initials(info.name);
  span.style.setProperty("--stage-fallback-color", info.color);
  return span;
}

// The first screen is a stage: the focused system's console stands in
// the middle, large; the neighbors wait at the sides, small and dim.
function renderSystems() {
  systemsDirty = false;
  systemsList.replaceChildren();
  systems.forEach((sys, idx) => {
    const info = sysInfo(sys.id);
    const item = document.createElement("li");
    item.className = "stage-item";
    item.setAttribute("role", "option");
    item.setAttribute("aria-label", info.name + ", " + countText(sys.games.length));
    const img = document.createElement("img");
    img.alt = "";
    img.draggable = false;
    const controller = CONTROLLERS[sys.id];
    let artwork;
    if (controller) {
      // The wrapper holds the original transparent PNG without distorting it.
      const photo = document.createElement("span");
      photo.className = "stage-photo";
      photo.style.setProperty("--photo-left", controller.left);
      photo.style.setProperty("--photo-bottom", controller.bottom);
      photo.style.setProperty("--photo-width", controller.width);
      item.style.setProperty("--shadow-half", controller.shadowHalf);
      item.style.setProperty("--lift", controller.lift);
      photo.append(img);
      artwork = photo;
      img.addEventListener("error", () => {
        artwork.replaceWith(stageFallback(info));
        artwork = photo;
      }, { once: true });
      img.src = controller.src;
    } else {
      // No shipped cutout for this system: typeset fallback.
      artwork = stageFallback(info);
    }
    const progress = document.createElement("div");
    progress.className = "stage-progress";
    progress.appendChild(document.createElement("span"));
    item.append(artwork, progress);
    item.addEventListener("click", () => {
      if (busy) return;
      if (idx === sysIndex) enterSystem();
      else selectSystem(idx, true);
    });
    systemsList.appendChild(item);
  });
  if (sysArrowsEl) sysArrowsEl.hidden = systems.length <= 1;
  // A dot per system up to 8; more than that, a counter.
  sysDots.replaceChildren();
  if (systems.length > 1 && systems.length <= 9) {
    systems.forEach(() => sysDots.appendChild(document.createElement("span")));
    // Sliding marker over the dots (v3 stage), positioned by
    // selectSystem; recreated here because replaceChildren
    // above (and the >9 counter) clears it.
    sysDotMarker = document.createElement("span");
    sysDotMarker.className = "stage-dot-marker";
    sysDotMarker.style.transform =
      "translateX(calc(" + sysIndex + " * var(--dot-step))) translateY(-50%)";
    sysDots.appendChild(sysDotMarker);
  }
}

function countText(n) {
  return n === 1 ? t("home.gamesOne") : t("home.games", { n });
}

// Stage chevrons (v3 picker): mouse users step between consoles
// without touching the neighbours themselves.
document.querySelectorAll(".stage-arrow").forEach((btn) => {
  btn.addEventListener("click", () => {
    if (busy) return;
    selectSystem(sysIndex + (btn.dataset.direction === "right" ? 1 : -1), true);
  });
});

function systemCount(sys) {
  const here = sys.games.filter((g) => g.cached === true || g.id === startedId).length;
  return {games: countText(sys.games.length), local: t("home.onThisPc", { n: here })};
}

function fillFacts(list, facts) {
  list.replaceChildren(...facts.map(([name, value]) => {
    const item = document.createElement("div");
    const dt = document.createElement("dt");
    const dd = document.createElement("dd");
    dt.textContent = name;
    dd.textContent = value;
    item.append(dt, dd);
    return item;
  }));
}

// Shelf geometry in design pixels. The focused box or tile is `w` wide,
// the others 74% of that. The row only slides when the focus would leave
// the screen, and then keeps the next one in view. Returns the scroll.
const SMALL = 0.74;
const ROW = 1728;
function placeRow(list, index, w, scroll) {
  const count = list.children.length;
  const step = w * SMALL + 22;
  const left = index * step;
  const peek = index < count - 1 ? step : 0;
  scroll = Math.min(scroll, Math.max(0, left - step));
  scroll = Math.max(scroll, left + w + peek - ROW);
  scroll = Math.max(0, Math.min(scroll, (count - 1) * step + w - ROW));
  Array.from(list.children).forEach((box, i) => {
    const x = i * step + (i > index ? w * (1 - SMALL) : 0) - scroll;
    box.style.transform =
      "translateX(calc(" + x + " * var(--u))) scale(" + (i === index ? 1 : SMALL) + ")";
    box.classList.toggle("focused", i === index);
    box.classList.toggle("far", x < -900 || x > 2900);
    box.setAttribute("aria-selected", i === index ? "true" : "false");
  });
  return scroll;
}

// Stage geometry (v3 prototype): neighbours sit 610 to the side
// at 43% size. Slots wrap around the ends of the list, so a
// neighbour shows on each side even at the first/last system
// (with two systems the other one shows once, on one side).
const STAGE_STEP = 610;
const STAGE_SIDE = 0.43;
function placeStage(list, index, instant, direction) {
  const items = Array.from(list.children);
  const stepDir = direction === -1 ? -1 : 1;
  if (instant) list.classList.add("placing");
  items.forEach((item, i) => {
    const ahead = items.length ? (i - index + items.length) % items.length : 0;
    const behind = ahead - items.length;
    const slot = ahead === 0 ? 0 : ahead === -behind ? -stepDir * ahead : ahead < -behind ? ahead : behind;
    const distance = Math.abs(slot);
    // An item changing flanks hops invisibly to its new side
    // instead of sweeping across the focused console.
    const prev = Number(item.dataset.slot || 0);
    const hop = !instant && prev !== 0 && slot !== 0 && Math.sign(prev) !== Math.sign(slot);
    if (hop) item.style.transition = "none";
    const x = slot === 0 ? 0 : Math.sign(slot) * (STAGE_STEP + (distance - 1) * 220);
    const scale = slot === 0 ? 1 : distance === 1 ? STAGE_SIDE : 0.3;
    item.style.transform = "translateX(calc(" + x + " * var(--u))) scale(" + scale + ")";
    item.dataset.slot = slot;
    item.classList.toggle("focused", slot === 0);
    item.classList.toggle("side", distance === 1);
    item.classList.toggle("far", distance > 1);
    item.setAttribute("aria-selected", slot === 0 ? "true" : "false");
    if (hop) {
      void item.offsetWidth;
      item.style.transition = "";
    }
  });
  if (instant) {
    void list.offsetWidth;
    list.classList.remove("placing");
  }
}

function selectSystem(index, swap) {
  const prevIndex = sysIndex;
  sysIndex = RetroNav.clampIndex(index, systems.length);
  placeStage(systemsList, sysIndex, !swap, Math.sign(sysIndex - prevIndex) || 1);
  const sys = systems[sysIndex];
  const lead = sys && sys.games[0];
  sysTitle.textContent = sys ? sysInfo(sys.id).name : "";
  sysCount.hidden = !sys;
  const counts = sys ? systemCount(sys) : {games: "", local: ""};
  sysGameCount.textContent = counts.games;
  sysLocalCount.textContent = counts.local;
  // R7c: a zero local count sits quieter than a real one.
  sysLocalCount.parentElement.classList.toggle("is-none", !!sys && !/^[1-9]/.test(counts.local));
  sysText.textContent = !sys ? "" : playedAt(lead)
    ? t("home.lastPlayed", { title: lead.title, when: playedText(lead) })
    : t("home.nothingPlayed");
  if (systems.length > 9) sysDots.textContent = sysIndex + 1 + " / " + systems.length;
  else {
    Array.from(sysDots.children).forEach((dot, i) => dot.classList.toggle("on", i === sysIndex));
    if (sysDotMarker && sysDotMarker.isConnected) {
      sysDotMarker.style.transform =
        "translateX(calc(" + sysIndex + " * var(--dot-step))) translateY(-50%)";
    }
  }
  if (swap) swapIn(sysInfoEl);
  paintBackdrop();
  renderPlayState();
}

function enterSystem() {
  const sys = systems[sysIndex];
  if (!sys || busy) return;
  const tile = systemsList.children[sysIndex];
  // A pressed: the tile dips a little while the screen leaves.
  motion(tile, [{ scale: 1 }, { scale: 0.96 }, { scale: 1 }], 140, EASE_OUT);
  navigate("library", "deeper", () => openSystem(sys.id));
}

// Builds the shelf of one system (no transition: navigate() calls it).
function openSystem(id) {
  const sys = systems.find((s) => s.id === id);
  if (!sys) return;
  activeSystem = id;
  focusedIndex = -1;
  rowScroll = 0;
  renderShelf(sys.games);
  systemNameEl.textContent = sysInfo(id).name;
}

// LB / RB: the next system without going back to the first screen.
function switchSystem(delta) {
  if (currentScreen !== "library" || busy || systems.length < 2 || noticeActive) return;
  const next = RetroNav.move(sysIndex, delta < 0 ? "left" : "right", systems.length);
  if (next === sysIndex) return;
  sysIndex = next;
  const id = systems[next].id;
  navigate("library", delta < 0 ? "prev" : "next", () => openSystem(id));
}

// ---- Library of one system ----

// The box follows the shape of that system's covers at about the same
// area: a SNES box is wide, a Mega Drive box tall.
function boxSize(info) {
  const w = Math.round(278 * Math.sqrt(info.aspect / 0.815));
  return [w, Math.round(w / info.aspect)];
}
let shelfBoxW = 278;

function renderGames(games) {
  // Which system keeps the focus across a refresh (#29/#30, tested
  // via RetroNav.keptSystemId): the picker's focused system wins
  // over a previously opened one; inside a library, the open one.
  const keepSystem = RetroNav.keptSystemId({ screen: currentScreen, systems, sysIndex, activeSystem });
  allGames = games;
  buildSystems();
  const kept = systems.findIndex((s) => s.id === keepSystem);
  sysIndex = kept >= 0 ? kept : systems.length ? lastPlayedSystem() : 0;
  renderSystems();
  if (activeSystem && !systems.some((s) => s.id === activeSystem)) {
    activeSystem = null;
    if (currentScreen === "library") applyScreen("systems");
  }
  if (activeSystem) renderShelf(systems.find((s) => s.id === activeSystem).games);
  else currentGames = [];
  selectSystem(sysIndex);
}

function renderShelf(games) {
  const keepId = currentGames[focusedIndex] && currentGames[focusedIndex].id;
  currentGames = games;
  const info = sysInfo(games.length ? games[0].system_id : "");
  const [bw, bh] = boxSize(info);
  shelfBoxW = bw;
  gamesList.style.setProperty("--bw", bw);
  gamesList.style.setProperty("--bh", bh);
  gamesList.replaceChildren();
  games.forEach((game, idx) => {
    const box = document.createElement("li");
    box.className = "box" + (info.trim ? " trim" : "");
    box.setAttribute("role", "option");
    // Programmatic focus only (#102 Low 3): closing the letter
    // sheet returns DOM focus to the focused game instead of body.
    box.tabIndex = -1;
    box.setAttribute("aria-label", game.title);
    const clip = document.createElement("div");
    clip.className = "box-clip";
    box.appendChild(clip);

    // Only data:/blob: sources ever reach an <img> (issue #21): the
    // Rust shell inlines server bytes that way; anything else is
    // hidden and the game keeps its typeset cover.
    const coverSrc = RetroNav.displayImageSrc(game.cover);
    if (coverSrc) {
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
      img.src = coverSrc;
      clip.appendChild(img);
    } else {
      clip.appendChild(boxFace(game));
    }

    const artSrc = RetroNav.displayImageSrc(game.art);
    if (artSrc) new Image().src = artSrc;

    const progress = document.createElement("div");
    progress.className = "box-progress";
    progress.appendChild(document.createElement("span"));
    clip.appendChild(progress);

    // Cover chips (#79 slice 2): static SVG constants, visibility
    // follows the box classes renderPlayState maintains.
    for (const [kind, art] of [
      ["download", '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v10m0 0l-4-4m4 4l4-4M5 20h14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>'],
      ["fail", '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 5L20 19H4Z" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/><path d="M12 10v4" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>'],
    ]) {
      const chip = document.createElement("div");
      chip.className = "box-chip " + kind;
      chip.setAttribute("aria-hidden", "true");
      chip.innerHTML = art;
      clip.appendChild(chip);
    }

    box.addEventListener("click", () => {
      if (busy) return;
      if (idx === focusedIndex) playCurrent();
      else selectGame(idx, true);
    });
    gamesList.appendChild(box);
  });
  // A refresh keeps the same game in focus, also when the list changed.
  const kept = games.findIndex((g) => g.id === keepId);
  selectGame(kept >= 0 ? kept : Math.max(0, focusedIndex));
  syncLetterLegend();
}

function paintBackdrop() {
  const plain = () => { setBackdrop(hexToRgb(SETTINGS_COLOR), null, "plain"); syncMusic(); };
  if (currentScreen === "settings") {
    setBackdrop(hexToRgb(SETTINGS_ROOM), null, "menu");
  } else if (currentScreen === "pairing") {
    setBackdrop(hexToRgb(SETTINGS_ROOM), null, "menu");
  } else if (noticeActive) {
    plain();
  } else if (currentScreen === "systems") {
    // The room takes the system's color. Flat: no game art behind the console.
    const sys = systems[sysIndex];
    if (!sys) return plain();
    const [surround, light] = STAGE_ROOMS[sys.id] || ["#182238", "#4d6388"];
    setBackdrop(hexToRgb(surround), null, "stage", undefined, "rgb(" + roomColor(hexToRgb(light), 0.09).join(",") + ")");
  } else {
    const game = currentGames[focusedIndex];
    const coverSrc = game ? RetroNav.displayImageSrc(game.cover) : null;
    const artSrc = game ? RetroNav.displayImageSrc(game.art) : null;
    if (!game) plain();
    else if (!coverSrc) {
      setBackdrop(hexToRgb(tileColor(game)), artSrc, artSrc ? "wide" : "plain",
        artSrc ? "" : systemName(game.system_id));
    } else if (game._rgb) {
      setBackdrop(game._rgb, artSrc || coverSrc, artSrc ? "wide" : "cover");
    }
    // Cover still loading: keep the current color, its load event paints.
  }
  // Every backdrop repaint is a room/screen change: follow it with music.
  syncMusic();
}

let rowScroll = 0;
function selectGame(index, swap) {
  focusedIndex = RetroNav.clampIndex(index, currentGames.length);
  rowScroll = placeRow(gamesList, focusedIndex, shelfBoxW, rowScroll);
  const game = currentGames[focusedIndex];
  detailTitle.textContent = game ? game.title : "";
  detailTitle.classList.toggle("long", !!game && game.title.length > 24);
  if (swap) swapIn(infoEl);
  paintBackdrop();
  renderPlayState();
}

function factsOf(game) {
  const here = game.cached === true || game.id === startedId;
  return [
    // The back button already names the system once there is a choice.
    systems.length > 1 ? null : [t("fact.system"), systemName(game.system_id)],
    [t("fact.genre"), game.genre],
    [t("fact.released"), game.year],
    [t("fact.developer"), game.developer],
    [t("fact.lastPlayed"), playedText(game)],
    // Size lives in the where-line when the device/server state
    // is known (renderWhere); only an unknown state keeps a
    // plain Size fact.
    !here && game.cached !== false ? [t("fact.size"), formatSize(game.size_bytes)] : null,
  ].filter((fact) => fact && fact[1]);
}

// "On this device · 6.4 GB · 3 saves" (v3): monitor icon when the
// game is on this PC, server icon when it is not. The size is
// real; the save count appears only for an on-device game once
// known and above zero (issue #105) — never guessed.
function renderWhere(game) {
  if (!game || !detailWhereEl) return;
  const here = game.cached === true || game.id === startedId;
  if (!here && game.cached !== false) {
    detailWhereEl.hidden = true;
    return;
  }
  const saves = here && saveCounts[game.id] > 0 ? RetroNav.saveCountText(saveCounts[game.id]) : null;
  detailWhereTextEl.textContent = t("where.line", {
    where: here ? t("where.onDevice") : t("where.onServer"),
    size: formatSize(game.size_bytes),
  }) + (saves ? " · " + saves : "");
  // SVG elements have no `hidden` IDL property: assign the attribute so
  // the right icon is actually shown (monitor on this PC, server icon
  // when the game only lives on the server).
  detailWhereDeviceEl.toggleAttribute("hidden", !here);
  detailWhereServerEl.toggleAttribute("hidden", here);
  detailWhereEl.hidden = false;
}

function renderFacts(game) {
  fillFacts(factsEl, game ? factsOf(game) : []);
  renderWhere(game);
}

// Everything that depends on the running job, for the focused game and
// for the box that is downloading. Called on focus and on progress.
let jobWasShown = false;
function renderPlayState(animate) {
  const game = currentGames[focusedIndex];
  // Local save count for the facts line (issue #105): fetch once
  // per on-device game; the promise re-renders the facts when it
  // lands. Server-only games never ask (no local saves to count).
  if (game && (game.cached === true || game.id === startedId)) ensureSavesLoaded(game);
  const mine = !!job && !!game && job.id === game.id;
  const failed = !job && !!playError && !!game && playError.id === game.id;
  detailText.textContent = failed ? playError.text : (game && game.description) || "";
  detailText.classList.toggle("error", failed);
  // Library legend A label follows the focused game (#79 slice 2):
  // Play on this device, Download from the server, Downloading
  // while its job runs, Try again after a failed start.
  if (libraryActionEl && game) {
    const here = game.cached === true || game.id === startedId;
    const actionKey = mine ? "library.action.downloading" : failed ? "library.action.tryAgain" : here ? "library.action.play" : "library.action.download";
    libraryActionEl.textContent = t(actionKey);
    libraryActionEl.parentElement.classList.toggle("dim", mine);
  }
  jobEl.hidden = !mine;
  factsEl.hidden = mine;
  if (mine && detailWhereEl) detailWhereEl.hidden = true;
  if (mine) {
    jobText.textContent = job.text;
    // Waiting for the first bytes: a sweep. Verifying: a full, breathing bar.
    jobEl.classList.toggle("waiting", job.pct === 0);
    jobEl.classList.toggle("checking", /^(Checking|Conferindo)/.test(job.text));
    jobFill.style.transform = job.pct === 0 ? "" : "scaleX(" + job.pct / 100 + ")";
  } else {
    renderFacts(game);
  }
  // The block that takes over the facts' place fades in (job starts or ends).
  if (animate && mine !== jobWasShown) rise(mine ? jobEl : factsEl, 8, 180);
  jobWasShown = mine;
  const mark = (list, items, test) => {
    Array.from(list.children).forEach((box, i) => {
      const loading = !!job && !!items[i] && test(items[i]);
      box.classList.toggle("loading", loading);
      // Cover chips (#79 slice 2): server-only until downloaded,
      // alert after a failed start. Games only (systems have none).
      if (items[i] && items[i].cached !== undefined) {
        box.classList.toggle("server-only", items[i].cached === false && !(job && job.id === items[i].id));
        box.classList.toggle("failed", !job && !!playError && playError.id === items[i].id);
      }
      if (loading) box.querySelector(".box-progress span, .stage-progress span").style.transform = "scaleX(" + job.pct / 100 + ")";
    });
  };
  mark(gamesList, currentGames, (g) => g.id === job.id);
  mark(systemsList, systems, (s) => s.games.some((g) => g.id === job.id));
}

// The library refreshes by itself when the player comes back to the
// app, so there is no Refresh button (Y and R still work). Quiet: no
// message, and a failure or an unchanged list leaves the shelf alone.
let lastList = "";
let lastRefresh = 0;
async function refreshQuietly() {
  if (playing || optionsOpen || !paired || !currentGames.length || Date.now() - lastRefresh < 30000) return;
  lastRefresh = Date.now();
  try {
    const games = await invoke("list_games", { system: null });
    if (playing || !games.length || JSON.stringify(games) === lastList) return;
    lastList = JSON.stringify(games);
    renderGames(games);
  } catch (e) { /* the next refresh or Play reports it */ }
}

// Resolves true when the library loaded (also when it is empty).
// Server indicator (v3 top bar): driven only by real refresh
// outcomes — checking until the first answer, online after a
// successful list, offline after a failed one. Never guessed.
const SERVER_STATE_KEYS = {
  online: ["server.online", "quick.online"],
  offline: ["server.offline", "quick.unavailable"],
  notPaired: ["server.notPaired", "server.notPaired"],
  accessDenied: ["server.accessDenied", "server.accessDenied"],
  checking: ["server.connecting", "server.connecting"],
  pairing: ["server.pairing", "server.pairing"],
};
function serverStateLabel(state, quick) {
  const keys = SERVER_STATE_KEYS[state] || SERVER_STATE_KEYS.checking;
  return t(quick ? keys[1] : keys[0]);
}

function syncQuickServerStatus() {
  if (!quickServerStatusEl || !serverStatusEl) return;
  const state = serverStatusEl.dataset.state || "checking";
  quickServerStatusEl.dataset.state = state;
  quickServerStatusEl.textContent = serverStateLabel(state, true);
}

function setServerState(state) {
  if (!serverStatusEl) return;
  serverStatusEl.dataset.state = state;
  serverStatusLabelEl.textContent = serverStateLabel(state, false);
  syncQuickServerStatus();
}

async function refreshGames() {
  if (!requireTauri()) return false;
  if (!paired) {
    // Distinct from offline (QA #139 Low): the server may be
    // fine; this PC simply has no pairing yet. The pairing screen
    // is the only place to fix that (#158).
    setServerState("notPaired");
    renderGames([]);
    setEmptyLibrary(false);
    openPairing("first");
    return false;
  }
  if (serverStatusEl && serverStatusEl.dataset.state !== "online") setServerState("checking");
  // Reloading a shelf with games only updates the status line;
  // with nothing on it (first load, or a known-empty library) the
  // full-screen loading state shows instead.
  const loadingNotice = () => showNotice(t("library.loading"), "", "", null, "loading", "", null, loadingNotice);
  if (currentGames.length) setStatus(t("library.loading"));
  else loadingNotice();
  try {
    const games = await invoke("list_games", { system: null });
    lastList = JSON.stringify(games);
    lastRefresh = Date.now();
    renderGames(games);
    if (games.length) {
      setEmptyLibrary(false);
      clearNotice();
    } else {
      // Empty but reachable (issue #94): the full-screen empty
      // state with its folder icon. The folder-layout details
      // stay in Settings, not on this screen.
      setEmptyLibrary(true);
      const emptyNotice = () => showNotice(t("library.empty.title"), t("library.empty.text"), t("library.empty.action"), refreshGames, "empty", "", null, emptyNotice);
      emptyNotice();
    }
    // Success needs no status line; the shelf is the proof.
    setStatus("");
    setServerState("online");
    return true;
  } catch (e) {
    // A 401/403 (unauthorized) is its own amber Access denied
    // state, not offline (QA #139 Low); anything else that
    // fails before an answer is offline.
    setServerState(e && e.kind === "unauthorized" ? "accessDenied" : "offline");
    setEmptyLibrary(false);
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
const oskSpaceHintEl = document.getElementById("osk-space-hint");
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
      // Action keys have their own label: the "back" key is labelled Delete.
      btn.textContent = key.kind === "char" ? oskKeyLabel(key)
        : t(key.kind === "back" ? "osk.delete" : "osk." + key.kind);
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
  oskValueEl.textContent = osk.input.type === "password" ? "•".repeat(osk.text.length) : osk.text;
}

function oskAppend(text) {
  const input = osk.input;
  const chars = input.type === "number" ? text.replace(/[^0-9]/g, "")
    : input.dataset.osk === "code" ? text.replace(/[^0-9-]/g, "") : text;
  const max = input.maxLength > 0 ? input.maxLength : input.type === "number" ? 9 : 512;
  osk.text = (osk.text + chars).slice(0, max);
}

document.addEventListener("paste", event => {
  if (!osk.open) return;
  const text = event.clipboardData?.getData("text");
  if (text) { event.preventDefault(); oskAppend(text); oskSync(); }
});

function oskFocusKey() {
  const key = osk.rows[osk.row][osk.col];
  if (key) key.el.focus();
}

// While the OSK is open every other top-level layer (the app plus the
// dialog siblings such as the user picker and cache dialog) is inert,
// so only the keyboard accepts input. The OSK itself sits above all
// .console-dialog layers via z-index in style.css (#172).
function oskSetBackgroundInert(on) {
  const layers = [appEl, ...document.querySelectorAll("body > .console-dialog:not(#osk)")];
  layers.forEach((el) => { if (el) el.inert = on; });
}

function openOsk(input, trigger) {
  osk.open = true;
  osk.input = input;
  osk.trigger = trigger;
  osk.text = input.value || "";
  osk.shift = false;
  osk.rows = oskLayout(input);
  // Issue #81/#108: the Space keycap types a space in text fields
  // only; digits/code fields strip it, so the hint hides there.
  if (oskSpaceHintEl) {
    oskSpaceHintEl.hidden = input.type === "number" || input.dataset.osk === "code";
  }
  osk.row = 0;
  osk.col = 0;
  oskLabelEl.textContent = input.dataset.labelKey && window.RetroI18n
    ? RetroI18n.t(input.dataset.labelKey) : input.dataset.label;
  oskSetBackgroundInert(true);
  oskEl.hidden = false;
  oskRender();
  oskSync();
  oskFocusKey();
  rise(oskEl.firstElementChild, 12, 240);
}

function closeOsk(commit = false) {
  if (!osk.open) return;
  osk.open = false;
  oskEl.hidden = true;
  oskSetBackgroundInert(false);
  const input = osk.input;
  const trigger = osk.trigger;
  if (commit && input.value !== osk.text) {
    input.value = osk.text;
    input.dispatchEvent(new Event("input", { bubbles: true }));
  }
  osk.input = null;
  osk.trigger = null;
  osk.text = "";
  oskValueEl.textContent = "";
  if (trigger) trigger.focus();
}

function oskPress(key) {
  switch (key.kind) {
    case "char":
      oskAppend(osk.shift ? key.ch.toUpperCase() : key.ch);
      break;
    case "space":
      oskAppend(" ");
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
      closeOsk(true);
      return;
  }
  oskSync();
}

function oskPressFocused() {
  const key = osk.rows[osk.row][osk.col];
  if (key) oskPress(key);
}

function oskMove(dir) {
  playUiSound("move");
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

const screens = {
  systems: systemsScreen,
  library: libraryScreen,
  pairing: pairingScreen,
  settings: settingsScreen,
};
const isHome = (name) => name === "systems" || name === "library";

// Puts a screen on the page at once (no animation).
function applyScreen(name) {
  if (installConfirmOpen) { installConfirmOpen = false; installConfirmEl.hidden = true; installConfirmBusy = false; }
  closeOsk();
  closeOptionsSheet();
  closeLetterSheet();
  closeDownloads();
  closeQuickProfile(false);
  const from = currentScreen;
  if (!isHome(name) && isHome(from)) panelFrom = from;
  currentScreen = name;
  // Landing on the picker clears the opened library (#32 Low1), no
  // matter the path here (B/Esc, top-bar Systems button, fallback):
  // no stale activeSystem/currentGames may survive onto the picker,
  // where the quiet refresh-on-focus guard keys off currentGames.
  const cleared = RetroNav.clearedForScreen({ activeSystem, currentGames }, name);
  activeSystem = cleared.activeSystem;
  currentGames = cleared.currentGames;
  syncLetterLegend();
  Object.entries(screens).forEach(([key, el]) => { el.hidden = key !== name; });
  const home = isHome(name);
  // The pairing screen keeps the normal top bar (server state, avatar,
  // clock) and its own legend, so it is not a "menu" screen here.
  appEl.toggleAttribute("data-in-menu", !home && name !== "pairing");
  syncMenuBackLabel();
  showTop(profileBtn, home || name === "pairing");
  showTop(systemBtn, name === "library");
  showTop(backBtn, !home && name !== "pairing");
  setStatus("");
  syncNotice();
  if (name === "systems") {
    if (systemsDirty) {
      buildSystems();
      renderSystems();
    }
    if (document.activeElement) document.activeElement.blur();
    selectSystem(sysIndex);
  } else if (name === "library") {
    if (document.activeElement) document.activeElement.blur();
    selectGame(focusedIndex);
  } else if (name === "pairing") {
    paintBackdrop();
    if (document.activeElement) document.activeElement.blur();
    applyPairingText();
    focusPairingStart();
  } else {
    paintBackdrop();
    if (menuMode === "profile") focusFirstRow();
    else activeCategory().focus();
  }
  if (home && from === "settings") {
    if (menuOrigin && !menuOrigin.hidden) {
      menuOrigin.focus();
    } else {
      // Issue #108: Settings opened from the shelf (Tab) has no
      // top-bar origin, and the blur above left focus on body.
      // Land on the focused box, like the letter sheet does.
      const list = name === "library" ? gamesList : systemsList;
      const idx = name === "library" ? focusedIndex : sysIndex;
      const box = list.children[RetroNav.clampIndex(idx, list.children.length)];
      if (box) box.focus({ preventScroll: true });
    }
  }
}

// How one screen replaces another. The old one leaves in 160 ms, the
// new one arrives in 320 ms, so a change takes about half a second and
// input waits for it (`busy`).
//   deeper: system -> library, home -> Settings / Profile
//   back:   the way out of those
//   next / prev: LB / RB between libraries (sideways)
const LEAVE = {
  deeper: "0 -16px", back: "0 16px", next: "-48px 0", prev: "48px 0",
};
const ARRIVE = {
  deeper: "0 28px", back: "0 -20px", next: "48px 0", prev: "-48px 0",
};
let busy = false;
// Issue #108: a second Esc/B pressed during a screen transition
// used to be dropped by the busy guard in goBack. Queue one back
// step and replay it when the transition ends instead.
let pendingBack = false;
function navigate(name, how, prepare) {
  const fromEl = screens[currentScreen];
  const run = () => {
    if (prepare) prepare();
    applyScreen(name);
  };
  if (!how || reducedMotion.matches || busy) {
    run();
    return;
  }
  busy = true;
  const endTransition = () => {
    busy = false;
    if (pendingBack) {
      pendingBack = false;
      goBack();
    }
  };
  const fail = () => { endTransition(); };
  const out = motion(fromEl, [
    { opacity: 1, translate: "0 0" },
    { opacity: 0, translate: LEAVE[how] },
  ], 160, EASE_IN, { fill: "forwards" });
  out.finished.then(() => {
    run();
    out.cancel();
    const toEl = screens[name];
    const arrive = motion(toEl, [
      { opacity: 0, translate: ARRIVE[how] },
      { opacity: 1, translate: "0 0" },
    ], 320, EASE_OUT);
    enterAnimation(name, true);
    arrive.finished.then(() => { endTransition(); }, fail);
  }).catch(() => { run(); endTransition(); });
}

// The things inside a screen that has just opened rise one by one.
function enterAnimation(name, onTopOfArrive) {
  if (name === "systems") {
    // The console rises into place; the neighbors fade in where they stand.
    Array.from(systemsList.children).filter((el) => !el.classList.contains("far")).forEach((el, i) => {
      motion(el, [{ opacity: 0, translate: "0 28px" }], 320, EASE_OUT,
        { delay: 50 + i * 35, fill: "backwards" });
    });
  }
  else if (name === "library") stagger(gamesList, 36);
  else if (name === "pairing") {
    const copy = pairingScreen.querySelector(".pairing-copy");
    const card = pairingScreen.querySelector(".pairing-card");
    if (copy) rise(copy, 20, 280, 40);
    if (card) rise(card, 20, 280, 110);
  }
  else {
    screens[name].querySelectorAll(".menu-title, .menu-nav:not([hidden]), .menu-surface").forEach((el, i) =>
      rise(el, 20, 280, 40 + i * 50));
  }
  if (!onTopOfArrive) rise(screens[name], 16, 320);
}

function showScreen(name, how) {
  if (name === currentScreen) return;
  navigate(name, how);
}

function goHome() {
  navigate(panelFrom, "back");
}

// The icons above the shelf. While one has the focus the shelf keeps
// its place but loses its outline (CSS).
const topItems = () => [systemBtn, updateBtn, profileBtn].filter((b) => !b.hidden);
const topIndex = () => topItems().indexOf(document.activeElement);

// R5 mock menus share the same library and simulated commands as the selection preview.
const menu = document.getElementById("settings");
const menuTitle = document.getElementById("menu-title");
const menuNav = menu.querySelector(".menu-nav");
const menuPanes = [...menu.querySelectorAll(".menu-pane")];
const categories = [...menu.querySelectorAll(".category")];
const menuHelp = document.getElementById("menu-help");
const saveState = document.getElementById("menu-save-state");
const saveButton = document.getElementById("menu-save-btn");
const saveBar = document.getElementById("menu-save");
const cacheDialog = document.getElementById("cache-dialog");
const cacheButton = document.getElementById("cache-choice");
const cacheOptions = [...cacheDialog.querySelectorAll("[data-limit]")];
const profileInput = document.getElementById("profile-input");
const field = (id) => document.getElementById(id);
// One neutral settings room for every category (DESIGN.md v2; #183).
const SETTINGS_ROOM = "#161a22";
const avatars = [
  ["Spark", '<path d="M16 3l3.1 9.9L29 16l-9.9 3.1L16 29l-3.1-9.9L3 16l9.9-3.1z"/>'],
  ["Peak", '<path d="M3 25l9-15 4 6 4-9 9 18zM9 15l3 4 3-4m3-3 2 3 2-3"/>'],
  ["Moon", '<path d="M21 4A12.6 12.6 0 1 0 28 21 10.7 10.7 0 0 1 21 4z"/>'],
  ["Orbit", '<circle cx="16" cy="16" r="7"/><ellipse cx="16" cy="16" rx="15" ry="5" transform="rotate(-32 16 16)"/>']
];
const colors = [["Blue", "#3f6fd1"], ["Violet", "#7c51ad"], ["Teal", "#267c72"],
  ["Amber", "#a45527"], ["Moss", "#426b32"], ["Berry", "#a33a61"]];
const savedProfile = Object.assign({ name: t("settings.profile.defaultName"), color: 0, avatar: 0 }, readStore("retro-hub.profile", {}));
// Room music settings ride along with the profile (issue #28):
// on at a moderate volume unless the stored profile says otherwise.
Object.assign(savedProfile, RetroNav.normalizeMusicSettings(savedProfile));
// Interface sounds (issue #98) ride along the same way.
Object.assign(savedProfile, RetroNav.normalizeUiSoundSettings(savedProfile));
const draftProfile = { ...savedProfile };
let menuCategory = "server";
let menuOrigin = null;
let menuMode = "settings";
let cacheOpen = false;
let pendingAction = false;
let isPaired = false;
let saveChipTimer = 0;
let saveChipUntil = 0;
let menuError = null;
const formInputs = [...menu.querySelectorAll("input")];

function avatarArt(index) {
  const icon = avatars[index] || avatars[0];
  return '<svg viewBox="0 0 32 32" aria-hidden="true">' + icon[1] + '</svg>';
}

function setAvatar(el, profile) {
  el.innerHTML = avatarArt(profile.avatar);
  el.style.setProperty("--avatar-color", (colors[profile.color] || colors[0])[1]);
}

function setInitialAvatar(el, profile) {
  // Top bar and quick menu show the active user's initial in
  // their colour (v3 round 10); the chosen avatar art stays
  // in the settings previews that use setAvatar.
  const name = (profile.name || "").trim();
  el.textContent = (Array.from(name)[0] || "?").toUpperCase();
  el.style.setProperty("--avatar-color", (colors[profile.color] || colors[0])[1]);
}

function drawProfile() {
  const storedName = savedProfile.name || t("settings.profile.defaultName");
  setInitialAvatar(profileBtn.querySelector(".menu-avatar"), savedProfile);
  setInitialAvatar(quickProfileEl.querySelector(".menu-avatar"), savedProfile);
  quickProfileNameEl.textContent = storedName;
  field("profile-name").textContent = storedName;
  const switchValue = field("switch-user-value");
  if (switchValue) switchValue.textContent = storedName;
  profileBtn.setAttribute("aria-label", t("top.profileAriaName", { name: storedName }));
  menu.querySelectorAll(".menu-avatar").forEach(el => setAvatar(el, draftProfile));
  menu.querySelectorAll("[data-profile-preview-name]").forEach(el => { el.textContent = profileInput.value.trim() || t("settings.profile.defaultName"); });
  menu.querySelectorAll("[data-profile-key]").forEach(btn => {
    btn.setAttribute("aria-pressed", Number(btn.dataset.index) === draftProfile[btn.dataset.profileKey] ? "true" : "false");
  });
}

function makeOptions(group, name, choices, glyph) {
  choices.forEach(([label, color], i) => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = name + "-choice";
    btn.dataset.profileKey = name;
    btn.dataset.index = i;
    btn.setAttribute("aria-label", t((glyph ? "profile.avatar." : "profile.color.") + label.toLowerCase()));
    if (glyph) {
      btn.innerHTML = avatarArt(i);
    } else {
      const swatch = document.createElement("span");
      swatch.style.setProperty("--choice-color", color);
      swatch.setAttribute("aria-hidden", "true");
      btn.append(swatch);
    }
    btn.addEventListener("click", () => {
      if (draftProfile[name] === i) return;
      draftProfile[name] = i;
      drawProfile();
      setDirty(hasConfigDraft() || hasProfileDraft());
    });
    group.append(btn);
  });
}

// ---- Local user picker (#79 slice 8) ----
// Profiles are name+color pairs kept on this PC only (local
// storage: retro-hub.users / retro-hub.current-user, seeded
// from the existing profile). Nothing here is sent to the
// server, no permission or library attaches to a user, and
// picking one only changes savedProfile's name/color — the
// values the top bar already shows. The stored profile stays
// the source of truth for the current user; the picker list
// mirrors it at the current index and Profile saves sync back.
const userPickerEl = field("user-picker-dialog");
const userPickerListViewEl = field("user-picker-list-view");
const userPickerAddViewEl = field("user-picker-add-view");
const userPickerRowsEl = field("user-picker-rows");
const userPickerAddBtn = field("user-picker-add");
const userPickerNameEditBtn = field("user-picker-name-edit");
const userPickerNameValueEl = field("user-picker-name-value");
const userPickerNameInput = field("user-picker-name");
const userPickerColorsEl = field("user-picker-colors");
const userPickerCreateBtn = field("user-picker-create");
const userPickerAddBackBtn = field("user-picker-add-back");
const userPickerPreviewEl = field("user-picker-avatar-preview");
const userPickerErrorEl = field("user-picker-error");
const switchUserBtn = field("switch-user");
const storedUserList = RetroNav.normalizeUsers(readStore("retro-hub.users", []), colors.length);
// Not readStore: a stored 0 (the first user) is falsy and
// would read as missing there. Presence of the key is what
// marks a later run, whatever index it holds.
let hadCurrentUser = false;
try { hadCurrentUser = localStorage.getItem("retro-hub.current-user") !== null; } catch (e) { /* storage off: no startup picker */ }
const userList = storedUserList.length ? storedUserList
  : [{ name: savedProfile.name || t("settings.profile.defaultName"), color: savedProfile.color || 0 }];
let currentUserIndex = RetroNav.clampedUserIndex(readStore("retro-hub.current-user", 0), userList.length);
userList[currentUserIndex] = { name: savedProfile.name || t("settings.profile.defaultName"), color: savedProfile.color || 0 };
let userPickerOpen = false;
let userPickerView = "list";
let pickerColor = 0;
let userPickerReturnEl = null;

function persistUsers() {
  writeStore("retro-hub.users", userList);
  writeStore("retro-hub.current-user", currentUserIndex);
}
persistUsers();

function applyCurrentUser() {
  const user = userList[currentUserIndex];
  savedProfile.name = user.name;
  savedProfile.color = user.color;
  draftProfile.name = user.name;
  draftProfile.color = user.color;
  profileInput.value = user.name;
  writeStore("retro-hub.profile", savedProfile);
  persistUsers();
  drawProfile();
  syncRows();
}

function renderUserPicker() {
  // Only the user cards re-render; the Add user card stays put
  // at the end of the same row (v3 picker sheet).
  userPickerRowsEl.querySelectorAll("[data-user-index]").forEach((btn) => btn.remove());
  userList.forEach((user, i) => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "option-row";
    btn.dataset.userIndex = String(i);
    const disc = document.createElement("span");
    disc.className = "user-initial";
    disc.setAttribute("aria-hidden", "true");
    disc.style.setProperty("--user-color", (colors[user.color] || colors[0])[1]);
    disc.textContent = (Array.from((user.name || "").trim())[0] || "?").toUpperCase();
    const name = document.createElement("span");
    name.className = "user-name";
    name.textContent = user.name;
    const meta = document.createElement("span");
    meta.className = "option-count";
    meta.textContent = i === currentUserIndex ? t("userPicker.lastUsed") : "";
    btn.append(disc, name, meta);
    btn.addEventListener("click", () => chooseUser(i));
    userPickerRowsEl.insertBefore(btn, userPickerAddBtn);
  });
}

function userPickerFocusable() {
  if (userPickerView === "add") {
    return [userPickerNameEditBtn, ...userPickerColorsEl.querySelectorAll("button"), userPickerCreateBtn, userPickerAddBackBtn];
  }
  return [...userPickerRowsEl.querySelectorAll("button"), userPickerAddBtn];
}

function moveUserPickerFocus(dir) {
  playUiSound("move");
  const items = userPickerFocusable();
  const next = RetroNav.menuRowAfter(items.indexOf(document.activeElement), dir, items.length);
  if (next >= 0) items[next].focus();
}

function showUserPickerView(view) {
  userPickerView = view;
  userPickerListViewEl.hidden = view !== "list";
  userPickerAddViewEl.hidden = view !== "add";
}

function openUserPicker(returnEl) {
  if (userPickerOpen) return;
  // A modal owns Esc/B now: drop any back step queued during a
  // screen transition (#108), or its replay would close this
  // dialog unasked.
  pendingBack = false;
  userPickerReturnEl = returnEl || null;
  renderUserPicker();
  showUserPickerView("list");
  userPickerEl.hidden = false;
  userPickerOpen = true;
  const current = userPickerRowsEl.querySelector('[data-user-index="' + currentUserIndex + '"]')
    || userPickerRowsEl.firstElementChild;
  (current || userPickerAddBtn).focus();
}

function closeUserPicker() {
  if (!userPickerOpen) return;
  userPickerOpen = false;
  userPickerEl.hidden = true;
  const back = userPickerReturnEl;
  userPickerReturnEl = null;
  if (back && document.contains(back)) {
    back.focus();
    // A click's own focus step can land after this handler and
    // steal focus back to the (now hidden) row; re-focus on the
    // next frame so closing always lands where it opened from.
    requestAnimationFrame(() => { if (document.contains(back)) back.focus(); });
  }
}

function backUserPicker() {
  playUiSound("back");
  if (userPickerView === "add") {
    showUserPickerView("list");
    userPickerAddBtn.focus();
    return;
  }
  closeUserPicker();
}

function chooseUser(index) {
  playUiSound("confirm");
  currentUserIndex = index;
  applyCurrentUser();
  closeUserPicker();
}

function markPickerColor() {
  userPickerColorsEl.querySelectorAll("[data-picker-color]").forEach((btn) => {
    btn.setAttribute("aria-pressed", Number(btn.dataset.pickerColor) === pickerColor ? "true" : "false");
  });
  syncPickerPreview();
}

function syncPickerPreview() {
  const name = userPickerNameInput.value.trim();
  userPickerPreviewEl.textContent = name ? (Array.from(name)[0] || "?").toUpperCase() : "?";
  userPickerPreviewEl.style.setProperty("--user-color", (colors[pickerColor] || colors[0])[1]);
}

colors.forEach(([label, color], i) => {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "color-choice";
  btn.dataset.pickerColor = String(i);
  btn.setAttribute("aria-label", t("profile.color." + label.toLowerCase()));
  btn.setAttribute("aria-pressed", "false");
  const swatch = document.createElement("span");
  swatch.style.setProperty("--choice-color", color);
  swatch.setAttribute("aria-hidden", "true");
  btn.append(swatch);
  btn.addEventListener("click", () => {
    pickerColor = i;
    markPickerColor();
  });
  userPickerColorsEl.append(btn);
});

function syncPickerNameValue() {
  userPickerNameValueEl.textContent = userPickerNameInput.value.trim();
  userPickerErrorEl.textContent = "";
  syncPickerPreview();
}

userPickerNameInput.addEventListener("input", syncPickerNameValue);
userPickerNameEditBtn.addEventListener("click", () => openOsk(userPickerNameInput, userPickerNameEditBtn));
userPickerAddBtn.addEventListener("click", () => {
  playUiSound("confirm");
  pickerColor = (currentUserIndex + 1) % colors.length;
  markPickerColor();
  userPickerNameInput.value = "";
  syncPickerNameValue();
  showUserPickerView("add");
  userPickerNameEditBtn.focus();
});
userPickerAddBackBtn.addEventListener("click", backUserPicker);
userPickerCreateBtn.addEventListener("click", () => {
  const next = RetroNav.withUserAdded(userList, userPickerNameInput.value, pickerColor, colors.length);
  if (!next) {
    playUiSound("back");
    userPickerErrorEl.textContent = userPickerNameInput.value.trim() ? t("userPicker.error.duplicate") : t("userPicker.error.empty");
    userPickerNameEditBtn.focus();
    return;
  }
  userList.splice(0, userList.length, ...next);
  chooseUser(userList.length - 1);
});
switchUserBtn.addEventListener("click", () => openUserPicker(switchUserBtn));

// ---- Avatar quick menu (v3 rounds 5/6/10) ----
// The round avatar opens this card instead of jumping straight
// into Profile. Every action lands on a screen that already
// exists: Profile/Settings/Storage/Server open the settings
// screen on that pane, Switch user opens the picker above, and
// Refresh library runs the same refresh as R. Nothing new is
// sent anywhere; closing returns focus to the avatar.
let quickOpen = false;

function moveQuickFocus(dir) {
  playUiSound("move");
  const next = RetroNav.menuRowAfter(quickActions.indexOf(document.activeElement), dir, quickActions.length);
  if (next >= 0) quickActions[next].focus();
}

function openQuickProfile() {
  if (quickOpen) return;
  // Reachable from the home screens and from the first-access pairing
  // screen (unpaired only: it is the keyboard/gamepad-free way to
  // Settings for servers with pairing turned off).
  const pairingOk = currentScreen === "pairing" && !paired;
  if (busy || playing || optionsOpen || downloadsOpen || userPickerOpen || cacheOpen || osk.open
    || letterSheetOpen || noticeActive || !launchViewEl.hidden || (!isHome(currentScreen) && !pairingOk)) return;
  quickOpen = true;
  quickProfileEl.hidden = false;
  profileBtn.setAttribute("aria-expanded", "true");
  quickActions[0].focus();
  rise(quickProfileEl, -8, 180);
}

function closeQuickProfile(restoreFocus = true) {
  if (!quickOpen) return;
  quickOpen = false;
  quickProfileEl.hidden = true;
  profileBtn.setAttribute("aria-expanded", "false");
  if (restoreFocus) profileBtn.focus();
}

function quickAction(kind) {
  playUiSound("confirm");
  closeQuickProfile(false);
  if (kind === "profile") openMenu("profile");
  else if (kind === "storage") {
    openMenu("settings");
    setCategory("storage", false);
    focusFirstRow();
  } else if (kind === "server") {
    openMenu("settings");
    focusFirstRow();
  } else if (kind === "switch-user") openUserPicker(profileBtn);
  else if (kind === "refresh") { void refreshGames(); }
  else openMenu("settings");
}

quickActions.forEach((btn) => {
  btn.addEventListener("click", () => quickAction(btn.dataset.profileAction));
  btn.addEventListener("mouseenter", () => btn.focus());
});

document.addEventListener("click", (event) => {
  if (!quickOpen) return;
  if (quickProfileEl.contains(event.target) || profileBtn.contains(event.target)) return;
  closeQuickProfile(false);
});

function maybeShowUserPickerAtStartup() {
  // Later runs go straight to the picker (last user remembered
  // from a previous run); the first run keeps today's pairing
  // flow untouched, and a notice screen (unpaired/unreachable)
  // is never covered by the picker.
  if (!hadCurrentUser || userPickerOpen || noticeActive || quickOpen) return;
  openUserPicker(null);
}

// ---- Background music (issue #28) ----
//
// One looping CC0 track per system room (RetroNav.MUSIC_TRACKS,
// files in audio/). Two <audio> elements trade places for the
// ~600 ms crossfade when the room changes. Nothing plays before
// the first input (autoplay policy) and nothing plays while a
// game is launching or running: play() suspends the music, a
// failed launch brings it back, and refocusing the client window
// after a game brings it back too. While Settings is open the
// draft values preview live; leaving without saving restores the
// saved ones (syncMusic reads savedProfile off the home screens).
const MUSIC_CROSSFADE_MS = 600;
const musicEls = [field("music-a"), field("music-b")];
let musicActiveEl = musicEls[0];
let musicTrack = null; // system id loaded on musicActiveEl
let musicUnlocked = false;
let musicGameSuspended = false;
let musicRoom = null; // last home room; Settings keeps playing it
// Issue #161: false when the Rust config probe says GStreamer audio
// plugins are missing (e.g. a Linux install without the bundled or
// system plugins). Music and UI sounds then stay silent instead of
// making WebKitGTK initialize a missing audio sink and lose its web
// process (blank window).
let audioAvailable = true;
function disableAudio() {
  audioAvailable = false;
  musicEls.forEach((el) => {
    try {
      el.pause();
      el.removeAttribute("src");
      el.load();
    } catch (e) { /* media element already unavailable */ }
  });
  if (uiAudioCtx) {
    try { uiAudioCtx.close(); } catch (e) { /* already closed */ }
    uiAudioCtx = null;
  }
}
musicEls.forEach((el) => {
  el.addEventListener("error", () => { if (el.getAttribute("src")) disableAudio(); });
});

function musicSettingsNow() {
  return currentScreen === "settings" ? draftProfile : savedProfile;
}

function musicRoomNow() {
  if (currentScreen === "library") return activeSystem;
  if (currentScreen === "systems") {
    const sys = systems[sysIndex];
    return sys ? sys.id : null;
  }
  return musicRoom;
}

function fadeMusicTo(el, target, done) {
  if (el._musicFade) cancelAnimationFrame(el._musicFade);
  const from = el.volume;
  const started = performance.now();
  const step = (now) => {
    const t = Math.min(1, (now - started) / MUSIC_CROSSFADE_MS);
    el.volume = Math.max(0, Math.min(1, from + (target - from) * t));
    if (t < 1) el._musicFade = requestAnimationFrame(step);
    else { el._musicFade = null; if (done) done(); }
  };
  el._musicFade = requestAnimationFrame(step);
}

function playMusicEl(el) {
  if (!audioAvailable) return;
  // A rejected play() (autoplay policy, missing file) just stays
  // paused; the next syncMusic() retries when something can change.
  try {
    const pending = el.play();
    if (pending && pending.catch) pending.catch(() => {});
  } catch (e) { /* keep the library interactive */ }
}

function syncMusic() {
  if (!audioAvailable) return;
  const room = musicRoomNow();
  if (room) musicRoom = room;
  const gain = RetroNav.musicGain(musicSettingsNow());
  const want = musicUnlocked && !musicGameSuspended && gain > 0
    && RetroNav.musicTrackFor(room) ? room : null;
  if (want === musicTrack) {
    if (want) {
      // Retry play() on every sync (L2), but only re-ramp the volume
      // when it is not already at the target (sync runs per input).
      if (musicActiveEl.paused) playMusicEl(musicActiveEl);
      if (Math.abs(musicActiveEl.volume - gain) > 0.01) fadeMusicTo(musicActiveEl, gain);
    }
    return;
  }
  const outgoing = musicActiveEl;
  if (want) {
    const incoming = outgoing === musicEls[0] ? musicEls[1] : musicEls[0];
    try {
      incoming.src = RetroNav.musicTrackFor(want);
      incoming.volume = 0;
    } catch (e) {
      disableAudio();
      return;
    }
    playMusicEl(incoming);
    fadeMusicTo(incoming, gain);
    musicActiveEl = incoming;
  }
  musicTrack = want;
  if (outgoing.src) fadeMusicTo(outgoing, 0, () => outgoing.pause());
}

function unlockMusic() {
  // No early return (#33 L2): a gamepad press unlocks the flag but
  // is not a trusted autostart gesture everywhere, so every trusted
  // input (keydown/pointerdown, and pad input via pollGamepad)
  // re-runs syncMusic and retries play() until it actually starts.
  musicUnlocked = true;
  syncMusic();
}
window.addEventListener("keydown", unlockMusic);
window.addEventListener("pointerdown", unlockMusic);

// ---- Synthesized interface sounds (issue #98) ----
//
// Short Web Audio clicks (RetroNav.UI_SOUND_SPECS), no audio files.
// playUiSound checks the tested gate before it creates anything:
// the profile setting must be on (draft while Settings is open,
// like the music preview) and audio must already be unlocked by a
// first input, so the very first keypress stays silent and nothing
// sounds before any input at all. A suspended context is resumed
// on each click; failures stay silent.
let uiAudioCtx = null;
function playUiSound(kind) {
  if (!audioAvailable) return false;
  const spec = RetroNav.uiSoundSpec(kind);
  if (!spec || !RetroNav.uiSoundAllowed(musicSettingsNow(), musicUnlocked)) return false;
  const AC = window.AudioContext || window.webkitAudioContext;
  if (!AC) return false;
  try {
    if (!uiAudioCtx) uiAudioCtx = new AC();
    if (uiAudioCtx.state === "suspended") {
      const resumed = uiAudioCtx.resume();
      if (resumed && resumed.catch) resumed.catch(() => {});
    }
    const t0 = uiAudioCtx.currentTime;
    for (const tone of spec) {
      const osc = uiAudioCtx.createOscillator();
      const gain = uiAudioCtx.createGain();
      osc.type = "sine";
      osc.frequency.value = tone.freq;
      const start = t0 + tone.delayMs / 1000;
      const end = start + tone.durationMs / 1000;
      gain.gain.setValueAtTime(0.0001, start);
      gain.gain.exponentialRampToValueAtTime(tone.gain, start + 0.008);
      gain.gain.exponentialRampToValueAtTime(0.0001, end);
      osc.connect(gain);
      gain.connect(uiAudioCtx.destination);
      osc.start(start);
      osc.stop(end + 0.02);
    }
    return true;
  } catch (e) {
    return false;
  }
}

field("music-toggle").addEventListener("click", () => {
  draftProfile.musicOn = !draftProfile.musicOn;
  syncRows();
  setDirty(hasConfigDraft() || hasProfileDraft());
  syncMusic();
});
field("music-volume-btn").addEventListener("click", () => {
  draftProfile.musicVolume = RetroNav.nextVolumeStep(draftProfile.musicVolume);
  syncRows();
  setDirty(hasConfigDraft() || hasProfileDraft());
  syncMusic();
});
field("ui-sounds-toggle").addEventListener("click", () => {
  draftProfile.uiSoundsOn = !draftProfile.uiSoundsOn;
  syncRows();
  setDirty(hasConfigDraft() || hasProfileDraft());
  // Turning them on previews the confirm click; off stays silent.
  if (draftProfile.uiSoundsOn) playUiSound("confirm");
});
// In-app language choice (#171): applies right away and is remembered
// for the next start (i18n.js stores it under retro-hub.language).
field("language-toggle").addEventListener("click", () => {
  playUiSound("confirm");
  const next = (window.RetroI18n && RetroI18n.lang === "pt-BR") ? "en" : "pt-BR";
  setAppLanguage(next);
});

// Save bar visibility (#183): Storage and Profile own editable drafts;
// Server only while unpaired (there the address row is editable);
// About has no editable fields. The v3 chip stays hidden when clean,
// shows "Unsaved" while editing and "Saved" for 2.5 s after saving.
function paneHasSave(category) {
  if (category === "server") return !isPaired;
  return category === "storage" || category === "profile";
}
function syncSaveBar() {
  const show = paneHasSave(menuCategory);
  if (saveBar) saveBar.hidden = !show;
  const key = saveState.dataset.dirty || "saved";
  const dirty = key === "unsaved";
  const savedFlash = (key === "saved" || key === "profileSaved") && Date.now() < saveChipUntil;
  saveState.hidden = !show || (!dirty && !savedFlash);
}
function flashSavedChip() {
  saveChipUntil = Date.now() + 2500;
  clearTimeout(saveChipTimer);
  saveChipTimer = setTimeout(() => {
    saveChipTimer = 0;
    saveChipUntil = 0;
    syncSaveBar();
  }, 2600);
  syncSaveBar();
}

function setDirty(value, stateKey) {
  const key = stateKey || (value ? "unsaved" : "saved");
  saveState.dataset.dirty = key;
  saveState.textContent = t("settings." + key);
  saveState.dataset.good = key === "saved" ? "true" : "false";
  if (key === "unsaved") saveChipUntil = 0;
  syncSaveBar();
}

function hasConfigDraft() {
  return formInputs.some(el => el !== profileInput && el.dataset.changed === "true");
}

function hasProfileDraft() {
  return profileInput.value.trim() !== savedProfile.name
    || draftProfile.color !== savedProfile.color
    || draftProfile.avatar !== savedProfile.avatar
    || draftProfile.musicOn !== savedProfile.musicOn
    || draftProfile.musicVolume !== savedProfile.musicVolume
    || draftProfile.uiSoundsOn !== savedProfile.uiSoundsOn;
}

function formatCache(value) {
  const mb = Number(value);
  if (!mb) return t("settings.unlimited");
  return mb % 1024 === 0 ? mb / 1024 + " GB" : mb + " MB";
}

function syncRows() {
  const url = field("server-url").value;
  const path = field("xenia-path").value;
  const values = {
    "server-url": url || t("settings.enterAddress"),
    "xenia-path": path ? path.split(/[\\/]/).at(-1) : t("settings.automatic"),
    "cache-limit": formatCache(field("cache-limit").value),
    "profile-input": profileInput.value.trim() || t("settings.profile.defaultName"),
    "music-on": draftProfile.musicOn ? t("settings.on") : t("settings.off"),
    "music-volume": draftProfile.musicVolume + "%",
    "ui-sounds-on": draftProfile.uiSoundsOn ? t("settings.on") : t("settings.off")
  };
  menu.querySelectorAll("[data-value]").forEach(el => { el.textContent = values[el.dataset.value]; });
  field("server-paired-url").textContent = url || "—";
  drawProfile();
  paintLanguageRow();
}

// Settings > Server (issue #158): paired is the normal state: the
// server is read-only and re-pairing lives inside the collapsed
// Advanced fold. No pairing fields or pair button live in Settings;
// when unpaired the pane only points back to the pairing screen.
function renderMenuConfig(config) {
  isPaired = Boolean(config.hasToken);
  const stamp = field("pair-state");
  stamp.textContent = t(isPaired ? "settings.paired" : "settings.notPaired");
  stamp.dataset.good = isPaired ? "true" : "false";
  field("server-paired-rows").hidden = !isPaired;
  field("server-unpaired-rows").hidden = isPaired;
  field("server-advanced").hidden = !isPaired;
  if (!isPaired) {
    field("advanced-toggle").setAttribute("aria-expanded", "false");
    field("advanced-server").hidden = true;
  }
  const folder = field("cache-dir");
  folder.textContent = config.cacheDir || t("common.unavailable");
  folder.title = folder.textContent;
  syncRows();
  syncSaveBar();
}

function menuFeedback(message, error = false) {
  menuHelp.textContent = message;
  menuHelp.dataset.error = error ? "true" : "false";
}

function setCategory(category, animate = true) {
  const previous = menuCategory;
  menuCategory = category;
  categories.forEach(btn => {
    if (btn.dataset.category === category) btn.setAttribute("aria-current", "true");
    else btn.removeAttribute("aria-current");
  });
  let currentPane;
  menuPanes.forEach(pane => {
    pane.hidden = pane.dataset.pane !== category;
    if (!pane.hidden) currentPane = pane;
  });
  field("panel-profile").textContent = menuMode === "profile" ? t("settings.appearance.title") : t("settings.profile.title");
  paintLanguageRow();
  syncSaveBar();
  menuFeedback(menuError?.category === category ? menuError.text : "", menuError?.category === category);
  if (currentScreen === "settings") {
    paintBackdrop();
    if (animate && previous !== category) rise(currentPane, 10, 240);
  }
}

function openMenu(mode = "settings") {
  if (busy) return;
  // The launch view is modal while it is up (#94 QA): no screen may
  // open underneath it, whatever input asked (Tab, pad Menu, click).
  if (RetroNav.settingsBlockedByLaunch(!launchViewEl.hidden)) return;
  if (optionsOpen) return;
  if (isHome(currentScreen)) menuOrigin = topIndex() >= 0 ? document.activeElement : null;
  // Unpaired: Settings is only reachable from the pairing screen (avatar
  // menu) and Back returns there, never to an empty home (#158).
  else if (currentScreen === "pairing" && !paired) { menuOrigin = null; panelFrom = "pairing"; }
  // Music drafts start from the saved values each time the menu opens.
  draftProfile.musicOn = savedProfile.musicOn;
  draftProfile.musicVolume = savedProfile.musicVolume;
  draftProfile.uiSoundsOn = savedProfile.uiSoundsOn;
  syncRows(); // rows must show the reset draft, not a stale unsaved one (#33 L1)
  menuMode = mode;
  menu.dataset.menuMode = mode;
  menuTitle.textContent = mode === "profile" ? t("settings.profileTitle") : t("settings.title");
  menuNav.hidden = mode === "profile";
  menu.querySelector(".profile-identity").hidden = mode !== "profile";
  saveButton.textContent = mode === "profile" ? t("settings.saveProfile") : t("settings.save");
  setCategory(mode === "profile" || mode === "about" ? mode : "server", false);
  showScreen("settings", "deeper");
}

function activeCategory() {
  return categories.find(btn => btn.dataset.category === menuCategory);
}

function focusFirstRow() {
  panelButtons()[0].focus();
}

function panelButtons() {
  const pane = menuPanes.find(el => !el.hidden);
  const activeOptions = group => group.querySelector('[aria-pressed="true"]') || group.querySelector("button");
  // Buttons inside a collapsed fold are not reachable until opened.
  const rows = [...pane.querySelectorAll("button:not(:disabled):not([data-profile-key])")]
    .filter((el) => !el.closest("[hidden]"));
  pane.querySelectorAll('[role="group"]').forEach(group => rows.push(activeOptions(group)));
  if (saveBar && !saveBar.hidden && !saveButton.disabled) rows.push(saveButton);
  return rows;
}

function movePanel(dir) {
  playUiSound("move");
  const at = document.activeElement;
  const menuIndex = categories.indexOf(at);
  const delta = dir === "up" || dir === "left" ? -1 : 1;
  if (menuIndex !== -1) {
    if (dir === "right") focusFirstRow();
    if (dir === "up" || dir === "down") categories[RetroNav.clampIndex(menuIndex + delta, categories.length)].focus();
    return;
  }

  const group = at.dataset.profileKey ? at.parentElement : null;
  if (dir === "left" || dir === "right") {
    if (group) {
      const options = [...group.children];
      const next = options[options.indexOf(at) + delta];
      if (next) { next.focus(); return; }
    }
    if (dir === "left" && !menuNav.hidden) activeCategory().focus();
    return;
  }
  const positions = panelButtons();
  const index = group ? positions.findIndex(btn => btn.parentElement === group) : positions.indexOf(at);
  const next = positions[RetroNav.clampIndex(index < 0 ? 0 : index + delta, positions.length)];
  if (next) next.focus();
}

function chooseControl(event) {
  if (!cacheOpen) return false;
  const dir = event.key;
  if (dir === "Tab") return trapDialog(event, cacheOptions);
  if (dir === "Escape") { event.preventDefault(); closeCache(); return true; }
  if (dir.startsWith("Arrow")) {
    event.preventDefault();
    moveCache(dir.slice(5).toLowerCase());
  }
  return true;
}

function moveCache(dir) {
  playUiSound("move");
  const delta = dir === "left" || dir === "up" ? -1 : 1;
  const i = cacheOptions.indexOf(document.activeElement);
  cacheOptions[RetroNav.clampIndex(i + delta, cacheOptions.length)].focus();
}

function trapDialog(event, items) {
  event.preventDefault();
  const i = items.indexOf(document.activeElement);
  items[(i + (event.shiftKey ? -1 : 1) + items.length) % items.length].focus();
  if (osk.open) {
    osk.row = osk.rows.findIndex(row => row.some(key => key.el === document.activeElement));
    osk.col = osk.rows[osk.row].findIndex(key => key.el === document.activeElement);
  }
  return true;
}


// Letter index sheet (issue #93, #79 slice 4): jump to the
// first game of a letter in the open library. Pure decisions
// (visibility at 8+, present letters, first index, grid moves)
// live in RetroNav; this owns the DOM and events.
let letterSheetOpen = false;
let letterFocusIdx = 0;
let letterEnabled = [];
const LETTER_COLS = 7;

function syncLetterLegend() {
  if (legendLettersEl) {
    legendLettersEl.hidden = !(currentScreen === "library" && RetroNav.letterIndexVisible(currentGames.length));
  }
}

function openLetterSheet() {
  // The modal launch view (#94) blocks this sheet too: it stays up
  // through the steps (playing) and the failure phase (not playing),
  // and this sheet would otherwise cover it (z-index 50 over 40).
  if (letterSheetOpen || downloadsOpen || optionsOpen || busy || playing || noticeActive || cacheOpen || osk.open || userPickerOpen || quickOpen
    || RetroNav.settingsBlockedByLaunch(!launchViewEl.hidden)) return;
  if (currentScreen !== "library" || !RetroNav.letterIndexVisible(currentGames.length)) return;
  const present = new Set(RetroNav.presentLetters(currentGames));
  letterEnabled = RetroNav.LETTER_KEYS.map((k) => present.has(k));
  letterGridEl.replaceChildren();
  RetroNav.LETTER_KEYS.forEach((key, idx) => {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "letter-key";
    b.textContent = key;
    b.disabled = !letterEnabled[idx];
    b.setAttribute("aria-label", key === "#"
      ? t("letter.jumpHashAria")
      : t("letter.jumpAria", { letter: key }));
    b.addEventListener("click", () => { if (letterSheetOpen) jumpToLetter(idx); });
    b.addEventListener("focus", () => { letterFocusIdx = idx; });
    b.addEventListener("mouseenter", () => { if (!b.disabled) b.focus(); });
    letterGridEl.appendChild(b);
  });
  letterSubEl.textContent = countText(currentGames.length);
  const cur = currentGames[focusedIndex];
  let start = cur ? RetroNav.LETTER_KEYS.indexOf(RetroNav.letterOfTitle(cur.title)) : 0;
  if (start < 0 || !letterEnabled[start]) start = letterEnabled.indexOf(true);
  letterFocusIdx = Math.max(0, start);
  letterSheetEl.hidden = false;
  letterSheetOpen = true;
  const first = letterGridEl.children[letterFocusIdx];
  if (first) first.focus();
}

function closeLetterSheet() {
  if (!letterSheetOpen) return;
  letterSheetOpen = false;
  letterSheetEl.hidden = true;
  // Issue #102 Low 3: Esc/B used to strand focus on body once
  // the focused sheet key hid. Return it to the focused game.
  const box = gamesList.children[RetroNav.clampIndex(focusedIndex, currentGames.length)];
  if (box) box.focus({ preventScroll: true });
}

function jumpToLetter(idx) {
  playUiSound("confirm");
  const gi = RetroNav.firstIndexForLetter(currentGames, RetroNav.LETTER_KEYS[idx]);
  if (gi >= 0) selectGame(gi, true);
  closeLetterSheet();
}

function moveLetterFocus(dir) {
  playUiSound("move");
  letterFocusIdx = RetroNav.moveLetterGrid(letterFocusIdx, dir, LETTER_COLS, letterEnabled);
  const b = letterGridEl.children[letterFocusIdx];
  if (b) b.focus();
}

if (legendLettersEl) legendLettersEl.addEventListener("click", () => openLetterSheet());

// Downloads screen (issue #104): the Rust job registry rendered
// as a sheet. Y opens it from a home screen; A/Enter pauses or
// resumes the focused job, X cancels it (keeping the partial
// download) or clears a finished entry, B/Esc goes back. The
// screen never deletes a file. Pure state/action decisions
// live in RetroNav (downloadActionFor et al.).
let downloadsOpen = false;
let downloadsJobs = [];
let downloadsFocusIdx = 0;
let downloadsOrigin = null;
let downloadsLastRefreshAt = 0;
let downloadsRefreshTimer = null;
let downloadsRefreshGeneration = 0;
const DOWNLOAD_ICONS = {
  waiting: '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/></svg>',
  downloading: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4v10m-4-3.5 4 4 4-4M5 19h14"/></svg>',
  paused: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M9 5v14M15 5v14"/></svg>',
  cancelled: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 6l12 12M18 6 6 18"/></svg>',
  done: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>',
  failed: '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 4 21.5 20h-19z"/><path d="M12 10v4.5m0 3h.01"/></svg>',
};

function downloadSubline(job) {
  if (job.state === "done") return t("downloads.sub.done", { size: formatSize(job.totalBytes) });
  if (job.state === "failed") {
    if (window.RetroI18n && RetroI18n.lang !== "pt-BR") return job.error || t("downloads.sub.failed");
    return job.error === "download interrupted: connection closed"
      ? t("downloads.error.interrupted")
      : t("downloads.sub.failed");
  }
  if (job.state === "waiting") {
    return job.totalBytes > 0
      ? t("downloads.sub.waiting", { size: formatSize(job.totalBytes) })
      : t("downloads.sub.waitingNoSize");
  }
  if (job.totalBytes > 0) {
    const pct = Math.min(100, Math.round((100 * job.downloadedBytes) / job.totalBytes));
    return t("downloads.sub.progress", {
      done: formatSize(job.downloadedBytes),
      total: formatSize(job.totalBytes),
      pct,
    });
  }
  return RetroNav.downloadStateLabel(job.state) || job.state;
}

function renderDownloads() {
  downloadsListEl.replaceChildren();
  downloadsEmptyEl.hidden = downloadsJobs.length > 0;
  downloadsSubEl.textContent = RetroNav.downloadSummary(downloadsJobs);
  downloadsFocusIdx = RetroNav.clampIndex(downloadsFocusIdx, downloadsJobs.length);
  const focusWasInside = downloadsOpen && downloadsEl.contains(document.activeElement);
  downloadsJobs.forEach((job, idx) => {
    const label = RetroNav.downloadStateLabel(job.state) || job.state;
    const row = document.createElement("button");
    row.type = "button";
    row.className = "download-row";
    row.setAttribute("aria-label", job.title + ", " + label + ", " + downloadSubline(job));
    const icon = document.createElement("span");
    icon.className = "dl-icon";
    icon.setAttribute("aria-hidden", "true");
    icon.innerHTML = DOWNLOAD_ICONS[job.state] || DOWNLOAD_ICONS.downloading;
    const main = document.createElement("span");
    main.className = "dl-main";
    const title = document.createElement("span");
    title.className = "dl-title";
    title.textContent = job.title;
    const sub = document.createElement("span");
    sub.className = "dl-sub";
    sub.textContent = downloadSubline(job);
    main.append(title, sub);
    if (job.totalBytes > 0 && ["downloading", "paused", "cancelled"].includes(job.state)) {
      const bar = document.createElement("span");
      bar.className = "dl-bar";
      bar.style.display = "block";
      bar.setAttribute("aria-hidden", "true");
      const fill = document.createElement("span");
      fill.style.width = Math.min(100, Math.max(0, Math.round((100 * job.downloadedBytes) / job.totalBytes))) + "%";
      bar.appendChild(fill);
      main.appendChild(bar);
    }
    const state = document.createElement("span");
    state.className = "dl-state";
    state.textContent = label;
    row.append(icon, main, state);
    row.addEventListener("focus", () => { downloadsFocusIdx = idx; });
    row.addEventListener("mouseenter", () => row.focus());
    row.addEventListener("click", () => {
      downloadsFocusIdx = idx;
      void downloadsAction("primary");
    });
    downloadsListEl.appendChild(row);
  });
  const row = downloadsListEl.children[downloadsFocusIdx];
  if (row && (focusWasInside || document.activeElement === document.body)) {
    row.focus({ preventScroll: true });
  }
}

// Progress events arrive per megabyte (issue #108): refresh the
// open Downloads screen at most once per throttle window, with
// one trailing refresh so the final state still lands.
function scheduleDownloadsRefresh() {
  const now = Date.now();
  if (RetroNav.downloadRefreshDue(downloadsLastRefreshAt, now)) {
    downloadsLastRefreshAt = now;
    void refreshDownloads();
    return;
  }
  if (downloadsRefreshTimer !== null) return;
  downloadsRefreshTimer = setTimeout(() => {
    downloadsRefreshTimer = null;
    if (!downloadsOpen) return;
    downloadsLastRefreshAt = Date.now();
    void refreshDownloads();
  }, RetroNav.DOWNLOAD_REFRESH_MS);
}

async function refreshDownloads() {
  downloadsLastRefreshAt = Date.now();
  // Generation guard (#114 QA Low): the throttle can start a
  // second refresh while one is in flight; an older response
  // landing last must not overwrite the newer state.
  const generation = ++downloadsRefreshGeneration;
  try {
    const jobs = (await invoke("list_downloads")) || [];
    if (generation !== downloadsRefreshGeneration) return;
    downloadsJobs = jobs;
    downloadsErrorEl.hidden = true;
  } catch (e) {
    if (generation !== downloadsRefreshGeneration) return;
    downloadsErrorEl.textContent = String(e);
    downloadsErrorEl.hidden = false;
  }
  renderDownloads();
}

async function openDownloads() {
  // Downloads stays reachable while Play is preparing/downloading
  // (#175): the dialog stacks above the launch view so pause/cancel
  // are never locked behind it.
  if (downloadsOpen || optionsOpen || busy || noticeActive || cacheOpen || osk.open
    || letterSheetOpen || quickOpen) return;
  if (!isHome(currentScreen)) return;
  downloadsOrigin = document.activeElement;
  downloadsOpen = true;
  downloadsEl.hidden = false;
  downloadsErrorEl.hidden = true;
  downloadsFocusIdx = 0;
  await refreshDownloads();
  const first = downloadsListEl.children[0];
  if (first) first.focus();
  else downloadsEl.querySelector(".downloads-panel").focus();
}

function closeDownloads() {
  if (!downloadsOpen) return;
  downloadsOpen = false;
  downloadsEl.hidden = true;
  if (downloadsRefreshTimer !== null) {
    clearTimeout(downloadsRefreshTimer);
    downloadsRefreshTimer = null;
  }
  // The launch view may still be running under the closed dialog:
  // return focus to its visible action (or failure Retry), never to
  // the shelf hidden behind it (#175).
  if (!launchViewEl.hidden) {
    const target = launchFailureOpen
      ? launchRetryBtn
      : (!launchCancelBtn.hidden && !launchCancelBtn.disabled ? launchCancelBtn : null);
    if (target) target.focus({ preventScroll: true });
    else if (document.activeElement && document.activeElement.blur) document.activeElement.blur();
    downloadsOrigin = null;
    return;
  }
  // Focus restore, letter-sheet style (issue #108): back to the
  // focused shelf item / system tile. The recorded origin is
  // often body itself (arrow-key play never moves DOM focus to
  // the box), and focusing body would strand Esc/B there.
  const homeList = currentScreen === "library" ? gamesList : systemsList;
  const homeIdx = currentScreen === "library" ? focusedIndex : sysIndex;
  const box = homeList.children[RetroNav.clampIndex(homeIdx, homeList.children.length)];
  if (box) {
    box.focus({ preventScroll: true });
    downloadsOrigin = null;
    return;
  }
  const origin = downloadsOrigin;
  downloadsOrigin = null;
  if (origin && origin !== document.body && document.contains(origin) && !origin.closest("[hidden]")) {
    origin.focus({ preventScroll: true });
  }
}

async function downloadsAction(kind) {
  const job = downloadsJobs[downloadsFocusIdx];
  if (!job) return;
  const action = RetroNav.downloadActionFor(job.state, kind);
  if (!action) return;
  playUiSound("confirm");
  try {
    downloadsErrorEl.hidden = true;
    if (action === "pause") await invoke("pause_download", { gameId: job.gameId });
    else if (action === "resume") await invoke("resume_download", { gameId: job.gameId });
    else if (action === "cancel") await invoke("cancel_download", { gameId: job.gameId });
    else if (action === "clear") await invoke("clear_download", { gameId: job.gameId });
  } catch (e) {
    downloadsErrorEl.textContent = String(e);
    downloadsErrorEl.hidden = false;
  }
  await refreshDownloads();
}

function moveDownloadsFocus(dir) {
  if (!downloadsJobs.length) return;
  playUiSound("move");
  downloadsFocusIdx = RetroNav.move(downloadsFocusIdx, dir, downloadsJobs.length);
  const row = downloadsListEl.children[downloadsFocusIdx];
  if (row) row.focus();
}

// Game options sheet (issue #105, #79 slices 5+6): X on the
// focused game opens Play/Download, Saves (read-only),
// Information, and Remove from this device. Remove is enabled
// only for a downloaded copy that is not downloading, asks on
// a Keep-first confirmation, and deletes only the cached copy
// (Rust re-checks running/downloading and containment before
// deleting anything; saves are never touched by it).
let optionsOpen = false;
let optionsRemoveEnabled = false;
let removeConfirmOpen = false;
let removeConfirmBusy = false;
let optionsView = "menu";
let optionsGame = null;
let optionsReturnEl = null;

function ensureSavesLoaded(game) {
  if (!game || saveLists[game.id] !== undefined || savesLoading.has(game.id)) {
    return Promise.resolve(saveLists[game.id] || null);
  }
  savesLoading.add(game.id);
  return invoke("list_game_saves", { gameId: game.id }).then((list) => {
    const arr = Array.isArray(list) ? list : [];
    saveLists[game.id] = arr;
    saveCounts[game.id] = arr.length;
    savesLoading.delete(game.id);
    if (optionsOpen && optionsGame && optionsGame.id === game.id) {
      updateOptionsSavesCount();
      if (optionsView === "saves") renderSavesList(optionsGame);
      if (optionsView === "info") renderInfoView(optionsGame);
    }
    if (currentGames[focusedIndex] && currentGames[focusedIndex].id === game.id) renderFacts(game);
    return arr;
  }).catch(() => {
    // Unknown stays unknown: no count shown, empty list view.
    savesLoading.delete(game.id);
    return null;
  });
}

// Server versions for the Saves view (issue #6 history slice, #174):
// fetched for every game, including server-only ones, so a player can
// check cloud saves before downloading the game. Failures stay
// visible as an error line, never as empty.
function ensureVersionsLoaded(game) {
  if (!game || saveVersions[game.id] !== undefined || versionsLoading.has(game.id)) {
    return Promise.resolve(saveVersions[game.id] || null);
  }
  versionsLoading.add(game.id);
  return invoke("list_save_versions", { gameId: game.id }).then((list) => {
    saveVersions[game.id] = Array.isArray(list) ? list : [];
    delete saveVersionsError[game.id];
    versionsLoading.delete(game.id);
    if (optionsOpen && optionsGame && optionsGame.id === game.id && optionsView === "saves" && !restoreConfirmOpen) {
      renderVersions(game);
    }
    return saveVersions[game.id];
  }).catch((e) => {
    saveVersionsError[game.id] = String(e);
    versionsLoading.delete(game.id);
    if (optionsOpen && optionsGame && optionsGame.id === game.id && optionsView === "saves" && !restoreConfirmOpen) {
      renderVersions(game);
    }
    return null;
  });
}

function saveVersionWhen(version) {
  return saveDateText(version.playedUnix);
}

function saveVersionPc(version) {
  return version.isThisPc ? t("saves.thisPc") : t("saves.anotherPc");
}

function saveVersionSize(version) {
  const total = (version.files || []).reduce((sum, f) => sum + (f.sizeBytes || 0), 0);
  return total > 0 ? formatSize(total) : "";
}

function renderVersions(game) {
  const versions = game ? saveVersions[game.id] : undefined;
  const error = game ? saveVersionsError[game.id] : null;
  const here = !!game && (game.cached === true || game.id === startedId);
  savesVersionsListEl.replaceChildren();
  if (error) {
    savesVersionsErrorEl.textContent = t("saves.versionsError", { error });
    savesVersionsErrorEl.hidden = false;
  } else {
    savesVersionsErrorEl.textContent = "";
    savesVersionsErrorEl.hidden = true;
  }
  savesVersionsEmptyEl.hidden = !(versions && versions.length === 0 && !error);
  savesVersionsNoteEl.hidden = !(!here && versions && versions.length > 0 && !error);
  (versions || []).forEach((version) => {
    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = "option-row";
    btn.disabled = !here;
    const label = saveVersionWhen(version) + " · " + saveVersionPc(version);
    const ariaLabel = label + (saveVersionSize(version) ? ", " + saveVersionSize(version) : "");
    btn.setAttribute("aria-label", t("saves.restoreAria", { label: ariaLabel }));
    const text = document.createElement("span");
    text.textContent = label;
    btn.appendChild(text);
    const size = saveVersionSize(version);
    if (size) {
      const count = document.createElement("span");
      count.className = "option-count";
      count.textContent = size;
      btn.appendChild(count);
    }
    btn.addEventListener("click", () => openRestoreConfirm(version, btn));
    if (here) btn.addEventListener("mouseenter", () => btn.focus());
    savesVersionsListEl.appendChild(btn);
  });
  savesVersionsTitleEl.hidden = restoreConfirmOpen;
  // A late load landing while the player sits on body (the row
  // they were on was just replaced) puts focus on the first row.
  if (optionsView === "saves" && !restoreConfirmOpen && document.activeElement === document.body) {
    const first = savesVersionsListEl.querySelector("button:not(:disabled)");
    if (first) first.focus();
  }
}

// Restore confirmation (issue #6 history slice): Cancel holds
// the first focus. Only the Restore row invokes the Rust
// command, which backs up first, verifies the download, refuses
// while the game runs, and uploads the result as a new version.
function openRestoreConfirm(version, returnEl) {
  if (!optionsGame || restoreConfirmOpen || restoreBusy || !version) return;
  // A server-only game has no local cache target yet; Rust refuses
  // the restore, and the disabled rows + note explain why (#174).
  if (!(optionsGame.cached === true || optionsGame.id === startedId)) return;
  restoreTarget = version;
  restoreReturnEl = returnEl || null;
  savesRestoreSubEl.textContent = t("saves.restoreConfirm", {
    when: saveVersionWhen(version) + " · " + saveVersionPc(version),
  });
  savesRestoreConfirmEl.hidden = false;
  savesVersionsListEl.hidden = true;
  savesVersionsEmptyEl.hidden = true;
  savesVersionsErrorEl.hidden = true;
  restoreConfirmOpen = true;
  savesRestoreCancelBtn.focus();
}

function closeRestoreConfirm() {
  if (!restoreConfirmOpen) return;
  restoreConfirmOpen = false;
  restoreTarget = null;
  savesRestoreConfirmEl.hidden = true;
  savesVersionsListEl.hidden = false;
  // No re-render here: the row that opened the confirm is still
  // in the list, and replacing it would strand focus on body.
  const back = restoreReturnEl && document.contains(restoreReturnEl)
    ? restoreReturnEl
    : (savesVersionsListEl.querySelector("button:not(:disabled)") || savesBackBtn);
  restoreReturnEl = null;
  back.focus();
}

async function confirmRestore() {
  const game = optionsGame;
  const version = restoreTarget;
  if (!game || !version || !restoreConfirmOpen || restoreBusy) return;
  restoreBusy = true;
  savesRestoreBtn.disabled = true;
  savesRestoreCancelBtn.disabled = true;
  try {
    const outcome = await invoke("restore_save_version", {
      gameId: game.id,
      machineId: version.machineId,
      version: version.version,
    });
    // Local list and history changed: refetch both for this game.
    delete saveLists[game.id];
    delete saveVersions[game.id];
    restoreBusy = false;
    closeRestoreConfirm();
    ensureSavesLoaded(game);
    ensureVersionsLoaded(game);
    const restoredKey = !outcome || !outcome.uploaded
      ? "saves.restored.local"
      : outcome.isLatest ? "saves.restored.latest" : "saves.restored.newer";
    menuFeedback(t(restoredKey));
  } catch (e) {
    restoreBusy = false;
    savesRestoreBtn.disabled = false;
    savesRestoreCancelBtn.disabled = false;
    closeRestoreConfirm();
    saveVersionsError[game.id] = t("saves.restoreError", { error: String(e) });
    if (optionsGame && optionsGame.id === game.id) renderVersions(game);
    menuFeedback(t("saves.restoreFailed"), true);
  }
}

savesRestoreCancelBtn.addEventListener("click", () => { playUiSound("back"); closeRestoreConfirm(); });
savesRestoreBtn.addEventListener("click", () => { void confirmRestore(); });

function optionsFocusable() {
  if (optionsView === "saves") {
    if (restoreConfirmOpen) return [savesRestoreCancelBtn, savesRestoreBtn];
    return [...savesVersionsListEl.querySelectorAll("button:not(:disabled)")].concat(savesBackBtn);
  }
  if (optionsView === "info") return [infoBackBtn];
  // The Remove row joins the tab order only when enabled.
  return optionsRemoveEnabled
    ? [optPlayBtn, optSavesBtn, optInfoBtn, optRemoveBtn]
    : [optPlayBtn, optSavesBtn, optInfoBtn];
}

function moveOptionsFocus(dir) {
  playUiSound("move");
  const items = optionsFocusable();
  const next = RetroNav.menuRowAfter(items.indexOf(document.activeElement), dir, items.length);
  if (next >= 0) items[next].focus();
}

function showOptionsView(view) {
  optionsView = view;
  optionsMenuViewEl.hidden = view !== "menu";
  optionsSavesViewEl.hidden = view !== "saves";
  optionsInfoViewEl.hidden = view !== "info";
}

function updateOptionsSavesCount() {
  const list = optionsGame ? saveLists[optionsGame.id] : undefined;
  optSavesCountEl.textContent = list === undefined ? "" : String(list.length);
}

function openOptionsForFocused() {
  const game = currentGames[focusedIndex];
  if (!game || currentScreen !== "library" || busy || playing || noticeActive
    || cacheOpen || osk.open || letterSheetOpen || optionsOpen || downloadsOpen || userPickerOpen || quickOpen
    || RetroNav.settingsBlockedByLaunch(!launchViewEl.hidden)) return;
  optionsGame = game;
  optionsTitleEl.textContent = game.title;
  optionsSubEl.textContent = systemName(game.system_id) + " · " + formatSize(game.size_bytes);
  const here = game.cached === true || game.id === startedId;
  optPlayLabelEl.textContent = here ? t("library.action.play") : t("library.action.download");
  optPlayIconPlayEl.toggleAttribute("hidden", !here);
  optPlayIconDownEl.toggleAttribute("hidden", here);
  // Remove gate (frontend half): only a downloaded game can be removed,
  // so the row is hidden entirely on server-only games (no enabled-looking
  // dead row skipped by arrow keys, #176). A downloaded copy that is still
  // downloading stays visible but visibly disabled. A still-running
  // emulator is refused again in Rust, which owns the running registry.
  const job = downloadsJobs.find((j) => j.gameId === game.id);
  const downloading = job && (job.state === "waiting" || job.state === "downloading" || job.state === "paused");
  optionsRemoveEnabled = here && !downloading;
  optRemoveBtn.hidden = !here;
  optRemoveBtn.disabled = !optionsRemoveEnabled;
  updateOptionsSavesCount();
  showOptionsView("menu");
  optionsSheetEl.hidden = false;
  optionsOpen = true;
  optPlayBtn.focus();
  ensureSavesLoaded(game);
  ensureVersionsLoaded(game);
}

function closeOptionsSheet() {
  if (!optionsOpen) return;
  if (restoreConfirmOpen) { restoreConfirmOpen = false; restoreTarget = null; restoreBusy = false; savesRestoreConfirmEl.hidden = true; savesVersionsListEl.hidden = false; }
  if (removeConfirmOpen) { removeConfirmOpen = false; removeConfirmEl.hidden = true; removeConfirmBusy = false; }
  optionsOpen = false;
  optionsSheetEl.hidden = true;
  optionsGame = null;
  const box = gamesList.children[RetroNav.clampIndex(focusedIndex, currentGames.length)];
  if (box) box.focus({ preventScroll: true });
}

function optionsStepBack() {
  if (restoreConfirmOpen) { closeRestoreConfirm(); return; }
  if (optionsView !== "menu") {
    showOptionsView("menu");
    (optionsReturnEl || optPlayBtn).focus();
    return;
  }
  closeOptionsSheet();
}

function renderSavesList(game) {
  const list = (game && saveLists[game.id]) || [];
  const here = !!game && (game.cached === true || game.id === startedId);
  savesSubEl.textContent = here
    ? t("saves.sub", { title: game.title, count: RetroNav.saveCountText(list.length) })
    : t("saves.subNotOnDevice", { title: game.title });
  savesListEl.replaceChildren();
  list.forEach((save, i) => {
    const row = document.createElement("div");
    row.className = "save-row";
    const icon = document.createElement("span");
    icon.className = "save-icon";
    icon.setAttribute("aria-hidden", "true");
    icon.innerHTML = '<svg viewBox="0 0 24 24"><path d="M5 3h11l3 3v15H5z" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/><path d="M8 3v5h7V3M8 21v-6h8v6" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round"/></svg>';
    const main = document.createElement("span");
    main.className = "save-main";
    const name = document.createElement("span");
    name.className = "save-name";
    name.textContent = save.name;
    const meta = document.createElement("span");
    meta.className = "save-meta";
    meta.textContent = [saveDateText(save.mtimeUnix), save.sizeBytes ? formatSize(save.sizeBytes) : ""]
      .filter(Boolean).join(" · ");
    main.append(name, meta);
    row.append(icon, main);
    if (i === 0) {
      const latest = document.createElement("span");
      latest.className = "save-latest";
      latest.textContent = t("common.latest");
      row.appendChild(latest);
    }
    savesListEl.appendChild(row);
  });
  savesEmptyEl.textContent = t(here ? "saves.empty" : "saves.notOnDevice");
  savesEmptyEl.hidden = list.length > 0;
}

function renderInfoView(game) {
  infoSubEl.textContent = game.title;
  infoDescriptionEl.textContent = game.description || "";
  infoDescriptionEl.hidden = !game.description;
  const here = game.cached === true || game.id === startedId ? true : game.cached === false ? false : null;
  fillFacts(infoRowsEl, RetroNav.gameInformationRows(game, {
    systemName: systemName(game.system_id),
    sizeText: game.size_bytes ? formatSize(game.size_bytes) : null,
    here,
    lastPlayedText: playedText(game),
    savesText: saveCounts[game.id] > 0 ? RetroNav.saveCountText(saveCounts[game.id]) : null,
  }));
}

optPlayBtn.addEventListener("click", () => {
  const game = optionsGame;
  closeOptionsSheet();
  if (game) play(game.id, game.title);
});
optSavesBtn.addEventListener("click", () => {
  if (!optionsGame) return;
  playUiSound("confirm");
  optionsReturnEl = optSavesBtn;
  showOptionsView("saves");
  renderSavesList(optionsGame);
  renderVersions(optionsGame);
  const first = savesVersionsListEl.querySelector("button:not(:disabled)");
  (first || savesBackBtn).focus();
  ensureSavesLoaded(optionsGame);
  ensureVersionsLoaded(optionsGame);
});
optInfoBtn.addEventListener("click", () => {
  if (!optionsGame) return;
  playUiSound("confirm");
  optionsReturnEl = optInfoBtn;
  showOptionsView("info");
  renderInfoView(optionsGame);
  infoBackBtn.focus();
  ensureSavesLoaded(optionsGame);
});
savesBackBtn.addEventListener("click", () => { playUiSound("back"); optionsStepBack(); });
infoBackBtn.addEventListener("click", () => { playUiSound("back"); optionsStepBack(); });

// Remove confirmation (#79 slice 6, R2): Keep is focused first,
// so a stray confirm press never deletes. Only the Remove row
// invokes the deletion, and Rust re-checks running/downloading
// and cache containment before removing anything.
function openRemoveConfirm() {
  if (!optionsOpen || !optionsGame || !optionsRemoveEnabled || removeConfirmOpen) return;
  // This modal owns Esc/B now: drop any queued transition back.
  pendingBack = false;
  playUiSound("confirm");
  removeConfirmSubEl.textContent = t("remove.body", { title: optionsGame.title });
  removeConfirmEl.hidden = false;
  removeConfirmOpen = true;
  removeKeepBtn.focus();
}

function closeRemoveConfirm() {
  if (!removeConfirmOpen) return;
  removeConfirmOpen = false;
  removeConfirmEl.hidden = true;
  // Closing while the deletion invoke is still pending must not
  // leave the busy flag set: the next open could never confirm.
  // (The pending invoke is idempotent in Rust and its finally
  // clears the flag again when it settles.)
  removeConfirmBusy = false;
  optRemoveBtn.focus();
}

function moveRemoveConfirmFocus(dir) {
  playUiSound("move");
  const items = [removeKeepBtn, removeConfirmBtn];
  const next = RetroNav.menuRowAfter(items.indexOf(document.activeElement), dir, items.length);
  if (next >= 0) items[next].focus();
}

async function confirmRemove() {
  const game = optionsGame;
  if (!game || !removeConfirmOpen || removeConfirmBusy) return;
  removeConfirmBusy = true;
  try {
    await invoke("remove_game_from_device", { gameId: game.id });
    game.cached = false;
    // Rust cleared the finished job entry; mirror it locally so
    // an open Downloads list cannot offer a stale resume.
    downloadsJobs = downloadsJobs.filter((j) => j.gameId !== game.id);
    removeConfirmOpen = false;
    removeConfirmEl.hidden = true;
    closeOptionsSheet();
    renderGames(currentGames);
    renderFacts(game);
    setStatus(t("remove.done", { title: game.title }));
  } catch (e) {
    // Rust refused (running, downloading, or containment):
    // nothing was deleted. Back to the shelf with its reason.
    removeConfirmOpen = false;
    removeConfirmEl.hidden = true;
    closeOptionsSheet();
    setStatus(String(e));
  } finally {
    removeConfirmBusy = false;
  }
}

optRemoveBtn.addEventListener("click", openRemoveConfirm);
removeKeepBtn.addEventListener("click", () => { playUiSound("back"); closeRemoveConfirm(); });
removeConfirmBtn.addEventListener("click", () => { void confirmRemove(); });

function openCache() {
  const current = cacheOptions.find(btn => btn.dataset.limit === field("cache-limit").value) || cacheOptions.at(-1);
  cacheOptions.forEach(btn => btn.setAttribute("aria-current", btn === current ? "true" : "false"));
  cacheOpen = true;
  appEl.inert = true;
  cacheDialog.hidden = false;
  current.focus();
  rise(cacheDialog.firstElementChild, 12, 240);
}

function closeCache() {
  if (!cacheOpen) return;
  cacheOpen = false;
  cacheDialog.hidden = true;
  appEl.inert = false;
  cacheButton.focus();
}

function saveSettings(event) {
  event.preventDefault();
  runMenuAction(saveButton, async () => {
    if (menuMode !== "profile") {
      if (!validateAddress()) return;
      const config = await invoke("save_config", {
        serverUrl: field("server-url").value,
        xeniaPath: field("xenia-path").value,
        cacheLimitMb: Number(field("cache-limit").value || 0),
        token: null
      });
      paired = Boolean(config.hasToken);
      renderMenuConfig(config);
    }
    draftProfile.name = profileInput.value.trim().slice(0, 16) || t("settings.profile.defaultName");
    Object.assign(savedProfile, draftProfile);
    writeStore("retro-hub.profile", savedProfile);
    // The profile edit is this user's entry in the picker list.
    userList[currentUserIndex] = { name: savedProfile.name, color: savedProfile.color };
    persistUsers();
    syncMusic();
    syncRows();
    const hasOtherDrafts = menuMode === "profile" && hasConfigDraft();
    if (!hasOtherDrafts) formInputs.forEach(el => delete el.dataset.changed);
    setDirty(hasOtherDrafts, hasOtherDrafts ? "profileSaved" : "saved");
    flashSavedChip();
    menuFeedback("");
  }, t("settings.error.save"));
}

function menuFieldError(id, text) {
  const btn = menu.querySelector('[data-edit="' + id + '"]');
  menuError = { category: "server", id, text };
  setCategory("server", false);
  btn.setAttribute("aria-invalid", "true");
  btn.focus();
  menuFeedback(text, true);
}

function validateAddress() {
  try {
    const url = new URL(field("server-url").value);
    if (url.protocol === "http:" || url.protocol === "https:") return true;
  } catch { /* The field message covers missing and malformed addresses. */ }
  menuFieldError("server-url", t("settings.error.address"));
  return false;
}

async function runMenuAction(btn, action, error, label, showErrorMessage) {
  if (pendingAction) return;
  const hadFocus = document.activeElement === btn;
  pendingAction = true;
  btn.setAttribute("aria-disabled", "true");
  if (label) menuFeedback(label);
  try { await action(); }
  catch (e) { menuFeedback(showErrorMessage && e ? String(e) : error, true); }
  finally {
    pendingAction = false;
    btn.removeAttribute("aria-disabled");
    if (hadFocus && document.activeElement === document.body && !settingsScreen.hidden) btn.focus();
  }
}

categories.forEach(btn => {
  btn.addEventListener("focus", () => setCategory(btn.dataset.category));
  btn.addEventListener("click", () => { setCategory(btn.dataset.category); focusFirstRow(); });
});
menu.addEventListener("focusin", event => {
  const id = event.target.dataset.edit;
  if (menuError && id === menuError.id) menuFeedback(menuError.text, true);
  else if (event.target.dataset.help) menuFeedback(event.target.dataset.help);
  else if (!event.target.closest(".category") && !pendingAction) menuFeedback("");
});
menu.querySelectorAll("[data-edit]").forEach(btn => {
  btn.addEventListener("click", () => openOsk(field(btn.dataset.edit), btn));
});
formInputs.forEach(input => input.addEventListener("input", () => {
  if (menuError?.id === input.id) {
    menu.querySelector('[data-edit="' + input.id + '"]').removeAttribute("aria-invalid");
    menuError = null;
  }
  input.dataset.changed = "true";
  syncRows();
  setDirty(hasConfigDraft() || hasProfileDraft());
}));
cacheButton.addEventListener("click", openCache);
cacheOptions.forEach(btn => btn.addEventListener("click", () => {
  closeCache();
  if (btn.dataset.limit === "custom") { openOsk(field("cache-limit"), cacheButton); return; }
  const input = field("cache-limit");
  if (input.value === btn.dataset.limit) return;
  input.value = btn.dataset.limit;
  input.dispatchEvent(new Event("input", { bubbles: true }));
}));

menu.addEventListener("submit", saveSettings);
// Settings > Server: Advanced fold (Re-pair) and the unpaired pointer
// back to the pairing screen. No pair form lives in Settings (#158).
field("advanced-toggle").addEventListener("click", () => {
  const panel = field("advanced-server");
  playUiSound("confirm");
  panel.hidden = !panel.hidden;
  field("advanced-toggle").setAttribute("aria-expanded", panel.hidden ? "false" : "true");
});
field("re-pair").addEventListener("click", () => openServerConfirm("repair", field("re-pair")));
field("disconnect").addEventListener("click", () => openServerConfirm("disconnect", field("disconnect")));
field("open-pairing").addEventListener("click", () => { playUiSound("confirm"); openPairing("first"); });
rePairCancelBtn.addEventListener("click", () => {
  if (serverActionBusy) return;
  playUiSound("back");
  closeRePairConfirm();
});
rePairConfirmBtn.addEventListener("click", () => { void confirmServerAction(); });

// First-access pairing form (#158): live XXXX-XXXX formatting, submit
// on button or Enter, mode switch for advanced sign-in, optional error
// action (503 -> advanced sign-in).
pairingForm.addEventListener("submit", submitPairing);
[pairingUrlInput, pairingCodeInput, pairingManualInput].forEach((input) => {
  input.addEventListener("input", () => {
    if (input === pairingCodeInput) {
      const formatted = RetroNav.formatPairingCode(input.value);
      if (input.value !== formatted) input.value = formatted;
    }
    if (pairingErrorKey && !pairingBusy) clearPairingError();
  });
});
pairingModeToggleEl.addEventListener("click", () => {
  if (pairingBusy) return;
  playUiSound("confirm");
  setPairingMethod(pairingMethod === "manual" ? "code" : "manual");
});
pairingErrorAction.addEventListener("click", () => {
  if (pairingBusy) return;
  playUiSound("confirm");
  if (pairingErrorActionKind === "manual") setPairingMethod("manual");
});
installXeniaBtn.addEventListener("click", () => runMenuAction(installXeniaBtn, async () => {
  const config = await invoke("install_xenia");
  field("xenia-path").value = config.xeniaPath;
  delete field("xenia-path").dataset.changed;
  syncRows();
  setDirty(hasConfigDraft() || hasProfileDraft());
  menuFeedback(t("settings.xenia.ready"));
}, t("settings.xenia.error"), t("settings.xenia.busy")));

// In-app update (issue #35, slice 1): check the pinned prerelease
// feed, download with progress, verify against the release
// checksums in Rust, then leave running the installer to the user.
function renderUpdateStatus(status) {
  if (!status) return;
  // Manual download fallback for a failed check (issue #35, #108):
  // shown as plain text, because the client has no URL opener and
  // adding one would need a new capability (out of scope here).
  const RELEASES_URL = "https://github.com/kylezlm28-cmyk/retro-hub/releases";
  if (status.currentVersion) updateCurrentEl.textContent = status.currentVersion;
  if (status.state === "available" && status.candidate) {
    updateCandidate = status.candidate;
    updateStateEl.textContent = t("update.available", { version: status.candidate.version });
    const notes = (status.candidate.notes || "").trim();
    updateNotesEl.textContent = notes;
    updateNotesEl.hidden = !notes;
    // Issue #108: a stale download error (or progress bar) from an
    // earlier try must not stay under the newly found version.
    updateDetailEl.textContent = "";
    updateDetailEl.hidden = true;
    updateProgressEl.value = 0;
    updateProgressEl.hidden = true;
    updateDownloadBtn.hidden = false;
    // Install now is only for the exact verified download of the
    // candidate now on screen (issue #35 slice 2).
    updateInstallBtn.hidden = !(downloadedUpdate && downloadedUpdate.tag === status.candidate.tag);
    updateBtn.hidden = false;
    updateBtn.dataset.state = "available";
    updateBtn.setAttribute("aria-label", t("update.availableAria", { version: status.candidate.version }));
  } else if (status.state === "current") {
    updateCandidate = null;
    updateStateEl.textContent = t("update.upToDate");
    updateNotesEl.textContent = "";
    updateNotesEl.hidden = true;
    // Issue #90: a later "Up to date" check must not leave an
    // earlier download error (or a stale progress bar) behind.
    updateDetailEl.textContent = "";
    updateDetailEl.hidden = true;
    updateProgressEl.value = 0;
    updateProgressEl.hidden = true;
    updateDownloadBtn.hidden = true;
    updateInstallBtn.hidden = true;
    updateBtn.hidden = true;
  } else {
    updateCandidate = null;
    updateStateEl.textContent = t("update.couldntCheck");
    updateNotesEl.textContent = "";
    updateNotesEl.hidden = true;
    // Not a dead end (issue #35 fallback): the manual download
    // address as plain text the user can copy into a browser.
    updateDetailEl.textContent = t("update.downloadManually", { url: RELEASES_URL });
    updateDetailEl.hidden = false;
    updateProgressEl.value = 0;
    updateProgressEl.hidden = true;
    updateDownloadBtn.hidden = true;
    updateInstallBtn.hidden = true;
    updateBtn.hidden = true;
  }
}

updateCheckBtn.addEventListener("click", () => runMenuAction(updateCheckBtn, async () => {
  const status = await invoke("check_for_update");
  lastUpdateStatus = status;
  renderUpdateStatus(status);
  if (status.state === "unavailable") {
    const pt = window.RetroI18n && RetroI18n.lang === "pt-BR";
    menuFeedback(pt ? t("update.unavailable") : (status.message || t("update.checkFailed")), true);
  } else {
    menuFeedback(status.state === "available" ? t("update.newAvailable") : t("update.upToDateFeedback"));
  }
}, t("update.checkFailed"), t("update.checking"), true));

updateDownloadBtn.addEventListener("click", () => runMenuAction(updateDownloadBtn, async () => {
  if (!updateCandidate) return;
  downloadedUpdate = null;
  updateShowBtn.hidden = true;
  updateInstallBtn.hidden = true;
  updateProgressEl.hidden = false;
  updateProgressEl.value = 0;
  lastUpdateProgress = null;
  updateDetailEl.hidden = false;
  updateDetailEl.textContent = t("update.downloading");
  updateBtn.dataset.state = "busy";
  updateDownloadInFlight = true;
  let result;
  try {
    result = await invoke("download_update", {
      tag: updateCandidate.tag,
      installerName: updateCandidate.installerName,
    });
  } catch (e) {
    // Keep the real refusal readable in the pane (issue #88),
    // stop the progress bar, and restore the available icon.
    updateProgressEl.hidden = true;
    updateDetailEl.textContent = t("update.downloadError", { error: String(e) });
    updateBtn.dataset.state = "available";
    throw e;
  } finally {
    updateDownloadInFlight = false;
    lastUpdateProgress = null;
  }
  downloadedUpdate = result;
  updateBtn.dataset.state = "done";
  updateBtn.setAttribute("aria-label", t("update.downloadedAria"));
  updateProgressEl.value = 100;
  updateDetailEl.textContent = t("update.downloadedDetail", { path: result.path });
  updateShowBtn.hidden = false;
  updateInstallBtn.hidden = false;
  menuFeedback(t("update.downloadedFeedback"));
}, t("update.downloadErrorFeedback"), t("update.downloadingUpdate"), true));

updateShowBtn.addEventListener("click", () => runMenuAction(updateShowBtn, async () => {
  if (!downloadedUpdate) return;
  await invoke("show_update_file", { path: downloadedUpdate.path });
  menuFeedback(t("update.openedFolder"));
}, t("update.openFolderError"), t("update.openingFolder"), true));

// Install confirmation (issue #35 slice 2, R2): Later is focused
// first, so a stray confirm press installs nothing. Only the
// Install-now row invokes install_update, and only after the
// guards below pass again at that moment: the exact file whose
// download was verified for the candidate now on screen, no
// game running, no download active. Rust re-verifies the SHA-256
// before starting it and the app closes right after.
function installBlockedReason() {
  if (!downloadedUpdate || !updateCandidate || downloadedUpdate.tag !== updateCandidate.tag) {
    return t("update.blocked.notCurrent");
  }
  if (playing || job) return t("update.blocked.playing");
  if (updateDownloadInFlight) return t("update.blocked.updateDownloading");
  if (downloadsJobs.some((j) => j.state === "downloading" || j.state === "waiting")) {
    return t("update.blocked.gameDownloading");
  }
  return null;
}

function openInstallConfirm() {
  if (installConfirmOpen || !downloadedUpdate) return;
  const blocked = installBlockedReason();
  if (blocked) {
    menuFeedback(blocked, true);
    return;
  }
  // This modal owns Esc/B now: drop any queued transition back.
  pendingBack = false;
  playUiSound("confirm");
  installConfirmSubEl.textContent = t("update.install.sub", { version: downloadedUpdate.version });
  installConfirmEl.hidden = false;
  installConfirmOpen = true;
  installLaterBtn.focus();
}

function closeInstallConfirm() {
  if (!installConfirmOpen) return;
  installConfirmOpen = false;
  installConfirmEl.hidden = true;
  installConfirmBusy = false;
  updateInstallBtn.focus();
}

function moveInstallConfirmFocus(dir) {
  playUiSound("move");
  const items = [installLaterBtn, installNowBtn];
  const next = RetroNav.menuRowAfter(items.indexOf(document.activeElement), dir, items.length);
  if (next >= 0) items[next].focus();
}

async function confirmInstallUpdate() {
  if (!downloadedUpdate || !installConfirmOpen || installConfirmBusy) return;
  installConfirmBusy = true;
  try {
    // Re-check at the moment of no return, with a fresh job list.
    const freshJobs = await invoke("list_downloads").catch(() => downloadsJobs);
    if (Array.isArray(freshJobs)) downloadsJobs = freshJobs;
    const blocked = installBlockedReason();
    if (blocked) throw new Error(blocked);
    const target = downloadedUpdate;
    installConfirmOpen = false;
    installConfirmEl.hidden = true;
    // On success Rust starts the installer and exits the app, so
    // this normally never comes back; in the preview mock it does.
    await invoke("install_update", { path: target.path, sha256: target.sha256 });
    updateDetailEl.textContent = t("update.installing");
    updateDetailEl.hidden = false;
  } catch (e) {
    // Nothing was started: back to the pane with the real reason.
    installConfirmOpen = false;
    installConfirmEl.hidden = true;
    updateDetailEl.textContent = t("update.installError", { error: String(e) });
    updateDetailEl.hidden = false;
    menuFeedback(t("update.installErrorFeedback"), true);
  } finally {
    installConfirmBusy = false;
  }
}

updateInstallBtn.addEventListener("click", openInstallConfirm);
installLaterBtn.addEventListener("click", () => { playUiSound("back"); closeInstallConfirm(); });
installNowBtn.addEventListener("click", () => { void confirmInstallUpdate(); });

// Silent startup check (once): fail-open. An available update
// only lights the top-bar icon (issue #88) — home is never
// blocked by a full-screen takeover again.
async function checkForUpdateAtStartup() {
  try {
    const status = await invoke("check_for_update");
    lastUpdateStatus = status;
    renderUpdateStatus(status);
  } catch { /* offline or broken feed: open and play normally */ }
}

profileInput.value = savedProfile.name;
makeOptions(field("profile-avatars"), "avatar", avatars, true);
makeOptions(field("profile-colors"), "color", colors, false);
syncRows();
setDirty(false);
syncSaveBar();


// Save-conflict dialog (issue #6, slice 2): play_game waits in
// Rust (saves::prepare) while this shows. Picking answers the
// waiting prepare; cancelling (row, Esc or B) writes and
// uploads nothing and does not launch. The copy not chosen is
// kept (server version / local backups), enforced in Rust.
let saveConflictOpen = false;
// One pick in flight at a time: while its invoke is pending the
// dialog stays up, so a second press cannot answer twice.
let saveConflictAnswering = false;

function saveConflictFocusable() {
  return saveConflictRows;
}

function moveSaveConflictFocus(dir) {
  playUiSound("move");
  const items = saveConflictFocusable();
  const next = RetroNav.menuRowAfter(items.indexOf(document.activeElement), dir, items.length);
  if (next >= 0) items[next].focus();
}

function openSaveConflict(prompt) {
  if (!prompt || saveConflictOpen) return;
  // This modal owns Esc/B now: drop any back step queued
  // during a screen transition (#108), or its replay when the
  // transition ends would cancel this dialog unasked.
  pendingBack = false;
  saveConflictSubEl.textContent = t("conflict.sub", { title: prompt.title });
  conflictLocalMetaEl.textContent = saveDateText(prompt.localPlayedUnix);
  const remoteMachine = prompt.remoteMachineId
    ? "PC " + String(prompt.remoteMachineId).slice(0, 8)
    : t("conflict.otherPc");
  conflictRemoteMetaEl.textContent =
    [remoteMachine, saveDateText(prompt.remotePlayedUnix)].filter(Boolean).join(" · ");
  conflictLatestMetaEl.textContent = prompt.localLatest
    ? t("conflict.thisPcNewer")
    : t("conflict.otherPcNewer");
  saveConflictEl.hidden = false;
  saveConflictOpen = true;
  // Default focus: the one-press latest pick.
  const latest = saveConflictRows.find((b) => b.dataset.choice === "latest");
  (latest || saveConflictRows[0]).focus();
}

function closeSaveConflict() {
  if (!saveConflictOpen) return;
  saveConflictOpen = false;
  saveConflictAnswering = false;
  saveConflictEl.hidden = true;
  if (saveConflictEl.contains(document.activeElement)) document.activeElement.blur();
}

async function chooseSaveConflict(choice) {
  if (!saveConflictOpen || saveConflictAnswering) return;
  playUiSound(choice === "cancel" ? "back" : "confirm");
  saveConflictAnswering = true;
  try {
    await invoke("resolve_save_conflict", { choice });
  } catch (e) {
    if (
      String(e).includes("no save conflict is waiting") ||
      String(e).includes("save conflict already answered")
    ) {
      // Rust already resolved the prompt (it timed out after
      // 120s, or the pick landed another way): nothing is
      // waiting any more, so this dialog is closed — keeping
      // it open would trap every key behind it.
      closeSaveConflict();
      return;
    }
    // The pick never reached the waiting prepare: keep the
    // dialog open so the player can pick again or cancel,
    // instead of leaving Play blocked behind a closed dialog.
    saveConflictAnswering = false;
    setStatus(t("conflict.sendError", { error: String(e) }));
    return;
  }
  // Close only once the choice actually reached Rust.
  closeSaveConflict();
}

saveConflictRows.forEach((btn) => {
  btn.addEventListener("click", () => void chooseSaveConflict(btn.dataset.choice));
});

function handleDirection(dir) {
  if (installConfirmOpen) { moveInstallConfirmFocus(dir); return; }
  if (removeConfirmOpen) { moveRemoveConfirmFocus(dir); return; }
  if (rePairConfirmOpen) { moveRePairConfirmFocus(dir); return; }
  if (saveConflictOpen) { moveSaveConflictFocus(dir); return; }
  if (userPickerOpen) { moveUserPickerFocus(dir); return; }
  if (quickOpen) { moveQuickFocus(dir); return; }
  if (downloadsOpen) { moveDownloadsFocus(dir); return; }
  if (optionsOpen) { moveOptionsFocus(dir); return; }
  if (letterSheetOpen) { moveLetterFocus(dir); return; }
  if (cacheOpen) { moveCache(dir); return; }
  if (osk.open) {
    oskMove(dir);
    return;
  }
  // Pairing form: up/down walk the fields and actions in order
  // (left/right stay free for the text caret inside a field).
  if (currentScreen === "pairing") {
    movePairingFocus(dir);
    return;
  }
  // Launch failure (issue #94): left/right moves between its two
  // buttons; while the launch steps show, shelf navigation behind
  // the full-screen view stays put.
  if (launchFailureOpen) {
    if (dir === "left" || dir === "right") {
      playUiSound("move");
      (document.activeElement === launchBackBtn ? launchRetryBtn : launchBackBtn).focus();
    }
    return;
  }
  if (!launchViewEl.hidden) return;
  // Notice with two actions (Retry / Open Settings, #158): left/right
  // moves between the buttons; the shelf behind stays put.
  if (noticeActive && isHome(currentScreen)) {
    if ((dir === "left" || dir === "right") && !noticeSecondaryBtn.hidden) {
      playUiSound("move");
      (document.activeElement === noticeSecondaryBtn ? noticeBtn : noticeSecondaryBtn).focus();
    }
    return;
  }
  if (busy) return;
  if (!isHome(currentScreen)) {
    movePanel(dir);
    return;
  }
  // Home moves click here; panel/cache/OSK moves click in their own
  // movers above, so each deliberate move sounds exactly once.
  playUiSound("move");
  const top = topIndex();
  if (top >= 0) {
    const items = topItems();
    if (dir === "down") items[top].blur();
    else if (dir !== "up") items[RetroNav.clampIndex(top + (dir === "left" ? -1 : 1), items.length)].focus();
    return;
  }
  if (dir === "up") {
    profileBtn.focus();
    return;
  }
  if (dir === "down" || noticeActive) return;
  if (currentScreen === "systems") {
    const next = RetroNav.move(sysIndex, dir, systems.length);
    if (next !== sysIndex) selectSystem(next, true);
  }
  else selectGame(RetroNav.move(focusedIndex, dir, currentGames.length), true);
}

function activateFocused() {
  if (installConfirmOpen) {
    const el = document.activeElement;
    if (el && el.tagName === "BUTTON") el.click();
    return;
  }
  if (rePairConfirmOpen) {
    const el = document.activeElement;
    if (el && el.tagName === "BUTTON") el.click();
    return;
  }
  if (removeConfirmOpen) {
    const el = document.activeElement;
    if (el && el.tagName === "BUTTON") el.click();
    return;
  }
  if (saveConflictOpen) {
    const el = document.activeElement;
    if (el && el.tagName === "BUTTON") el.click();
    return;
  }
  if (userPickerOpen) {
    const el = document.activeElement;
    if (el && el.tagName === "BUTTON") el.click();
    return;
  }
  if (quickOpen) {
    const el = document.activeElement;
    if (el && el.tagName === "BUTTON") el.click();
    return;
  }
  if (downloadsOpen) { void downloadsAction("primary"); return; }
  // Row handlers play their own sounds (also the mouse path),
  // like jumpToLetter below.
  if (optionsOpen) {
    const el = document.activeElement;
    if (el && el.tagName === "BUTTON") el.click();
    return;
  }
  // jumpToLetter plays the confirm click itself (also the mouse path).
  if (letterSheetOpen) { jumpToLetter(letterFocusIdx); return; }
  if (cacheOpen) { playUiSound("confirm"); document.activeElement.click(); return; }
  if (osk.open) {
    oskPressFocused();
    return;
  }
  // Pairing screen: pad A on a field opens the on-screen keyboard
  // (keyboard typing works directly); A on a button clicks it.
  if (currentScreen === "pairing") {
    if (pairingBusy) return;
    const el = document.activeElement;
    if (el && el.tagName === "INPUT") { playUiSound("confirm"); openOsk(el, el); }
    else if (el && el.tagName === "BUTTON") { playUiSound("confirm"); el.click(); }
    return;
  }
  if (launchFailureOpen) {
    playUiSound("confirm");
    (document.activeElement === launchBackBtn ? launchBackBtn : launchRetryBtn).click();
    return;
  }
  if (!launchViewEl.hidden) {
    if (document.activeElement === launchCancelBtn
      && !launchCancelBtn.hidden && !launchCancelBtn.disabled) {
      launchCancelBtn.click();
    }
    return;
  }
  if (busy) return;
  if (!isHome(currentScreen)) {
    playUiSound("confirm");
    const el = document.activeElement;
    if (el && el.tagName === "BUTTON") el.click();
    else focusFirstRow();
    return;
  }
  if (topIndex() >= 0) { playUiSound("confirm"); document.activeElement.click(); }
  else playCurrent();
}

// B / Esc: one step out. Library -> systems; Settings, Profile -> where
// they were opened; on the systems screen there is nothing further out.
function goBack() {
  // B/Esc on the install confirm is Later: nothing installs.
  if (installConfirmOpen) { playUiSound("back"); closeInstallConfirm(); return; }
  // B on the conflict dialog is its Cancel row: nothing is
  // written or uploaded and the game does not launch.
  if (removeConfirmOpen) { playUiSound("back"); closeRemoveConfirm(); return; }
  // B on the re-pair confirm is Cancel: nothing changes (#158).
  if (rePairConfirmOpen) { if (!serverActionBusy) { playUiSound("back"); closeRePairConfirm(); } return; }
  if (saveConflictOpen) { void chooseSaveConflict("cancel"); return; }
  if (userPickerOpen) { backUserPicker(); return; }
  if (quickOpen) { playUiSound("back"); closeQuickProfile(); return; }
  if (downloadsOpen) { playUiSound("back"); closeDownloads(); return; }
  if (optionsOpen) { playUiSound("back"); optionsStepBack(); return; }
  if (letterSheetOpen) { playUiSound("back"); closeLetterSheet(); return; }
  if (cacheOpen) { playUiSound("back"); closeCache(); return; }
  if (osk.open) { playUiSound("back"); closeOsk(); return; }
  // Launch failure: B / Esc dismisses back to the library (the
  // failed badge stays on the shelf). While the launch steps run,
  // B / Esc cancels the game download when there is one (#175).
  if (launchFailureOpen) { playUiSound("back"); dismissLaunchFailure(); return; }
  if (!launchViewEl.hidden) {
    if (job && job.cancellable) void cancelLaunchDownload();
    return;
  }
  // Mid-transition (issue #108): queue this back step for the
  // end of the animation instead of losing a fast second Esc/B.
  if (busy) { pendingBack = true; return; }
  // Pairing screen: first access has nowhere to go back to (silent);
  // the repair view opened from Settings returns there on B/Esc.
  if (currentScreen === "pairing") {
    if (!pairingBusy && pairingView === "repair") { playUiSound("back"); navigate("settings", "back"); }
    return;
  }
  // Issue #102 Low 2: Esc on a notice dismisses it (and still
  // takes the one step back from library to systems) instead
  // of navigating away with the notice left visible.
  if (noticeActive && isHome(currentScreen)) {
    playUiSound("back");
    clearNotice();
    if (currentScreen === "library") navigate("systems", "back");
    return;
  }
  // Issue #102 Low 4: the back click only sounds when there
  // is actually a step back; at the systems root Esc/B does
  // nothing and stays silent.
  if (!isHome(currentScreen)) { playUiSound("back"); goHome(); }
  else if (topIndex() >= 0) { playUiSound("back"); document.activeElement.blur(); }
  else if (currentScreen === "library") {
    playUiSound("back");
    // applyScreen("systems") clears the opened library (#32 Low1),
    // so every path back to the picker leaves no stale state behind.
    navigate("systems", "back");
  }
}

// A / Enter on the focused item: open the system, or start the game.
function playCurrent() {
  if (optionsOpen) return;
  if (launchFailureOpen) {
    playUiSound("confirm");
    (document.activeElement === launchBackBtn ? launchBackBtn : launchRetryBtn).click();
    return;
  }
  if (!launchViewEl.hidden) return;
  playUiSound("confirm");
  if (noticeActive) {
    if (document.activeElement === noticeSecondaryBtn && noticeSecondaryAction) noticeSecondaryAction();
    else if (noticeAction) noticeAction();
    return;
  }
  if (emptyLibrary && currentScreen === "systems") {
    // A on an empty shelf (or on its Refresh button) refreshes.
    refreshGames();
    return;
  }
  if (currentScreen === "systems") {
    enterSystem();
    return;
  }
  const game = currentGames[focusedIndex];
  if (game && !playing) play(game.id, game.title);
}

document.addEventListener("keydown", (event) => {
  if (!event.repeat) noteInput("keyboard");
  if (chooseControl(event)) return;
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
    } else if (event.key === "Tab") {
      trapDialog(event, osk.rows.flat().map(key => key.el));
    } else if (event.key === "Backspace") {
      event.preventDefault();
      oskAction("back");
    } else if (event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) {
      event.preventDefault();
      oskAppend(event.key);
      oskSync();
    }
    return;
  }
  if (letterSheetOpen) {
    const dirs = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
    if (dirs[event.key]) {
      event.preventDefault();
      moveLetterFocus(dirs[event.key]);
    } else if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      jumpToLetter(letterFocusIdx);
    } else if (event.key === "Escape") {
      event.preventDefault();
      playUiSound("back");
      closeLetterSheet();
    } else if (event.key === "Tab") {
      trapDialog(event, [...letterGridEl.children].filter((b) => !b.disabled));
    }
    return;
  }
  if (downloadsOpen) {
    const dirs = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
    if (dirs[event.key]) {
      event.preventDefault();
      moveDownloadsFocus(dirs[event.key]);
    } else if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      void downloadsAction("primary");
    } else if (event.key === "Escape") {
      event.preventDefault();
      playUiSound("back");
      closeDownloads();
    } else if (event.key === "x" || event.key === "X") {
      void downloadsAction("secondary");
    } else if (event.key === "Tab") {
      trapDialog(event, [...downloadsListEl.children].length
        ? [...downloadsListEl.children]
        : [downloadsEl.querySelector(".downloads-panel")]);
    }
    return;
  }
  if (saveConflictOpen) {
    // Modal save-conflict dialog (issue #6 slice 2): arrows move,
    // Enter clicks the focused row, Esc cancels (writes nothing,
    // launches nothing), Tab traps. Everything else swallowed.
    const dirs = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
    if (dirs[event.key]) {
      event.preventDefault();
      moveSaveConflictFocus(dirs[event.key]);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const el = document.activeElement;
      if (el && el.tagName === "BUTTON") el.click();
    } else if (event.key === "Escape") {
      event.preventDefault();
      void chooseSaveConflict("cancel");
    } else if (event.key === "Tab") {
      trapDialog(event, saveConflictFocusable());
    }
    return;
  }
  if (userPickerOpen) {
    // Modal user picker (#79 slice 8): arrows move, Enter
    // clicks the focused row, Esc/B steps back (add view ->
    // list, list -> closed keeping the current user), Tab
    // traps. Everything else is swallowed underneath.
    const dirs = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
    if (dirs[event.key]) {
      event.preventDefault();
      moveUserPickerFocus(dirs[event.key]);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const el = document.activeElement;
      if (el && el.tagName === "BUTTON") el.click();
    } else if (event.key === "Escape") {
      event.preventDefault();
      backUserPicker();
    } else if (event.key === "Tab") {
      trapDialog(event, userPickerFocusable());
    }
    return;
  }
  if (quickOpen) {
    // Avatar quick menu (v3): arrows move between actions,
    // Enter clicks the focused action, Esc/B closes back to
    // the avatar, Tab traps. Everything else is swallowed.
    const dirs = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
    if (dirs[event.key]) {
      event.preventDefault();
      moveQuickFocus(dirs[event.key]);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const el = document.activeElement;
      if (el && el.tagName === "BUTTON") el.click();
    } else if (event.key === "Escape") {
      event.preventDefault();
      playUiSound("back");
      closeQuickProfile();
    } else if (event.key === "Tab") {
      trapDialog(event, quickActions);
    }
    return;
  }
  if (installConfirmOpen) {
    // Modal install confirmation (issue #35 slice 2): arrows
    // move between Later and Install now, Enter clicks the
    // focused row, Esc/B is Later, Tab traps. Later holds the
    // initial focus, so installing is never the default.
    const dirs = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
    if (dirs[event.key]) {
      event.preventDefault();
      moveInstallConfirmFocus(dirs[event.key]);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const el = document.activeElement;
      if (el && el.tagName === "BUTTON") el.click();
    } else if (event.key === "Escape") {
      event.preventDefault();
      playUiSound("back");
      closeInstallConfirm();
    } else if (event.key === "Tab") {
      trapDialog(event, [installLaterBtn, installNowBtn]);
    }
    return;
  }
  if (removeConfirmOpen) {
    // Modal remove confirmation (#79 slice 6): arrows move
    // between Keep and Remove, Enter clicks the focused row,
    // Esc/B keeps the game (back to the options sheet), Tab
    // traps. Deleting is never the default focus.
    const dirs = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
    if (dirs[event.key]) {
      event.preventDefault();
      moveRemoveConfirmFocus(dirs[event.key]);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const el = document.activeElement;
      if (el && el.tagName === "BUTTON") el.click();
    } else if (event.key === "Escape") {
      event.preventDefault();
      playUiSound("back");
      closeRemoveConfirm();
    } else if (event.key === "Tab") {
      trapDialog(event, [removeKeepBtn, removeConfirmBtn]);
    }
    return;
  }
  if (rePairConfirmOpen) {
    // Modal re-pair confirmation (#158): arrows move between Cancel
    // and Re-pair, Enter clicks the focused pill, Esc cancels, Tab
    // traps. Cancel holds the initial focus.
    const dirs = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
    if (dirs[event.key]) {
      event.preventDefault();
      moveRePairConfirmFocus(dirs[event.key]);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const el = document.activeElement;
      if (el && el.tagName === "BUTTON") el.click();
    } else if (event.key === "Escape") {
      event.preventDefault();
      if (!serverActionBusy) { playUiSound("back"); closeRePairConfirm(); }
    } else if (event.key === "Tab") {
      trapDialog(event, [rePairCancelBtn, rePairConfirmBtn]);
    }
    return;
  }
  if (optionsOpen) {
    // Modal options sheet (issue #105): arrows move between rows,
    // Enter clicks the focused row (Space keeps the native button
    // activation on keyup), Esc/B steps back, Tab traps. Every
    // other key is swallowed so nothing acts underneath.
    const dirs = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" };
    if (dirs[event.key]) {
      event.preventDefault();
      moveOptionsFocus(dirs[event.key]);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const el = document.activeElement;
      if (el && el.tagName === "BUTTON") el.click();
    } else if (event.key === "Escape") {
      event.preventDefault();
      playUiSound("back");
      optionsStepBack();
    } else if (event.key === "Tab") {
      trapDialog(event, optionsFocusable());
    }
    return;
  }
  // Modal launch view (#94 QA): Tab must not slip past it into
  // Settings underneath. Trap it between the failure view's two
  // buttons; while the steps run there is nothing to focus, so
  // ignore it. (The plain Tab -> Settings shortcut below only
  // applies once this view is hidden.)
  if (event.key === "Tab") {
    const launchTab = RetroNav.launchTabAction({
      launchVisible: !launchViewEl.hidden,
      failureOpen: launchFailureOpen,
    });
    if (launchTab === "trap") {
      trapDialog(event, [launchRetryBtn, launchBackBtn]);
      return;
    }
    if (launchTab === "ignore") {
      event.preventDefault();
      return;
    }
    // Issue #102 Low 1: while a notice button is showing, Tab
    // cycles on its buttons instead of opening Settings underneath.
    const noticeButtons = [noticeBtn, noticeSecondaryBtn].filter((b) => !b.hidden);
    if (noticeActive && isHome(currentScreen) && !noticeEl.hidden && noticeButtons.length) {
      trapDialog(event, noticeButtons);
      return;
    }
  }
  // Pairing screen (#158): Tab walks the card in order; Up/Down walk
  // the fields and actions (Left/Right stay the text caret in a field);
  // Enter submits from a field (native form submit) or presses a
  // focused button; Esc/B returns only from the repair view.
  if (currentScreen === "pairing") {
    if (pairingBusy) {
      if (event.key === "Tab") event.preventDefault();
      return;
    }
    if (event.key === "Tab") {
      trapDialog(event, pairingFocusable());
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      movePairingFocus(event.key === "ArrowDown" ? "down" : "up");
      return;
    }
    if (event.key === "Escape") {
      event.preventDefault();
      goBack();
    }
    return;
  }
  if (!isHome(currentScreen)) {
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
  } else if (event.key === "PageUp" || event.key === "PageDown") {
    event.preventDefault();
    switchSystem(event.key === "PageUp" ? -1 : 1);
  } else if (event.key === "Tab") {
    event.preventDefault();
    if (!busy) openSettings();
  } else if ((event.key === "l" || event.key === "L") && currentScreen === "library") {
    event.preventDefault();
    openLetterSheet();
  } else if (event.key === "y" || event.key === "Y") {
    // Y opens Downloads (#104); R is now the only refresh key.
    void openDownloads();
  } else if ((event.key === "x" || event.key === "X") && currentScreen === "library") {
    event.preventDefault();
    openOptionsForFocused();
  } else if (event.key === "r" || event.key === "R") {
    if (!playing) refreshGames();
  }
});

// Adaptive control hints (issue #81): legends follow the last
// deliberate input. Keyboard and mouse presses are reported from
// their own listeners below; the pad reports "gamepad" only on
// deliberate input (pressed button or stick past the deadzone),
// so an idle connected controller never overrides them.
let lastInputKind = null;
let hintModeNow = null;
function refreshHintMode() {
  const pads = navigator.getGamepads ? Array.from(navigator.getGamepads()) : [];
  const mode = RetroNav.hintMode({ last: lastInputKind, pads });
  if (mode === hintModeNow) return;
  hintModeNow = mode;
  document.body.dataset.inputMode = mode;
}
function noteInput(kind) {
  if (lastInputKind === kind) return;
  lastInputKind = kind;
  refreshHintMode();
}
window.addEventListener("gamepadconnected", refreshHintMode);
window.addEventListener("gamepaddisconnected", refreshHintMode);
document.addEventListener("mousedown", () => noteInput("mouse"));
// Mouse wheel browses the shelf/picker rows, like the D-pad.
let wheelAt = 0;
document.addEventListener("wheel", (event) => {
  noteInput("mouse");
  if (osk.open || cacheOpen || downloadsOpen || saveConflictOpen || userPickerOpen || quickOpen || !isHome(currentScreen) || busy || playing) return;
  if (Math.abs(event.deltaY) < 4) return;
  const now = Date.now();
  if (now - wheelAt < 250) return;
  wheelAt = now;
  handleDirection(event.deltaY > 0 ? "right" : "left");
}, { passive: true });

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
  // First pad input counts as the gesture that unlocks room music.
  if (!musicUnlocked && (pad.buttons.some((b) => RetroNav.buttonPressed(b))
    || Math.abs(pad.axes[0] || 0) > 0.5 || Math.abs(pad.axes[1] || 0) > 0.5)) unlockMusic();
  // Deliberate pad input switches the legends to this pad's hints.
  if (pad.buttons.some((b) => RetroNav.buttonPressed(b))
    || Math.abs(pad.axes[0] || 0) > 0.5 || Math.abs(pad.axes[1] || 0) > 0.5) noteInput("gamepad");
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
    // X deletes, Y toggles Shift, and Menu applies the edit.
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 2)) oskAction("back");
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 3)) oskAction("shift");
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 9)) closeOsk(true);
  } else {
    // X on the Downloads screen: cancel or clear (#104). This
    // branch owns button 2 while Downloads is open, so the
    // options sheet below must stay closed there (#105 QA).
    if (downloadsOpen && RetroNav.edgePressed(padPrevButtons, pad.buttons, 2)) {
      void downloadsAction("secondary");
    }
    // X opens the focused game's options sheet (issue #105),
    // never over the Downloads screen or the letter sheet.
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 2) && !optionsOpen && !letterSheetOpen && !downloadsOpen && !userPickerOpen && !quickOpen) {
      openOptionsForFocused();
    }
    // Y opens Downloads on both home screens (#104); R (keyboard
    // only) is now the only refresh key. Y must not open
    // Downloads over the options sheet either (#105 QA).
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 3) && isHome(currentScreen) && !letterSheetOpen && !downloadsOpen && !optionsOpen && !saveConflictOpen && !userPickerOpen && !quickOpen) {
      void openDownloads();
    }
    // LB / RB: the previous / next system. Inside a library that
    // switches shelf (#30: on the systems screen it moves the focus,
    // wrapping like the D-pad, so the legend can show it there too).
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 4) && !letterSheetOpen && !downloadsOpen && !optionsOpen && !saveConflictOpen && !userPickerOpen && !quickOpen) {
      if (currentScreen === "library") switchSystem(-1);
      else if (currentScreen === "systems") handleDirection("left");
    }
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 5) && !letterSheetOpen && !downloadsOpen && !optionsOpen && !saveConflictOpen && !userPickerOpen && !quickOpen) {
      if (currentScreen === "library") switchSystem(1);
      else if (currentScreen === "systems") handleDirection("right");
    }
    if ((RetroNav.edgePressed(padPrevButtons, pad.buttons, 6) || RetroNav.edgePressed(padPrevButtons, pad.buttons, 7)) && !letterSheetOpen && !downloadsOpen && !optionsOpen && !userPickerOpen && !quickOpen) {
      openLetterSheet();
    }
    if (RetroNav.edgePressed(padPrevButtons, pad.buttons, 9) && !busy && !letterSheetOpen && !downloadsOpen && !optionsOpen && !saveConflictOpen && !userPickerOpen) {
      if (cacheOpen) closeCache();
      // Menu/Start toggles the avatar quick menu on the home
      // screens (v3); Settings stays one action inside it.
      else if (quickOpen) closeQuickProfile();
      // Modal launch view (#94 QA): Menu/Start must not open Settings
      // underneath it while the steps run or the failure waits.
      else if (RetroNav.settingsBlockedByLaunch(!launchViewEl.hidden)) { /* modal launch view: Menu does nothing */ }
      else if (isHome(currentScreen)) openQuickProfile();
      // First-access pairing: Menu opens the avatar quick menu (the pad
      // way into Settings). Repair keeps focus on the form; B goes back.
      else if (currentScreen === "pairing" && !paired) openQuickProfile();
      else if (currentScreen === "pairing") { /* repair view: no quick menu */ }
      else goHome();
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

// Launch view (issue #94): full-screen Preparing / Checking /
// Opening steps on the existing play_game progress events, then
// the failure phase on the existing error text. Built only from
// those paths: no new backend events, and no cancel control
// (there is no cancel command to offer).
let launchGame = null;
let launchFailureOpen = false;

function fillLaunchGame(game) {
  launchTitleEl.textContent = game.title;
  launchSystemEl.textContent = systemName(game.system_id);
  launchCoverSystemEl.textContent = systemName(game.system_id);
  launchCoverNameEl.textContent = game.title;
  launchCoverEl.style.background = tileColor(game);
  const src = RetroNav.displayImageSrc(game.cover);
  const showTileText = () => {
    launchCoverSystemEl.hidden = false;
    launchCoverNameEl.hidden = false;
  };
  if (src) {
    launchCoverImgEl.hidden = false;
    launchCoverSystemEl.hidden = true;
    launchCoverNameEl.hidden = true;
    launchCoverImgEl.onerror = () => {
      launchCoverImgEl.hidden = true;
      showTileText();
    };
    launchCoverImgEl.src = src;
  } else {
    launchCoverImgEl.hidden = true;
    launchCoverImgEl.removeAttribute("src");
    showTileText();
  }
}

function renderLaunchLegend() {
  const visible = !launchViewEl.hidden;
  const failure = visible && launchFailureOpen;
  const running = visible && !launchFailureOpen;
  launchLegendEl.hidden = !visible;
  if (!visible) return;
  launchLegendRetryEl.hidden = !failure;
  launchLegendBackEl.hidden = !failure;
  launchLegendDownloadsEl.hidden = !running;
  launchLegendCancelEl.hidden = !(running && job && job.cancellable);
}

function renderLaunchSteps() {
  if (launchViewEl.hidden || launchFailureOpen) return;
  const step = RetroNav.launchStepFor(job);
  launchStepsEl.querySelectorAll("li").forEach((li) => {
    const i = Number(li.dataset.step);
    li.classList.toggle("done", i < step);
    li.classList.toggle("current", i === step);
  });
  launchDetailEl.textContent = job ? job.text : "";
  launchDetailEl.hidden = !job || !job.text;
  const pct = job ? Math.round(job.pct) : 0;
  const showProgress = !!(job && job.hasProgress);
  launchProgressRowEl.hidden = !showProgress;
  launchProgressEl.value = showProgress ? pct : 0;
  launchProgressPctEl.textContent = showProgress ? pct + "%" : "";
  const canCancel = !!(job && job.cancellable);
  const cancelWasHidden = launchCancelBtn.hidden;
  launchCancelBtn.hidden = !canCancel;
  launchCancelBtn.disabled = !canCancel || launchCancelBusy;
  renderLaunchLegend();
  if (canCancel && cancelWasHidden && !launchCancelBusy && document.activeElement === document.body) {
    launchCancelBtn.focus({ preventScroll: true });
  }
}

function showLaunchView(game) {
  launchGame = game;
  launchFailureOpen = false;
  launchCancelBusy = false;
  fillLaunchGame(game);
  launchFailEl.hidden = true;
  launchStepsEl.hidden = false;
  launchViewEl.hidden = false;
  renderLaunchSteps();
}

function hideLaunchView() {
  launchViewEl.hidden = true;
  launchFailureOpen = false;
  launchGame = null;
  launchLegendEl.hidden = true;
  launchCancelBtn.hidden = true;
  launchProgressRowEl.hidden = true;
}

function showLaunchFailure(game, errorText) {
  launchGame = game;
  fillLaunchGame(game);
  launchFailureOpen = true;
  launchStepsEl.hidden = true;
  launchDetailEl.hidden = true;
  launchProgressRowEl.hidden = true;
  launchCancelBtn.hidden = true;
  launchCancelBtn.disabled = true;
  const copy = RetroNav.launchFailureCopy(errorText);
  launchFailTextEl.textContent = copy.message;
  launchFailDetailEl.textContent = copy.detail;
  launchFailDetailEl.hidden = !copy.detail;
  launchFailEl.hidden = false;
  launchViewEl.hidden = false;
  renderLaunchLegend();
  launchRetryBtn.focus();
}

function dismissLaunchFailure() {
  hideLaunchView();
  launchRetryBtn.blur();
  launchBackBtn.blur();
}

async function cancelLaunchDownload() {
  if (launchViewEl.hidden || launchFailureOpen || launchCancelBusy) return;
  if (!job || !job.cancellable || !launchGame) return;
  launchCancelBusy = true;
  launchCancelBtn.disabled = true;
  playUiSound("back");
  try {
    await invoke("cancel_download", { gameId: job.id });
  } catch (e) {
    launchCancelBusy = false;
    if (!launchViewEl.hidden && !launchFailureOpen && job && job.cancellable) {
      launchCancelBtn.disabled = false;
    }
    return;
  }
  hideLaunchView();
}

function setJob(pct, text, opts = {}) {
  if (!job) return;
  job.pct = Math.max(0, Math.min(100, pct));
  job.text = text;
  job.hasProgress = true;
  if (opts.cancellable) job.cancellable = job.pct < 100;
  if (/^(Checking|Conferindo)/.test(text)) job.seenChecking = true;
  renderPlayState(false);
  renderLaunchSteps();
}

async function play(gameId, title) {
  if (playing) return;
  playing = true;
  playError = null;
  launchCancelBusy = false;
  job = {
    id: gameId, title, pct: 0, text: t("launch.gettingReady"),
    seenChecking: false, hasProgress: false, cancellable: false,
  };
  setStatus("");
  renderPlayState(true);
  showLaunchView(currentGames.find((g) => g.id === gameId) || { id: gameId, title, system_id: "" });
  // Launching a game silences the room; it stays silent while the
  // emulator runs and returns when the client window is refocused
  // (or right away when the launch fails, in the catch below).
  musicGameSuspended = true;
  syncMusic();
  try {
    const result = await invoke("play_game", { gameId });
    hideLaunchView();
    startedId = gameId;
    // A session may have written saves: drop the stale count so
    // the next facts render refetches it (issue #105).
    delete saveLists[gameId];
    delete saveCounts[gameId];
    lastPlayed[gameId] = Math.floor(Date.now() / 1000);
    systemsDirty = true;
    writeStore("retro-hub.played", lastPlayed);
    const game = currentGames.find((g) => g.id === gameId);
    if (game && game.cached === false) game.cached = true;
    const started = t("status.started", { title: result.title });
    setStatus(started);
    setTimeout(() => { if (statusEl.textContent === started) setStatus(""); }, 8000);
  } catch (e) {
    musicGameSuspended = false;
    syncMusic();
    const stopKind = RetroNav.downloadStopKind(e);
    if (stopKind) {
      // Paused or cancelled on purpose (#175): back to the library
      // with a plain status line, not the launch-failure view.
      hideLaunchView();
      const key = stopKind === "paused"
        ? "status.downloadPaused"
        : stopKind === "stopped"
          ? "status.downloadStopped"
          : "status.downloadCancelled";
      setStatus(t(key, { title }));
      return;
    }
    if (String(e).includes("save conflict cancelled")) {
      // The conflict ended without a pick — the player
      // cancelled, or Rust resolved as Cancel after its answer
      // timeout while this dialog was still open here. Close
      // the dialog either way so keys are not trapped behind
      // it: nothing was written or uploaded and the game must
      // not launch. Back to the shelf with a plain line, no
      // failure view.
      closeSaveConflict();
      hideLaunchView();
      setStatus(t("status.saveConflictCancelled", { title }));
      return;
    }
    playError = { id: gameId, text: t("play.errorPrefix", { error: String(e) }) };
    showLaunchFailure(
      currentGames.find((g) => g.id === gameId) || { id: gameId, title, system_id: "" },
      String(e)
    );
    const focused = currentGames[focusedIndex];
    if (currentScreen !== "library" || !focused || focused.id !== gameId) {
      setStatus(t("status.couldNotStart", { title }));
    }
  } finally {
    playing = false;
    job = null;
    launchCancelBusy = false;
    renderPlayState(true);
  }
}

if (listen) {
  listen("xenia-progress", (event) => {
    const p = event.payload;
    const pct = p.totalBytes > 0 ? Math.round((100 * p.downloadedBytes) / p.totalBytes) : 0;
    const size = formatSize(p.downloadedBytes) + (p.totalBytes > 0 ? t("size.of", { total: formatSize(p.totalBytes) }) : "");
    const text = t("launch.downloading.xenia", { size });
    if (job) setJob(pct, text);
    else setStatus(text);
  }).catch(() => {});

  // RetroArch auto-install (#127): the same launch-view progress,
  // naming the emulator download, then the cores download.
  // PPSSPP auto-install (issue #26): same launch-view progress.
  listen("ppsspp-progress", (event) => {
    const p = event.payload;
    const pct = p.totalBytes > 0 ? Math.round((100 * p.downloadedBytes) / p.totalBytes) : 0;
    const size = formatSize(p.downloadedBytes) + (p.totalBytes > 0 ? t("size.of", { total: formatSize(p.totalBytes) }) : "");
    const text = t("launch.downloading.ppsspp", { size });
    if (job) setJob(pct, text);
    else setStatus(text);
  }).catch(() => {});

  listen("retroarch-progress", (event) => {
    const p = event.payload;
    const pct = p.totalBytes > 0 ? Math.round((100 * p.downloadedBytes) / p.totalBytes) : 0;
    const size = formatSize(p.downloadedBytes) + (p.totalBytes > 0 ? t("size.of", { total: formatSize(p.totalBytes) }) : "");
    const text = t(p.stage === "cores" ? "launch.downloading.cores" : "launch.downloading.retroarch", { size });
    if (job) setJob(pct, text);
    else setStatus(text);
  }).catch(() => {});

  listen("download-progress", (event) => {
    const p = event.payload;
    // Keep an open Downloads screen live (#104), throttled
    // (#108); the launch view below still owns the shelf state.
    if (downloadsOpen) scheduleDownloadsRefresh();
    if (!job || p.gameId !== job.id || !(p.totalBytes > 0)) return;
    const pct = Math.round((100 * p.downloadedBytes) / p.totalBytes);
    setJob(pct, pct < 100
      ? t("launch.downloading", { done: formatSize(p.downloadedBytes), total: formatSize(p.totalBytes) })
      : t("launch.checkingFiles"), { cancellable: pct < 100 });
  }).catch(() => {});

  // Save conflict (issue #6, slice 2): play_game is blocked in
  // Rust waiting for the player's pick in this dialog.
  listen("save-conflict", (event) => {
    openSaveConflict(event.payload);
  }).catch(() => {});

  // Save sync notices (issue #6): plain text from the backend,
  // shown in the status line like other one-line messages.
  listen("save-notice", (event) => {
    const text = event.payload && event.payload.message;
    if (typeof text === "string" && text) setStatus(text);
  }).catch(() => {});

  listen("update-progress", (event) => {
    const p = event.payload;
    lastUpdateProgress = p;
    // The total comes from the release feed: clamp so a lying or
    // missing total can never produce a nonsense bar (#74 review).
    const rawPct = p.totalBytes > 0 ? Math.round((100 * p.downloadedBytes) / p.totalBytes) : 0;
    const pct = Math.min(100, Math.max(0, rawPct));
    updateProgressEl.hidden = false;
    updateProgressEl.value = pct;
    updateDetailEl.hidden = false;
    updateDetailEl.textContent = t("update.downloadingProgress", {
      done: formatSize(p.downloadedBytes),
      total: p.totalBytes > 0 ? t("update.of", { total: formatSize(p.totalBytes) }) : "",
    });
  }).catch(() => {});
}

noticeBtn.addEventListener("click", playCurrent);
noticeSecondaryBtn.addEventListener("click", () => {
  if (noticeActive && noticeSecondaryAction) {
    playUiSound("confirm");
    noticeSecondaryAction();
  }
});
launchCancelBtn.addEventListener("click", () => { void cancelLaunchDownload(); });
launchCancelBtn.addEventListener("mouseenter", () => {
  if (!launchCancelBtn.hidden && !launchCancelBtn.disabled) launchCancelBtn.focus();
});
launchRetryBtn.addEventListener("click", () => {
  const game = launchGame;
  hideLaunchView();
  if (game) play(game.id, game.title);
});
launchBackBtn.addEventListener("click", dismissLaunchFailure);
updateBtn.addEventListener("click", () => openMenu("about"));
document.getElementById("menu-refresh").addEventListener("click", () => { void refreshGames(); });
profileBtn.addEventListener("click", () => {
  if (quickOpen) closeQuickProfile();
  else openQuickProfile();
});
backBtn.addEventListener("click", goBack);
systemBtn.addEventListener("click", () => { if (!busy) navigate("systems", "back"); });
window.addEventListener("focus", refreshQuietly);
// Back in the client window after a game: bring the room music back.
window.addEventListener("focus", () => {
  if (!musicGameSuspended) return;
  musicGameSuspended = false;
  syncMusic();
});
function updateClock() {
  const now = new Date();
  clockEl.textContent =
    String(now.getHours()).padStart(2, "0") + ":" + String(now.getMinutes()).padStart(2, "0");
}
updateClock();
setInterval(updateClock, 20000);
applyScreen("systems");
applyLanguage();
refreshHintMode();
if (navigator.getGamepads) pollGamepad();
loadConfig().then((ok) => {
  if (ok && paired) refreshGames().then(() => maybeShowUserPickerAtStartup());
  checkForUpdateAtStartup();
});
// Tell i18n.js that app.js owns translation from here on: its fallback
// DOMContentLoaded apply must not overwrite dynamic labels (update
// status, save chip, language row) that the app already painted.
window.__retroHubClientBooted = true;

