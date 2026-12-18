"use strict";

// Admin S1+S2 (issues #36/#37): read-only Platforms index, one
// platform's game grid, and the game detail screens (Overview,
// Files, Metadata), rendered from the real /api/systems,
// /api/games and /api/games/{id}/detail data in the approved R3
// dark design. Covers are neutral slots until S4. Hash routing
// mirrors the R3 mock (#/platforms, #/platform/<id>,
// #/game/<id>[/files|/metadata]).

const I18n = window.RetroAdminI18n;
const Logic = window.RetroAdminLogic;

function langOverride() {
  const fromHash = (location.hash.split("?")[1] || "");
  const q = new URLSearchParams(fromHash);
  if (q.get("lang")) return q.get("lang");
  return new URLSearchParams(location.search).get("lang");
}
const BROWSER_LANGS = navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language];
let LANG = I18n.pickLanguage(BROWSER_LANGS, langOverride() || (I18n.readStoredLang ? I18n.readStoredLang() : "") || undefined);
let t = I18n.createTranslator(LANG).t;
document.documentElement.lang = LANG;

const P = {
  search: '<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>',
  grid: '<rect x="4" y="4" width="6.5" height="6.5" rx="1.2"/><rect x="13.5" y="4" width="6.5" height="6.5" rx="1.2"/><rect x="4" y="13.5" width="6.5" height="6.5" rx="1.2"/><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.2"/>',
  list: '<path d="M8 6h12M8 12h12M8 18h12"/><circle cx="4.5" cy="6" r=".6"/><circle cx="4.5" cy="12" r=".6"/><circle cx="4.5" cy="18" r=".6"/>',
  up: '<path d="M12 19V5M6 11l6-6 6 6"/>', down: '<path d="M12 5v14M6 13l6 6 6-6"/>',
  xc: '<circle cx="12" cy="12" r="8.5"/><path d="m9 9 6 6M15 9l-6 6"/>',
  image: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><circle cx="9" cy="10" r="1.5"/><path d="m4.5 17.5 5-5 3.5 3.5 2.5-2.5 4 4"/>',
  copy: '<rect x="8" y="8" width="11" height="11" rx="2"/><path d="M5 15V6a2 2 0 0 1 2-2h9"/>',
  file: '<path d="M7 3.5h7l4 4V20a.5.5 0 0 1-.5.5h-10.5a.5.5 0 0 1-.5-.5V4a.5.5 0 0 1 .5-.5z"/><path d="M14 3.5V8h4.5"/>',
  folder: '<path d="M3.5 7a1.5 1.5 0 0 1 1.5-1.5h4l2 2.5H19a1.5 1.5 0 0 1 1.5 1.5v8A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5z"/>',
  pin: '<path d="M12 21s6-5.4 6-10.5a6 6 0 1 0-12 0C6 15.6 12 21 12 21z"/><circle cx="12" cy="10.5" r="2.2"/>',
  home: '<path d="M4 11.5 12 4l8 7.5"/><path d="M6 10v9h12v-9"/>',
  db: '<ellipse cx="12" cy="5.5" rx="7.5" ry="2.8"/><path d="M4.5 5.5v13c0 1.6 3.4 2.8 7.5 2.8s7.5-1.2 7.5-2.8v-13"/><path d="M4.5 12c0 1.6 3.4 2.8 7.5 2.8s7.5-1.2 7.5-2.8"/>',
  gamepad: '<path d="M7 8h10a5 5 0 0 1 5 5v1.5a2.5 2.5 0 0 1-4.3 1.7L16 14.5H8l-1.7 1.7A2.5 2.5 0 0 1 2 14.5V13a5 5 0 0 1 5-5z"/><path d="M7.5 11v3M6 12.5h3"/><circle cx="16" cy="11.5" r=".6"/><circle cx="18" cy="13.5" r=".6"/>',
  scan: '<path d="M4 8V5.5A1.5 1.5 0 0 1 5.5 4H8M16 4h2.5A1.5 1.5 0 0 1 20 5.5V8M20 16v2.5a1.5 1.5 0 0 1-1.5 1.5H16M8 20H5.5A1.5 1.5 0 0 1 4 18.5V16"/><path d="M4 12h16"/>',
  book: '<path d="M5 4a1.5 1.5 0 0 1 1.5-1.5H19v15H6.5A1.5 1.5 0 0 0 5 19z"/><path d="M5 19a1.5 1.5 0 0 1 1.5-1.5H19"/>',
  trophy: '<path d="M8 4h8v5a4 4 0 0 1-8 0z"/><path d="M8 5.5H5a3 3 0 0 0 3.2 3M16 5.5h3a3 3 0 0 1-3.2 3"/><path d="M12 13v3M8.5 20h7M10 16h4l.5 4h-5z"/>',
  globe: '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.4 2.3 3.6 5.2 3.6 8.5s-1.2 6.2-3.6 8.5c-2.4-2.3-3.6-5.2-3.6-8.5S9.6 5.8 12 3.5z"/>',
  hashico: '<path d="M9 4 7 20M17 4l-2 16M4.5 9h16M4 15h16"/>',
};
// Recognizable provider glyphs (prototype PROVIDER_ICONS, issue #92).
// Only providers the server endpoint really reports (slice B):
// wikidata, libretro thumbnails, hasheous.
const PROVIDER_ICONS = { libretro: "image", wikidata: "globe", hasheous: "hashico" };
const ico = (n) => '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + P[n] + "</svg>";
const esc = Logic.esc;
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => Array.from(r.querySelectorAll(s));

// Short code per system (from the R3 mock); unknown future
// systems fall back to their initials. Per-system hues live in
// style.css (.hue-<id> classes) because the admin CSP allows no
// inline styles.
const SYSTEM_META = {
  xbox360: { short: "X360" },
  snes: { short: "SNES" },
  gba: { short: "GBA" },
  gb: { short: "GB" },
  gbc: { short: "GBC" },
  nds: { short: "NDS" },
  psp: { short: "PSP" },
};
// Ids with a shipped controller photo (issue #119): gb/gbc/nds/psp have
// none yet (preview-only art, license decision pending), so they
// keep the typeset tile instead of requesting a 404 asset.
const SYSTEM_PHOTOS = { xbox360: true, snes: true, gba: true };
function metaOf(system) {
  if (SYSTEM_META[system.id]) return SYSTEM_META[system.id];
  return { short: String(system.name || system.id).slice(0, 4).toUpperCase() };
}
function hueClass(system) {
  return SYSTEM_META[system.id] ? " hue-" + system.id : "";
}
const hasPhoto = (id) => Object.prototype.hasOwnProperty.call(SYSTEM_PHOTOS, id);

let SYSTEMS = [], GAMES = [], LOADED = false, LOAD_FAILED = false;
let PROVIDERS = null, PROVIDERS_FAILED = false, PROVIDERS_INFLIGHT = false;
let MACHINES = null, MACHINES_FAILED = false, MACHINES_INFLIGHT = false;
const S = { view: "grid", sort: "name", dir: 1, pfq: "", pq: "", sq: "", psort: "name", attn: false };
function ensureProviders() {
  if (PROVIDERS !== null || PROVIDERS_FAILED || PROVIDERS_INFLIGHT) return;
  PROVIDERS_INFLIGHT = true;
  fetch("/admin/api/providers")
    .then((r) => {
      if (r.status === 401) { location.href = "/admin/login"; throw new Error("unauthorized"); }
      return r.ok ? r.json() : Promise.reject(new Error("providers " + r.status));
    })
    .then((rows) => { PROVIDERS = Array.isArray(rows) ? rows : []; })
    .catch(() => { PROVIDERS_FAILED = true; })
    .finally(() => {
      PROVIDERS_INFLIGHT = false;
      if (parse().p[0] === "sources") render();
    });
}
function ensureMachines() {
  if (MACHINES !== null || MACHINES_FAILED || MACHINES_INFLIGHT) return;
  MACHINES_INFLIGHT = true;
  fetch("/admin/api/machines")
    .then((r) => {
      if (r.status === 401) { location.href = "/admin/login"; throw new Error("unauthorized"); }
      return r.ok ? r.json() : Promise.reject(new Error("machines " + r.status));
    })
    .then((rows) => { MACHINES = Array.isArray(rows) ? rows : []; })
    .catch(() => { MACHINES_FAILED = true; })
    .finally(() => {
      MACHINES_INFLIGHT = false;
      if (parse().p[0] === "machines") render();
    });
}
function machinesWrite(id, method, body) {
  return fetch("/admin/api/machines/" + encodeURIComponent(id) + "/systems", {
    method,
    headers: Object.assign(
      { "x-admin-csrf": csrfToken() },
      body ? { "content-type": "application/json" } : {},
    ),
    body: body ? JSON.stringify(body) : undefined,
  }).then((r) => (r.ok ? r.json() : Promise.reject(new Error("machine write " + r.status))));
}
const sysById = () => Object.fromEntries(SYSTEMS.map((s) => [s.id, s]));
const gamesOf = (sid) => GAMES.filter((g) => g.system_id === sid);
const summaries = () => Logic.summarizeSystems(SYSTEMS, GAMES);

function langSwitchHTML() {
  return '<div class="langseg" role="group" aria-label="' + esc(t("nav.language")) + '">' +
    [["en", "EN"], ["pt-BR", "PT"]].map(([code, label]) =>
      '<button type="button" data-set-lang="' + code + '" aria-pressed="' + (LANG === code) + '" lang="' + code + '">' + label + "</button>",
    ).join("") + "</div>";
}
function topbar(active) {
  const link = (href, key, icon) =>
    '<a href="' + href + '"' + (active === key ? ' aria-current="page"' : "") + ">" + ico(icon) + esc(t("nav." + key)) + "</a>";
  return '<header class="top"><a class="brand" href="#/home">Retro Hub<em>Admin</em></a>' +
    '<nav class="nav" aria-label="' + esc(t("nav.main")) + '">' +
    link("#/home", "home", "home") + link("#/platforms", "platforms", "grid") +
    link("#/search", "search", "search") + link("#/sources", "sources", "db") +
    link("#/machines", "machines", "gamepad") +
    '</nav><div class="topacts">' + langSwitchHTML() +
    '<button type="button" id="logout-btn" class="logoutbtn">' + esc(t("nav.logout")) + "</button></div></header>";
}

// Cache-bust for cover images after an apply/remove (issue #7):
// the server version marker changes with the file, and this
// per-session stamp covers the listed-game object too.
const COVER_BUST = new Map();
function coverImgSrc(game) {
  const v = COVER_BUST.get(game.id) || game.cover_version;
  return "/admin/games/" + game.id + "/image/cover" + (v ? "?v=" + encodeURIComponent(v) : "");
}
function coverSlot(game, detail) {
  const s = sysById()[game.system_id] || { id: game.system_id, name: game.system_id };
  const m = metaOf(s);
  // S4 + issue #92 Low 2: detail.media.cover.present is the
  // authority when a detail payload is loaded (a deleted
  // sidecar file must show "No cover", not a broken image);
  // grid listings without a detail fall back to game.cover.
  if (Logic.mediaPresent(detail, "cover", game)) {
    return '<div class="art hascover' + hueClass(s) + '" aria-hidden="true">' +
      '<img class="coverimg" alt="" src="' + esc(coverImgSrc(game)) + '"></div>';
  }
  // V4 no-cover slot (issue #84): system code (+ year when the
  // server reports one), the title, and an honest "No cover"
  // marker. Nothing is invented for missing fields.
  const code = esc(m.short) + (game.year == null ? "" : " \u00b7 " + esc(game.year));
  return '<div class="art' + hueClass(s) + '" aria-hidden="true">' +
    '<span class="art-code">' + code + '</span><span class="art-title">' + esc(game.title) + "</span>" +
    '<span class="art-foot"><span class="pillwarn">' + esc(t("cover.none")) + "</span></span></div>";
}

function gcard(game) {
  const s = sysById()[game.system_id] || { id: game.system_id, name: game.system_id };
  // Title attribute carries the full title when the 2-line clamp
  // truncates it (S1 review finding).
  return '<a class="gc" href="#/game/' + game.id + '" data-l="' + Logic.letterOf(game.title) + '">' + coverSlot(game) +
    '<div class="gt" title="' + esc(game.title) + '">' + esc(game.title) + '</div><div class="gsub">' + esc(s.name) + "</div></a>";
}

function listTable(list) {
  const dash = "\u2014";
  return '<div class="tblwrap"><table class="tbl"><thead><tr><th>' + esc(t("list.game")) + '</th><th class="num">' + esc(t("list.year")) +
    '</th><th>' + esc(t("list.genre")) + '</th><th class="num">' + esc(t("list.size")) + "</th></tr></thead><tbody>" +
    list.map((g) => {
      const s = sysById()[g.system_id] || { id: g.system_id, name: g.system_id };
      return '<tr><td><span class="nm"><span class="thumb' + hueClass(s) + '"></span><a href="#/game/' + g.id + '" title="' + esc(g.title) + '">' + esc(g.title) + "</a></span></td>" +
        '<td class="num">' + (g.year == null ? dash : esc(g.year)) + "</td>" +
        "<td>" + (g.genre ? esc(g.genre) : '<span class="mut">' + dash + "</span>") + "</td>" +
        '<td class="num">' + esc(I18n.formatSize(g.size_bytes, LANG)) + "</td></tr>";
    }).join("") + "</tbody></table></div>";
}

function railHTML(list) {
  const have = new Set(list.map((g) => Logic.letterOf(g.title)));
  return '<nav class="rail" aria-label="' + esc(t("rail.jump")) + '">' + ["#"].concat("ABCDEFGHIJKLMNOPQRSTUVWXYZ".split("")).map((l) =>
    have.has(l)
      ? '<button class="has" data-letter="' + l + '" aria-label="' + esc(t("rail.jumpTo") + " " + l) + '">' + l + "</button>"
      : '<button tabindex="-1" aria-hidden="true">' + l + "</button>",
  ).join("") + "</nav>";
}

function emptyBox(titleKey, hintKey, btn) {
  return '<div class="empty"><b>' + esc(t(titleKey)) + "</b>" + esc(t(hintKey)) +
    (btn ? '<br><button class="btn" data-act="' + btn[0] + '">' + esc(t(btn[1])) + "</button>" : "") + "</div>";
}

function resultsHTML(list) {
  if (!list.length) return emptyBox("games.emptyTitle", "games.emptyHint", ["resetf", "games.clearFilters"]);
  return S.view === "list" ? listTable(list) : '<div class="grid" data-nav>' + list.map(gcard).join("") + "</div>";
}

function toolbar(o) {
  const sortSeg = '<div class="seg" role="group" aria-label="' + esc(t("sort.by")) + '">' +
    [["name", t("sort.name")], ["year", t("sort.year")], ["size", t("sort.size")]].map(([k, label]) =>
      '<button data-sort="' + k + '" aria-pressed="' + (S.sort === k) + '">' + esc(label) + "</button>").join("") + "</div>";
  const dirSeg = '<div class="seg" role="group" aria-label="' + esc(t("order.label")) + '">' +
    '<button data-dir="1" aria-pressed="' + (S.dir === 1) + '" aria-label="' + esc(t("order.ascending")) + '">' + ico("up") + "</button>" +
    '<button data-dir="-1" aria-pressed="' + (S.dir === -1) + '" aria-label="' + esc(t("order.descending")) + '">' + ico("down") + "</button></div>";
  const viewSeg = '<div class="seg" role="group" aria-label="' + esc(t("view.label")) + '">' +
    '<button data-view="grid" aria-pressed="' + (S.view === "grid") + '" aria-label="' + esc(t("view.grid")) + '">' + ico("grid") + "</button>" +
    '<button data-view="list" aria-pressed="' + (S.view === "list") + '" aria-label="' + esc(t("view.list")) + '">' + ico("list") + "</button></div>";
  return '<div class="toolbar"><label class="field"><span class="ic">' + ico("search") + "</span>" +
    '<input id="' + o.id + '" data-search type="search" autocomplete="off" placeholder="' + esc(t(o.ph)) + '" value="' + esc(o.val) + '" aria-label="' + esc(t(o.label)) + '">' +
    (o.val ? '<button class="clr" data-act="clear" aria-label="' + esc(t("filter.clear")) + '">' + ico("xc") + "</button>" : "") +
    '</label><span class="sp"></span>' +
    '<button class="btn attnbtn" data-act="attn" aria-pressed="' + S.attn + '">' + esc(t("games.needsAttention")) + "</button>" +
    sortSeg + dirSeg + viewSeg + "</div>";
}

// Section strip (issue #92 Low 1): plain nav links with
// aria-current on the active section only. The full tabs
// pattern (tablist/tabpanel/aria-controls) does not fit
// hash-routed pages, so this is deliberately plain navigation.
// Items: { href, label, current, extra }.
function tabstrip(items, ariaLabel) {
  return '<nav class="tabs" aria-label="' + esc(ariaLabel) + '">' + items.map((it) =>
    '<a data-tablink href="' + esc(it.href) + '"' + (it.current ? ' aria-current="page"' : "") + ">" +
    esc(it.label) + (it.extra || "") + "</a>",
  ).join("") + "</nav>";
}

function tilesHTML(rows) {
  if (!rows.length) return emptyBox("platforms.emptyTitle", "platforms.emptyHint", null);
  return rows.map(({ system: s, count, attention }) => {
    const m = metaOf(s);
    const img = hasPhoto(s.id)
      ? '<img alt="" src="/admin/assets/' + esc(s.id) + '.png">'
      : '<span class="tile' + hueClass(s) + '">' + esc(m.short.slice(0, 4)) + "</span>";
    return '<a class="ptile" href="#/platform/' + esc(s.id) + '"><span class="pimg">' + img + "</span><b>" +
      esc(s.name) + '</b><span class="n">' + esc(I18n.gamesCount(count, LANG)) + "</span>" +
      (attention ? '<span class="n attn">' + esc(I18n.attentionCount(attention, LANG)) + "</span>" : "") + "</a>";
  }).join("");
}

function pPlatforms() {
  const rows = Logic.sortSummaries(Logic.filterSystems(summaries(), S.pq), S.psort);
  const psortSeg = '<div class="seg" role="group" aria-label="' + esc(t("sort.by")) + '">' +
    [["name", t("sort.name")], ["games", t("sort.games")], ["size", t("sort.size")]].map(([k, label]) =>
      '<button data-psort="' + k + '" aria-pressed="' + (S.psort === k) + '">' + esc(label) + "</button>").join("") + "</div>";
  return '<main class="page"><div class="pagehead"><h1>' + esc(t("platforms.title")) + '</h1><span class="count" id="pcount">' + rows.length + "</span></div>" +
    '<div class="toolbar"><label class="field"><span class="ic">' + ico("search") + "</span>" +
    '<input id="pq" data-search type="search" autocomplete="off" placeholder="' + esc(t("platforms.filterPlaceholder")) + '" value="' + esc(S.pq) + '" aria-label="' + esc(t("platforms.filterLabel")) + '">' +
    (S.pq ? '<button class="clr" data-act="clear" aria-label="' + esc(t("filter.clear")) + '">' + ico("xc") + "</button>" : "") +
    '</label><span class="sp"></span>' + psortSeg + "</div>" +
    '<div class="ptiles" id="ptiles" data-nav>' + tilesHTML(rows) + "</div></main>";
}

function pPlatform(id) {
  const s = sysById()[id];
  if (!s) return pNotFound();
  const m = metaOf(s);
  const all = gamesOf(id);
  const filtered = S.attn ? all.filter(Logic.needsAttention) : all;
  const list = Logic.sortGames(Logic.filterByTitle(filtered, S.pfq), S.sort, S.dir);
  const img = hasPhoto(s.id)
    ? '<img alt="" src="/admin/assets/' + esc(s.id) + '.png">'
    : '<span class="tile' + hueClass(s) + '">' + esc(m.short.slice(0, 4)) + "</span>";
  const showRail = S.view === "grid" && S.sort === "name" && list.length > 0;
  const body = toolbar({ id: "pf", ph: "platform.filterPlaceholder", label: "platform.filterLabel", val: S.pfq }) +
    '<div id="results">' + resultsHTML(list) + "</div>";
  return '<main class="page"><div class="phead"><div class="pimg">' + img + "</div><div><h1>" + esc(s.name) + "</h1>" +
    '<div class="stats"><div class="stat"><b>' + all.length + "</b><span>" + esc(t("platform.games")) + "</span></div>" +
    '<div class="stat"><b>' + esc(I18n.formatSize(Logic.totalBytes(all), LANG)) + "</b><span>" + esc(t("platform.onDisk")) + "</span></div></div></div></div>" +
    '<div data-panel tabindex="-1">' + body + "</div>" +
    (showRail ? railHTML(list) : "") + "</main>";
}

/* ---------- game detail (S2) ---------- */
// Detail payloads (game + files) load on demand from
// /api/games/{id}/detail and cache by id for the session.
const DETAIL = new Map();
const DETAIL_INFLIGHT = new Set();
// Ids whose detail fetch failed (S2 review Low 1): the Files tab
// shows an error with retry instead of sticking on "Loading".
// A retry clears the id here, then ensureDetail runs again.
const DETAIL_FAILED = new Set();
function ensureDetail(id) {
  if (DETAIL.has(id) || DETAIL_INFLIGHT.has(id) || DETAIL_FAILED.has(id)) return;
  DETAIL_INFLIGHT.add(id);
  fetch("/api/games/" + id + "/detail")
    .then((r) => (r.ok ? r.json() : Promise.reject(new Error("detail " + r.status))))
    .then((d) => { DETAIL.set(id, d); })
    .catch(() => { DETAIL_FAILED.add(id); })
    .finally(() => {
      DETAIL_INFLIGHT.delete(id);
      // S2 review Low 2: only re-render when the user is still on
      // this game; a late reply must not hijack another screen.
      const { p } = parse();
      if (p[0] === "game" && Number(p[1]) === id) render();
    });
}

// Manual metadata overrides (issue #7): per-game original /
// override / effective fields, loaded with the Metadata tab and
// written behind session + CSRF (see overrideWrite below).
const OVERRIDE = new Map();
const OVERRIDE_INFLIGHT = new Set();
function ensureOverride(id) {
  if (OVERRIDE.has(id) || OVERRIDE_INFLIGHT.has(id)) return;
  OVERRIDE_INFLIGHT.add(id);
  fetch("/admin/api/games/" + id + "/metadata-override")
    .then((r) => (r.ok ? r.json() : Promise.reject(new Error("override " + r.status))))
    .then((d) => { OVERRIDE.set(id, d); })
    .catch(() => { OVERRIDE.set(id, null); })
    .finally(() => {
      OVERRIDE_INFLIGHT.delete(id);
      const { p } = parse();
      if (p[0] === "game" && Number(p[1]) === id) render();
    });
}
function csrfToken() {
  const hit = document.cookie.split(";").map((v) => v.trim())
    .find((v) => v.startsWith("rh_admin_csrf="));
  return hit ? hit.slice("rh_admin_csrf=".length) : "";
}
function overrideWrite(id, method, body) {
  return fetch("/admin/api/games/" + id + "/metadata-override", {
    method,
    headers: Object.assign(
      { "x-admin-csrf": csrfToken() },
      body ? { "content-type": "application/json" } : {},
    ),
    body: body ? JSON.stringify(body) : undefined,
  }).then((r) => (r.ok ? r.json() : Promise.reject(new Error("override write " + r.status))));
}
function applyOverrideData(id, data) {
  OVERRIDE.set(id, data);
  DETAIL.delete(id);
  DETAIL_FAILED.delete(id);
  const g = GAMES.find((x) => x.id === id);
  if (g && data && data.effective) {
    g.title = data.effective.title;
    g.genre = data.effective.genre;
    g.year = data.effective.year;
    g.developer = data.effective.developer;
    g.description = data.effective.description;
  }
}
// Applied manual covers (issue #7): per-game manual state,
// loaded with the Metadata tab and written behind session +
// CSRF like the metadata override above.
const COVER = new Map();
const COVER_INFLIGHT = new Set();
function ensureCover(id) {
  if (COVER.has(id) || COVER_INFLIGHT.has(id)) return;
  COVER_INFLIGHT.add(id);
  fetch("/admin/api/games/" + id + "/cover")
    .then((r) => (r.ok ? r.json() : Promise.reject(new Error("cover " + r.status))))
    .then((d) => { COVER.set(id, d); })
    .catch(() => { COVER.set(id, null); })
    .finally(() => {
      COVER_INFLIGHT.delete(id);
      const { p } = parse();
      if (p[0] === "game" && Number(p[1]) === id) render();
    });
}
function coverWrite(id, method, body, contentType) {
  const headers = { "x-admin-csrf": csrfToken() };
  if (contentType) headers["content-type"] = contentType;
  return fetch("/admin/api/games/" + id + "/cover", {
    method, headers, body: body === undefined ? undefined : body,
  }).then((r) => (r.ok ? r.json() : Promise.reject(new Error("cover write " + r.status))));
}
function applyCoverData(id, data) {
  COVER.set(id, data);
  COVER_BUST.set(id, String(Date.now()));
  DETAIL.delete(id);
  DETAIL_FAILED.delete(id);
}
function coverControlsHTML(game) {
  const cov = COVER.get(game.id);
  if (cov === undefined) {
    ensureCover(game.id);
    return '<p class="hint">' + esc(t("meta.editLoading")) + "</p>";
  }
  if (!cov) return '<p class="hint">' + esc(t("cover.failed")) + "</p>";
  return (cov.manual ? '<p class="hint">' + chipText(t("cover.manualNow")) + "</p>" : "") +
    '<p class="hint">' + esc(t("cover.hint")) + "</p>" +
    // #180: a hidden native input plus a localized button/filename
    // keeps the browser's own (OS-language) file-picker text off the page.
    '<div class="cover-file-row">' +
    '<input type="file" id="cover-file" hidden accept="image/png,image/jpeg,image/webp">' +
    '<button type="button" class="btn" id="cover-choose">' + esc(t("cover.choose")) + "</button>" +
    '<span class="cover-filename" id="cover-file-name">' + esc(t("cover.noFileChosen")) + "</span>" +
    "</div>" +
    '<div class="cover-apply-row">' +
    '<button type="button" class="btn pri" id="cover-apply" data-game-id="' + game.id + '">' + esc(t("cover.apply")) + "</button>" +
    '<button type="button" class="btn" id="cover-remove" data-game-id="' + game.id + '"' + (cov.manual ? "" : " disabled") + ">" + esc(t("cover.remove")) + "</button>" +
    "</div>";
}
function overrideEditHTML(game) {
  const ov = OVERRIDE.get(game.id);
  if (ov === undefined) {
    ensureOverride(game.id);
    return '<p class="hint">' + esc(t("meta.editLoading")) + "</p>";
  }
  if (!ov) return '<p class="hint">' + esc(t("meta.saveFailed")) + "</p>";
  const eff = ov.effective || {};
  const field = (labelKey, id, value, extra) =>
    '<label class="meta-edit-field' + (extra ? " " + extra : "") + '"><span>' + esc(t(labelKey)) + "</span>" +
    '<span class="field"><input id="' + id + '" type="text"' +
    (id === "meta-edit-year" ? ' inputmode="numeric"' : "") +
    ' value="' + esc(value == null ? "" : String(value)) + '"></span></label>';
  const edited = !!ov.override;
  // #179: the save/restore bar sits at the top of the edit block so
  // the main action is visible on the first screen at 720p.
  return '<div class="meta-edit">' +
    '<div class="meta-edit-bar">' +
    (edited ? chipText(t("meta.editedManual")) : "<span></span>") +
    '<div class="meta-edit-actions">' +
    '<button type="button" class="btn pri" id="meta-edit-save" data-game-id="' + game.id + '">' + esc(t("meta.saveDetails")) + "</button>" +
    '<button type="button" class="btn" id="meta-edit-restore" data-game-id="' + game.id + '"' + (edited ? "" : " disabled") + ">" + esc(t("meta.restoreOriginal")) + "</button>" +
    "</div></div>" +
    '<div class="meta-edit-grid">' +
    field("meta.fTitle", "meta-edit-title", eff.title, "span2") +
    field("meta.fGenre", "meta-edit-genre", eff.genre) +
    field("meta.fYear", "meta-edit-year", eff.year) +
    field("meta.fDeveloper", "meta-edit-developer", eff.developer, "span2") +
    '<label class="meta-edit-field span2"><span>' + esc(t("meta.fDescription")) + "</span>" +
    '<textarea id="meta-edit-description">' + esc(eff.description || "") + "</textarea></label>" +
    "</div>" +
    '<p class="hint meta-edit-hint">' + esc(t("meta.editHint")) + "</p>" +
    "</div>";
}

function kvRow(labelKey, valueHTML) {
  return '<div class="lbl">' + esc(t(labelKey)) + '</div><div class="val">' + valueHTML + "</div>";
}
function chipText(text) {
  return '<span class="chipbtn">' + esc(text) + "</span>";
}
function hashChip(game, verification) {
  // Issue #92/#90: a hash value is rendered only under the
  // verified state; a stale hash stored server-side while
  // unverified is never shown.
  const v = Logic.verifiedSha256(game, verification);
  if (v) {
    const shown = v.length > 14 ? v.slice(0, 6) + "\u2026" + v.slice(-6) : v;
    return '<button class="hash" data-copy="' + esc(v) + '" aria-label="' + esc(t("files.copyHash")) + '"><b>' + esc(t("hash.sha256")) + "</b>" + esc(shown) + ico("copy") + "</button>";
  }
  return '<span class="v"><b>' + esc(t("hash.sha256")) + "</b>&nbsp;" + esc(t("hash.notComputed")) + "</span>";
}
function fmtDate(unix) {
  const d = new Date(Number(unix) * 1000);
  if (Number.isNaN(d.getTime())) return "\u2014";
  return d.toLocaleDateString(LANG === "pt-BR" ? "pt-BR" : "en-US");
}
function baseName(p) {
  const parts = String(p || "").split("/").filter(Boolean);
  return parts.length ? parts[parts.length - 1] : String(p || "");
}

function overviewBody(game, detail) {
  // Only fields the server actually reports (issue #84):
  // missing genre/year/developer/description are omitted,
  // never rendered as placeholder facts.
  const s = sysById()[game.system_id] || { name: game.system_id };
  const rows = [kvRow("game.platform", chipText(s.name))];
  if (game.year != null) rows.push(kvRow("game.released", chipText(game.year)));
  if (game.genre) rows.push(kvRow("game.genre", chipText(game.genre)));
  if (game.developer) rows.push(kvRow("game.developer", chipText(game.developer)));
  rows.push(kvRow("game.type", chipText(t(game.kind === "folder" ? "game.kindFolder" : "game.kindFile"))));
  rows.push(kvRow("game.size", chipText(I18n.formatSize(game.size_bytes, LANG))));
  const desc = game.description ? '<p class="desc">' + esc(game.description) + "</p>" : "";
  const art = Logic.mediaPresent(detail, "art", game)
    ? '<figure class="bounded-art"><img alt="" src="/admin/games/' + esc(game.id) + '/image/art' + (game.art_version ? "?v=" + encodeURIComponent(game.art_version) : "") + '"><figcaption>' +
      esc(t("game.backgroundArt")) + "</figcaption></figure>"
    : "";
  const media = detail ? '<h2 class="secttl">' + esc(t("meta.media")) + "</h2>" + mediaItemsHTML(detail) : "";
  return '<div class="ov">' + desc + art + '<div class="kv">' + rows.join("") + "</div>" + media + "</div>";
}

// Read-only file facts, hashes and verification: shown on the Files
// tab only (#179), never duplicated at the top of Metadata.
function fileInfoSections(game, detail) {
  const fileName = baseName(game.rel_path);
  const src = game.metadata_source || "";
  const verification = detail && detail.verification ? detail.verification : null;
  return "<section><h2>" + esc(t("meta.fileInfo")) + '</h2><div class="kv flat">' +
    kvRow("meta.fileName", '<span class="mono">' + esc(fileName) + "</span>") +
    kvRow("game.size", esc(I18n.formatSize(game.size_bytes, LANG))) +
    kvRow("meta.libraryPath", '<span class="mono">' + esc(game.rel_path) + "</span>") +
    kvRow("meta.modified", esc(fmtDate(game.modified_unix))) +
    kvRow("game.type", esc(t(game.kind === "folder" ? "game.kindFolder" : "game.kindFile"))) +
    kvRow("meta.matchedBy", src ? chipText(src) : chipText(t("meta.noMatch"))) +
    "</div></section>" +
    "<section><h2>" + esc(t("meta.hashes")) + '</h2><div class="vchips">' + hashChip(game, verification) +
    '<span class="v">CRC32 &middot; ' + esc(t("hash.notComputed")) + "</span>" +
    '<span class="v">MD5 &middot; ' + esc(t("hash.notComputed")) + "</span>" +
    '<span class="v">SHA-1 &middot; ' + esc(t("hash.notComputed")) + "</span></div></section>" +
    "<section><h2>" + esc(t("meta.verification")) + '</h2><div class="vchips">' +
    verifyPill(game, verification) +
    '</div><p class="hint">' + esc(t("meta.verificationHint")) + "</p></section>";
}

function filesBody(game, detail, failed) {
  if (!detail) {
    if (failed) {
      return '<div class="empty"><b>' + esc(t("files.loadFailed")) + "</b>" +
        '<br><button class="btn" data-act="retrydetail" data-id="' + esc(game.id) + '">' + esc(t("files.retry")) + "</button></div>";
    }
    return '<div class="empty"><b>' + esc(t("loading")) + "</b></div>";
  }
  const files = detail.files || [];
  const info = '<div class="meta fileinfo">' + fileInfoSections(game, detail) + "</div>";
  if (!files.length) {
    return '<div class="col1080"><div class="card"><h3>' + ico("folder") + esc(baseName(game.rel_path)) + '</h3><div class="sub">' + esc(t("files.empty")) + "</div></div>" + info + "</div>";
  }
  const total = files.reduce((a, f) => a + (Number(f.size_bytes) || 0), 0);
  const head = game.kind === "folder" ? game.title : files[0].name;
  const single = files.length === 1;
  const folderCard = '<div class="card"><h3>' + ico("folder") + esc(head) + '</h3><div class="sub">' +
    esc(I18n.filesCount(files.length, LANG)) + " &middot; " + esc(I18n.formatSize(total, LANG)) + "</div>" +
    '<div class="hrow"><button class="hash" data-copy="' + esc(game.rel_path) + '" aria-label="' + esc(t("files.copyPath")) + '">' + ico("pin") + "<b>" + esc(t("files.pathInLibrary")) + "</b>" + esc(game.rel_path) + ico("copy") + "</button></div>" +
    '<div class="hrow">' + hashChip(game, detail && detail.verification) + "</div></div>";
  const rows = files.map((f) =>
    '<div class="fcard"><div><div class="nm">' + ico("file") + esc(f.name) + '</div><div class="fmeta">' +
    (single ? '<span class="tag">' + esc(t("files.file")) + "</span>" : "") +
    "<span>" + esc(I18n.formatSize(f.size_bytes, LANG)) + "</span></div></div></div>",
  ).join("");
  return '<div class="col1080">' + folderCard + '<div class="mt14">' + rows + "</div>" + info + "</div>";
}

// Verification means the server reports a SHA-256 for this
// game (issue #84) — a metadata-source match is provenance
// (shown in the source cards), never verification.
function verifyPill(game, verification) {
  const st = Logic.verificationState(game, verification);
  if (st === "verified") return '<span class="v ok">\u2713 ' + esc(t("hash.verified")) + "</span>";
  if (st === "deferred") return '<span class="v">' + esc(t("hash.deferred")) + "</span>";
  return '<span class="v">' + esc(t("hash.none")) + "</span>";
}
function mediaItemsHTML(detail) {
  if (!detail || !Array.isArray(detail.media)) return "";
  const rows = detail.media.map((m) => {
    const labelKey = m.kind === "art" ? "media.art" : "media.cover";
    return kvRow(labelKey, chipText(t(m.present ? "media.present" : "media.absent")));
  }).join("");
  return '<div class="kv">' + rows + "</div>";
}
function provenanceHTML(detail) {
  if (!detail || !detail.provenance) return "";
  const fields = ["title", "genre", "year", "developer", "description", "cover", "art"];
  const rows = fields.map((f) =>
    kvRow("prov." + f, chipText(detail.provenance[f] || t("meta.noSource"))),
  ).join("");
  return '<div class="kv flat">' + rows + "</div>";
}
function srcCard(name, linked) {
  return '<div class="srccard"><b>' + esc(name) + "</b><span>" + esc(t(linked ? "meta.linked" : "meta.notLinked")) + "</span></div>";
}

function metadataBody(game, detail) {
  const src = game.metadata_source || "";
  const isDat = src.includes("DAT");
  const hasheous = src === "Hasheous";
  const sidecar = src === "sidecar";
  const thumbs = Logic.mediaPresent(detail, "cover", game) && !sidecar;
  // #179: the editable details and cover lead the tab; provenance and
  // source cards are secondary and folded into a disclosure; file
  // information/hashes live on the Files tab only.
  return '<div class="meta col1080">' +
    '<section class="meta-edit-section"><h2>' + esc(t("meta.editTitle")) + "</h2>" + overrideEditHTML(game) + "</section>" +
    "<section><h2>" + esc(t("cover.sectionTitle")) + "</h2>" + coverControlsHTML(game) + "</section>" +
    '<details class="disclosure"><summary>' + esc(t("meta.provenanceSources")) + "</summary>" +
    '<div class="disclosure-body">' +
    (detail ? "<section><h3>" + esc(t("meta.provenance")) + "</h3>" + provenanceHTML(detail) + "</section>" : "") +
    "<section><h3>" + esc(t("meta.sources")) + '</h3><div class="srcgrid">' +
    srcCard("Hasheous", hasheous) +
    srcCard("No-Intro / Redump DAT", isDat) +
    srcCard("libretro-thumbnails", thumbs) +
    '</div><p class="hint">' + esc(t("meta.sourcesHint")) + "</p></section>" +
    "</div></details>" +
    "</div>";
}

function pGame(id, tab) {
  const listed = GAMES.find((g) => g.id === id);
  if (!listed) return pNotFound();
  const detail = DETAIL.get(id) || null;
  const game = (detail && detail.game) || listed;
  const s = sysById()[game.system_id] || { id: game.system_id, name: game.system_id };
  ensureDetail(id);
  const tabs = tabstrip([["", t("game.overview")], ["files", t("game.files")], ["metadata", t("game.metadata")]].map(([k, label]) => ({
    href: "#/game/" + game.id + (k ? "/" + k : ""),
    label,
    current: tab === k,
    extra: k === "files" && detail ? ' <span class="bub">' + (detail.files || []).length + "</span>" : "",
  })), t("game.overview"));
  let body;
  if (tab === "files") body = filesBody(game, detail, DETAIL_FAILED.has(id));
  else if (tab === "metadata") body = metadataBody(game, detail);
  else body = overviewBody(game, detail);
  const matchedLine = game.metadata_source
    ? '<span class="matched">' + esc(t("game.matched")) + "</span>"
    : "";
  return '<div class="wash' + hueClass(s) + '" aria-hidden="true"><i></i><i></i></div>' +
    '<main class="page"><div class="ghead">' + coverSlot(game, detail) +
    "<div><h1>" + esc(game.title) + '</h1><div class="gline"><a href="#/platform/' + esc(s.id) + '">' + esc(s.name) + "</a>" + matchedLine + "</div>" +
    '<div class="gacts"><span class="pill">' + esc(t("game.source")) + " <b>" + esc(game.metadata_source || t("game.notYet")) + "</b></span>" +
    '<span class="pill">' + esc(t("game.size")) + " <b>" + esc(I18n.formatSize(game.size_bytes, LANG)) + "</b></span>" +
    verifyPill(game, detail && detail.verification) + "</div>" + tabs + "</div></div>" +
    '<div class="gbody" data-panel tabindex="-1">' + body + "</div></main>";
}

function toast(msg) {
  const el = $("#toast");
  if (!el) return;
  el.textContent = msg;
  el.hidden = false;
  clearTimeout(toast.t);
  toast.t = setTimeout(() => { el.hidden = true; }, 2200);
}

function pHome() {
  const rows = summaries();
  const attn = rows.reduce((a, r) => a + r.attention, 0);
  const recent = Logic.recentGames(GAMES, 8);
  const stat = (v, k) => '<div class="stat"><b>' + esc(v) + "</b><span>" + esc(t(k)) + "</span></div>";
  return '<main class="page"><div class="pagehead"><h1>' + esc(t("home.title")) + "</h1></div>" +
    '<div class="stats homestats">' +
    stat(GAMES.length, "home.games") + stat(SYSTEMS.length, "home.platforms") +
    stat(I18n.formatSize(Logic.totalBytes(GAMES), LANG), "home.onDisk") +
    stat(attn, "home.attention") + "</div>" +
    '<h2 class="secttl">' + esc(t("platforms.title")) + "</h2>" +
    '<div class="ptiles" data-nav>' + tilesHTML(Logic.sortSummaries(rows, "name")) + "</div>" +
    (recent.length
      ? '<h2 class="secttl">' + esc(t("home.recentTitle")) + '</h2><p class="hint">' + esc(t("home.recentHint")) + "</p>" +
        '<div class="grid" data-nav>' + recent.map((g) => gcard(g)).join("") + "</div>"
      : '<h2 class="secttl">' + esc(t("home.recentTitle")) + '</h2><p class="hint">' + esc(t("home.noRecent")) + "</p>") +
    "</main>";
}

function searchResultsHTML() {
  const list = Logic.sortGames(Logic.searchGames(GAMES, S.sq, SYSTEMS), "name", 1);
  if (!list.length) return emptyBox("search.emptyTitle", "search.emptyHint", ["clearsearch", "search.clear"]);
  return '<div class="grid" data-nav>' + list.map((g) => gcard(g)).join("") + "</div>";
}

function pSearch() {
  return '<main class="page"><div class="pagehead"><h1>' + esc(t("search.title")) + "</h1></div>" +
    '<div class="toolbar"><label class="field"><span class="ic">' + ico("search") + "</span>" +
    '<input id="sq" data-search type="search" autocomplete="off" placeholder="' + esc(t("search.placeholder")) + '" value="' + esc(S.sq) + '" aria-label="' + esc(t("search.label")) + '">' +
    (S.sq ? '<button class="clr" data-act="clear" aria-label="' + esc(t("search.clear")) + '">' + ico("xc") + "</button>" : "") +
    '</label></div><div id="search-results">' + searchResultsHTML() + "</div></main>";
}

function pSources() {
  ensureProviders();
  let body;
  if (PROVIDERS_FAILED) {
    body = '<div class="empty"><b>' + esc(t("sources.loadFailedTitle")) + "</b>" + esc(t("sources.loadFailedHint")) +
      '<br><button class="btn" data-act="retryproviders">' + esc(t("sources.retry")) + "</button></div>";
  } else if (PROVIDERS === null) {
    body = '<div class="empty"><b>' + esc(t("loading")) + "</b></div>";
  } else if (!PROVIDERS.length) {
    body = '<div class="empty"><b>' + esc(t("sources.empty")) + "</b></div>";
  } else {
    body = '<div class="srcgrid provgrid">' + PROVIDERS.map((pr) => {
      const d = Logic.providerDisplay(pr);
      const badgeKey = d.state === "not-wired" ? "sources.notWired" : d.state === "off" ? "sources.off" : d.state === "on-keyed" ? "sources.onKeyed" : "sources.on";
      const icon = PROVIDER_ICONS[pr.id] || "globe";
      const detail = I18n.providerDetail ? I18n.providerDetail(pr, LANG) : (pr.status || t(badgeKey));
      return '<div class="srccard provcard"><span class="provhead">' + ico(icon) + "<b>" + esc(pr.name || pr.id) + "</b>" +
        '<span class="tag provtag" data-state="' + esc(d.state) + '">' + esc(t(badgeKey)) + "</span></span>" +
        '<span class="provdetail">' + esc(detail).replace(/(RETRO_HUB_[A-Z0-9_]+(?:=[A-Za-z0-9_]+)?)/g, "<code>$1</code>") + "</span></div>";
    }).join("") + "</div>";
  }
  return '<main class="page"><div class="pagehead"><h1>' + esc(t("sources.title")) + "</h1></div>" +
    '<p class="hint sourceshint">' + esc(t("sources.hint")) + "</p>" + body + "</main>";
}

function pMachines() {
  ensureMachines();
  let body;
  if (MACHINES_FAILED) {
    body = '<div class="empty"><b>' + esc(t("machines.loadFailedTitle")) + "</b>" + esc(t("sources.loadFailedHint")) +
      '<br><button class="btn" data-act="retrymachines">' + esc(t("sources.retry")) + "</button></div>";
  } else if (MACHINES === null) {
    body = '<div class="empty"><b>' + esc(t("loading")) + "</b></div>";
  } else if (!MACHINES.length) {
    body = '<div class="empty machines-empty"><span class="empty-ico" aria-hidden="true">' + ico("gamepad") + "</span>" +
      "<b>" + esc(t("machines.emptyTitle")) + "</b><p>" + esc(t("machines.emptyHint")) + "</p></div>";
  } else {
    body = '<div class="machlist">' + MACHINES.map((m) => {
      const custom = Array.isArray(m.selection);
      const allowed = Array.isArray(m.allowed) ? m.allowed : [];
      const checks = SYSTEMS.map((s) =>
        '<label class="mach-sys"><input type="checkbox" data-machine="' + esc(m.id) + '" data-system="' + esc(s.id) + '"' +
        (allowed.includes(s.id) ? " checked" : "") + "> " + esc(s.name || s.id) + "</label>",
      ).join("");
      return '<div class="srccard machcard"><span class="provhead">' + ico("gamepad") +
        '<b class="mach-id">' + esc(m.id) + "</b>" +
        '<span class="tag provtag" data-state="' + (custom ? "on" : "off") + '">' + esc(t(custom ? "machines.custom" : "machines.allSystems")) + "</span></span>" +
        '<span class="mach-systems">' + checks + "</span>" +
        '<span class="mach-actions">' +
        '<button type="button" class="btn pri" data-machine-save="' + esc(m.id) + '">' + esc(t("machines.save")) + "</button>" +
        '<button type="button" class="btn" data-machine-clear="' + esc(m.id) + '"' + (custom ? "" : " disabled") + ">" + esc(t("machines.clear")) + "</button>" +
        "</span></div>";
    }).join("") + "</div>";
  }
  return '<main class="page"><div class="pagehead"><h1>' + esc(t("machines.title")) + "</h1></div>" +
    '<p class="hint sourceshint">' + esc(t("machines.hint")) + "</p>" + body + "</main>";
}

function pNotFound() {
  return topbar() + '<main class="page"><div class="pagehead"><h1>' + esc(t("notFound.title")) + "</h1></div>" +
    emptyBox("notFound.heading", "notFound.hint", ["home", "notFound.back"]) + "</main>";
}

function pLoading() {
  return topbar() + '<main class="page"><div class="empty"><b>' + esc(t("loading")) + "</b></div></main>";
}

function pLoadError() {
  return topbar() + '<main class="page"><div class="pagehead"><h1>' + esc(t("platforms.title")) + "</h1></div>" +
    '<div class="empty"><b>' + esc(t("loadError.title")) + "</b>" + esc(t("loadError.hint")) +
    '<br><button class="btn pri" data-act="retry">' + esc(t("loadError.retry")) + "</button></div></main>";
}

function parse() {
  const h = location.hash.replace(/^#/, "") || "/home";
  const [path, qs] = h.split("?");
  return { p: path.split("/").filter(Boolean), q: new URLSearchParams(qs || "") };
}

let first = true;
let appliedSearchQ = null;
let pendingPanelFocus = false;
function render() {
  const { p } = parse();
  const app = $("#app");
  const r = p[0] || "home";
  let html;
  if (LOAD_FAILED) { html = pLoadError(); document.title = t("platforms.title") + " - Retro Hub"; }
  else if (!LOADED) { html = pLoading(); document.title = t("title.admin"); }
  else if (r === "home") { html = topbar("home") + pHome(); document.title = t("title.home"); }
  else if (r === "search") {
    // Direct URL "#/search?q=mario" seeds the box once per
    // navigation (issue #110); typing afterwards patches only
    // the results, so re-renders must not re-apply it.
    const qv = Logic.searchQueryFromHash(location.hash);
    if (qv !== null && appliedSearchQ !== qv) { S.sq = qv; appliedSearchQ = qv; }
    html = topbar("search") + pSearch(); document.title = t("title.search");
  }
  else if (r === "sources") { html = topbar("sources") + pSources(); document.title = t("title.sources"); }
  else if (r === "machines") { html = topbar("machines") + pMachines(); document.title = t("title.machines"); }
  else if (r === "platforms") { html = topbar("platforms") + pPlatforms(); document.title = t("title.platforms"); }
  else if (r === "platform") {
    const s = sysById()[p[1]];
    html = s ? topbar("platforms") + pPlatform(p[1]) : pNotFound();
    document.title = s ? s.name + " - Retro Hub" : t("title.notFound");
  } else if (r === "game") {
    const id = Number(p[1]);
    const g = GAMES.find((x) => x.id === id);
    const tab = p[2] === "files" ? "files" : p[2] === "metadata" ? "metadata" : "";
    html = g ? topbar() + pGame(id, tab) : pNotFound();
    document.title = g ? g.title + " - Retro Hub" : t("title.notFound");
  } else { html = pNotFound(); document.title = t("title.notFound"); }
  app.innerHTML = html + '<div class="toast" id="toast" hidden></div>';
  if (!first) {
    // Issue #92 Low 4: after a section-tab activation, focus the
    // panel being shown (keeping tab context), not the page h1.
    const panel = pendingPanelFocus ? $("[data-panel]") : null;
    if (panel) panel.focus({ preventScroll: true });
    else {
      const h1 = $("h1");
      if (h1) { h1.tabIndex = -1; h1.focus({ preventScroll: true }); }
    }
    window.scrollTo(0, 0);
  }
  if (r !== "search") appliedSearchQ = null;
  pendingPanelFocus = false;
  first = false;
}

function patchPlatforms() {
  const rows = Logic.sortSummaries(Logic.filterSystems(summaries(), S.pq), S.psort);
  const w = $("#ptiles");
  if (w) w.innerHTML = tilesHTML(rows);
  const c = $("#pcount");
  if (c) c.textContent = rows.length;
}

function patchResults() {
  const { p } = parse();
  if (p[0] !== "platform") return;
  const poolGames = S.attn ? gamesOf(p[1]).filter(Logic.needsAttention) : gamesOf(p[1]);
  const list = Logic.sortGames(Logic.filterByTitle(poolGames, S.pfq), S.sort, S.dir);
  const el = $("#results");
  if (el) el.innerHTML = resultsHTML(list);
  const old = $(".rail");
  if (old) old.remove();
  if (S.view === "grid" && S.sort === "name" && list.length) {
    const main = $("main");
    if (main) main.insertAdjacentHTML("beforeend", railHTML(list));
  }
}

function patchSearch() {
  const el = $("#search-results");
  if (el) el.innerHTML = searchResultsHTML();
}

function patchControls() {
  $$("[data-sort]").forEach((b) => b.setAttribute("aria-pressed", String(S.sort === b.dataset.sort)));
  $$("[data-dir]").forEach((b) => b.setAttribute("aria-pressed", String(S.dir === +b.dataset.dir)));
  $$("[data-view]").forEach((b) => b.setAttribute("aria-pressed", String(S.view === b.dataset.view)));
  $$("[data-psort]").forEach((b) => b.setAttribute("aria-pressed", String(S.psort === b.dataset.psort)));
}

function fixClear(input) {
  const f = input.closest(".field");
  const c = $(".clr", f);
  if (input.value && !c) f.insertAdjacentHTML("beforeend", '<button class="clr" data-act="clear" aria-label="' + esc(t("filter.clear")) + '">' + ico("xc") + "</button>");
  else if (!input.value && c) c.remove();
}

async function loadLibrary() {
  LOAD_FAILED = false;
  try {
    const [systemsRes, gamesRes] = await Promise.all([fetch("/api/systems"), fetch("/api/games")]);
    if (!systemsRes.ok || !gamesRes.ok) throw new Error("library endpoints failed");
    SYSTEMS = await systemsRes.json();
    GAMES = await gamesRes.json();
    LOADED = true;
  } catch (_) {
    LOAD_FAILED = true;
  }
  render();
}

// Header language switch (#180): persists the choice (localStorage),
// drops any ?lang= override, re-renders in place and keeps unsaved
// metadata edits plus scroll position.
function stripLangOverride() {
  const url = new URL(location.href);
  const search = new URLSearchParams(url.search);
  if (search.has("lang")) {
    search.delete("lang");
    const rest = search.toString();
    url.search = rest ? "?" + rest : "";
  }
  const [hashPath, hashQs] = url.hash.split("?");
  if (hashQs) {
    const hq = new URLSearchParams(hashQs);
    if (hq.has("lang")) {
      hq.delete("lang");
      const rest = hq.toString();
      url.hash = hashPath + (rest ? "?" + rest : "");
    }
  }
  history.replaceState(null, "", url.pathname + url.search + url.hash);
}
function captureMetaDraft() {
  const ids = ["meta-edit-title", "meta-edit-genre", "meta-edit-year", "meta-edit-developer", "meta-edit-description"];
  const draft = {};
  let any = false;
  for (const id of ids) {
    const el = document.getElementById(id);
    if (el) { draft[id] = el.value; any = true; }
  }
  return any ? draft : null;
}
function restoreMetaDraft(draft) {
  if (!draft) return;
  for (const [id, value] of Object.entries(draft)) {
    const el = document.getElementById(id);
    if (el) el.value = value;
  }
}
function setAdminLanguage(lang) {
  if (lang !== "en" && lang !== "pt-BR") return;
  const scrollY = window.scrollY;
  const draft = captureMetaDraft();
  I18n.saveLang(lang);
  LANG = lang;
  t = I18n.createTranslator(lang).t;
  document.documentElement.lang = lang;
  stripLangOverride();
  render();
  restoreMetaDraft(draft);
  window.scrollTo(0, scrollY);
  const btn = document.querySelector('[data-set-lang="' + lang + '"]');
  if (btn) btn.focus({ preventScroll: true });
}

document.addEventListener("click", (e) => {
  const langBtn = e.target.closest && e.target.closest("[data-set-lang]");
  if (langBtn) {
    setAdminLanguage(langBtn.getAttribute("data-set-lang"));
    return;
  }
  if (e.target.closest && e.target.closest("#logout-btn")) {
    const csrf = document.cookie.split(";").map((v) => v.trim())
      .find((v) => v.startsWith("rh_admin_csrf="));
    fetch("/admin/api/logout", {
      method: "POST",
      headers: { "x-admin-csrf": csrf ? csrf.slice("rh_admin_csrf=".length) : "" },
    }).finally(() => { location.href = "/admin/login"; });
    return;
  }
  if (e.target.closest && e.target.closest("#meta-edit-save")) {
    const id = Number(e.target.closest("#meta-edit-save").dataset.gameId);
    const val = (elId) => {
      const el = document.getElementById(elId);
      return el ? el.value.trim() : "";
    };
    const yearText = val("meta-edit-year");
    const year = yearText === "" ? null : Number(yearText);
    if (year !== null && (!Number.isInteger(year) || year < 1900 || year > 2100)) {
      toast(t("meta.saveFailed"));
      return;
    }
    overrideWrite(id, "PUT", {
      title: val("meta-edit-title") || null,
      genre: val("meta-edit-genre") || null,
      year,
      developer: val("meta-edit-developer") || null,
      description: val("meta-edit-description") || null,
    }).then((data) => {
      applyOverrideData(id, data);
      render();
      toast(t("meta.saved"));
    }).catch(() => toast(t("meta.saveFailed")));
    return;
  }
  if (e.target.closest && e.target.closest("#meta-edit-restore")) {
    const id = Number(e.target.closest("#meta-edit-restore").dataset.gameId);
    overrideWrite(id, "DELETE", null).then((data) => {
      applyOverrideData(id, data);
      render();
      toast(t("meta.restored"));
    }).catch(() => toast(t("meta.restoreFailed")));
    return;
  }
  if (e.target.closest && e.target.closest("[data-machine-save]")) {
    const id = e.target.closest("[data-machine-save]").dataset.machineSave;
    const systems = $$('input[type="checkbox"][data-machine]').filter(
      (el) => el.dataset.machine === id && el.checked,
    ).map((el) => el.dataset.system);
    machinesWrite(id, "PUT", { systems }).then((data) => {
      MACHINES = data;
      render();
      toast(t("machines.saved"));
    }).catch(() => toast(t("machines.failed")));
    return;
  }
  if (e.target.closest && e.target.closest("[data-machine-clear]")) {
    const id = e.target.closest("[data-machine-clear]").dataset.machineClear;
    machinesWrite(id, "DELETE", null).then((data) => {
      MACHINES = data;
      render();
      toast(t("machines.cleared"));
    }).catch(() => toast(t("machines.failed")));
    return;
  }
  if (e.target.closest && e.target.closest("#cover-choose")) {
    const input = $("#cover-file");
    if (input) input.click();
    return;
  }
  if (e.target.closest && e.target.closest("#cover-remove")) {
    const id = Number(e.target.closest("#cover-remove").dataset.gameId);
    coverWrite(id, "DELETE", undefined, null).then((data) => {
      applyCoverData(id, data);
      render();
      toast(t("cover.removed"));
    }).catch(() => toast(t("cover.failed")));
    return;
  }
  if (e.target.closest && e.target.closest("#cover-apply")) {
    const id = Number(e.target.closest("#cover-apply").dataset.gameId);
    const input = $("#cover-file");
    const file = input && input.files && input.files[0];
    if (!file) { toast(t("cover.noFile")); return; }
    if (!/^(image\/png|image\/jpeg|image\/webp)$/.test(file.type || "") || file.size > 4 * 1024 * 1024) {
      toast(t("cover.failed"));
      return;
    }
    file.arrayBuffer().then((buf) =>
      coverWrite(id, "PUT", buf, file.type || null),
    ).then((data) => {
      applyCoverData(id, data);
      render();
      toast(t("cover.applied"));
    }).catch(() => toast(t("cover.failed")));
    return;
  }
  if (e.target.closest && e.target.closest("[data-tablink]")) pendingPanelFocus = true;
  const el = e.target.closest("button");
  if (!el) return;
  const d = el.dataset;
  if (d.copy !== undefined) {
    const done = () => toast(t("files.copied"));
    const fail = () => toast(t("files.copyFailed"));
    try {
      const p = navigator.clipboard && navigator.clipboard.writeText(d.copy);
      if (p && p.then) p.then(done, fail); else fail();
    } catch (_) { fail(); }
    return;
  }
  if (d.sort) { S.sort = d.sort; patchControls(); patchResults(); return; }
  if (d.dir) { S.dir = +d.dir; patchControls(); patchResults(); return; }
  if (d.view) { S.view = d.view; patchControls(); patchResults(); return; }
  if (d.psort) { S.psort = d.psort; patchControls(); patchPlatforms(); return; }
  if (d.letter) {
    const card = $('.gc[data-l="' + d.letter + '"]');
    if (card) { card.scrollIntoView({ block: "start" }); card.focus({ preventScroll: true }); }
    return;
  }
  switch (d.act) {
    case "clear": {
      const { p } = parse();
      if (p[0] === "platform") { S.pfq = ""; } else if (p[0] === "search") { S.sq = ""; pendingPanelFocus = false; const inp = $("#sq"); if (inp) { inp.value = ""; inp.focus({ preventScroll: true }); patchSearch(); fixClear(inp); break; } } else { S.pq = ""; }
      render();
      const f = $("[data-search]");
      if (f) f.focus({ preventScroll: true });
      break;
    }
    case "clearsearch": S.sq = ""; render(); { const f2 = $("#sq"); if (f2) f2.focus({ preventScroll: true }); } break;
    case "retryproviders": PROVIDERS_FAILED = false; PROVIDERS = null; render(); break;
    case "retrymachines": MACHINES_FAILED = false; MACHINES = null; render(); break;
    case "resetf": S.pfq = ""; render(); break;
    case "attn": S.attn = !S.attn; render(); break;
    case "retrydetail": DETAIL_FAILED.delete(Number(d.id)); render(); break;
    case "home": location.hash = "#/home"; break;
    case "retry": LOADED = false; render(); loadLibrary(); break;
  }
});

document.addEventListener("input", (e) => {
  const el = e.target;
  if (el.id === "pf") { S.pfq = el.value; patchResults(); fixClear(el); }
  else if (el.id === "pq") { S.pq = el.value; patchPlatforms(); fixClear(el); }
  else if (el.id === "sq") { S.sq = el.value; patchSearch(); fixClear(el); }
});

// #180: show the chosen file name next to the localized picker button.
document.addEventListener("change", (e) => {
  if (!e.target || e.target.id !== "cover-file") return;
  const file = e.target.files && e.target.files[0];
  const nameEl = $("#cover-file-name");
  if (!nameEl) return;
  nameEl.textContent = file ? file.name : t("cover.noFileChosen");
  nameEl.title = file ? file.name : "";
});

document.addEventListener("keydown", (e) => {
  const tg = e.target;
  const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(tg.tagName || "");
  if (e.key === "Escape") {
    if (typing && tg.value && (tg.id === "pf" || tg.id === "pq" || tg.id === "sq")) {
      tg.value = "";
      tg.dispatchEvent(new Event("input", { bubbles: true }));
      return;
    }
    if (typing) tg.blur();
    return;
  }
  if (e.key === "/" && !typing) {
    const f = $("[data-search]");
    if (f) { e.preventDefault(); f.focus(); }
    return;
  }
  // Section strips are plain navigation (issue #92 Low 1):
  // no tab roles, so no roving-tabindex key handling here.
  if (/^Arrow(Left|Right|Up|Down)$/.test(e.key) && !typing && tg.matches && tg.matches(".gc, .ptile")) {
    const set = $$(tg.matches(".gc") ? ".gc" : ".ptile");
    const r0 = tg.getBoundingClientRect();
    const cx = r0.left + r0.width / 2, cy = r0.top + r0.height / 2;
    let best = null, bd = Infinity;
    for (const el of set) {
      if (el === tg) continue;
      const r = el.getBoundingClientRect();
      const dx = r.left + r.width / 2 - cx, dy = r.top + r.height / 2 - cy;
      const ok = e.key === "ArrowRight" ? dx > 8 && Math.abs(dy) < r0.height * 0.6
        : e.key === "ArrowLeft" ? dx < -8 && Math.abs(dy) < r0.height * 0.6
        : e.key === "ArrowDown" ? dy > 8 : dy < -8;
      if (!ok) continue;
      const dist = e.key.endsWith("Left") || e.key.endsWith("Right") ? Math.abs(dx) + Math.abs(dy) * 3 : Math.abs(dy) + Math.abs(dx) * 3;
      if (dist < bd) { bd = dist; best = el; }
    }
    if (best) { e.preventDefault(); best.focus(); best.scrollIntoView({ block: "nearest" }); }
  }
});

window.addEventListener("hashchange", render);
render();
loadLibrary();
