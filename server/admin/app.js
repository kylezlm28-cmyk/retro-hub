"use strict";

// Admin S1 (issue #36): read-only Platforms index + one platform's
// game grid, rendered from the real /api/systems and /api/games
// data in the approved R3 dark design. Covers are neutral slots
// until S4; game detail follows in S2. Hash routing mirrors the
// R3 mock (#/platforms, #/platform/<id>).

const I18n = window.RetroAdminI18n;
const Logic = window.RetroAdminLogic;

function langOverride() {
  const fromHash = (location.hash.split("?")[1] || "");
  const q = new URLSearchParams(fromHash);
  if (q.get("lang")) return q.get("lang");
  return new URLSearchParams(location.search).get("lang");
}
const LANG = I18n.pickLanguage(
  navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language],
  langOverride(),
);
const { t } = I18n.createTranslator(LANG);
document.documentElement.lang = LANG;

const P = {
  search: '<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>',
  grid: '<rect x="4" y="4" width="6.5" height="6.5" rx="1.2"/><rect x="13.5" y="4" width="6.5" height="6.5" rx="1.2"/><rect x="4" y="13.5" width="6.5" height="6.5" rx="1.2"/><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.2"/>',
  list: '<path d="M8 6h12M8 12h12M8 18h12"/><circle cx="4.5" cy="6" r=".6"/><circle cx="4.5" cy="12" r=".6"/><circle cx="4.5" cy="18" r=".6"/>',
  up: '<path d="M12 19V5M6 11l6-6 6 6"/>', down: '<path d="M12 5v14M6 13l6 6 6-6"/>',
  xc: '<circle cx="12" cy="12" r="8.5"/><path d="m9 9 6 6M15 9l-6 6"/>',
  image: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><circle cx="9" cy="10" r="1.5"/><path d="m4.5 17.5 5-5 3.5 3.5 2.5-2.5 4 4"/>',
};
const ico = (n) => '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + P[n] + "</svg>";
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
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
};
function metaOf(system) {
  if (SYSTEM_META[system.id]) return SYSTEM_META[system.id];
  return { short: String(system.name || system.id).slice(0, 4).toUpperCase() };
}
function hueClass(system) {
  return SYSTEM_META[system.id] ? " hue-" + system.id : "";
}
const hasPhoto = (id) => Object.prototype.hasOwnProperty.call(SYSTEM_META, id);

let SYSTEMS = [], GAMES = [], LOADED = false, LOAD_FAILED = false;
const S = { view: "grid", sort: "name", dir: 1, pfq: "", pq: "", psort: "name" };
const sysById = () => Object.fromEntries(SYSTEMS.map((s) => [s.id, s]));
const gamesOf = (sid) => GAMES.filter((g) => g.system_id === sid);
const summaries = () => Logic.summarizeSystems(SYSTEMS, GAMES);

function topbar() {
  return '<header class="top"><a class="brand" href="#/platforms">Retro Hub<em>Admin</em></a>' +
    '<nav class="nav" aria-label="' + esc(t("nav.main")) + '"><a href="#/platforms" aria-current="page">' + esc(t("nav.platforms")) + "</a></nav></header>";
}

function coverSlot(game) {
  const s = sysById()[game.system_id] || { id: game.system_id, name: game.system_id };
  const m = metaOf(s);
  return '<div class="art' + hueClass(s) + '" aria-hidden="true">' + ico("image") + "<span>" + esc(t("cover.image")) + '</span><span class="badge">' + esc(m.short) + "</span></div>";
}

function gcard(game) {
  return '<div class="gc" tabindex="0" data-l="' + Logic.letterOf(game.title) + '">' + coverSlot(game) +
    '<div class="gt">' + esc(game.title) + "</div></div>";
}

function listTable(list) {
  const dash = "\u2014";
  return '<table class="tbl"><thead><tr><th>' + esc(t("list.game")) + '</th><th class="num">' + esc(t("list.year")) +
    '</th><th>' + esc(t("list.genre")) + '</th><th class="num">' + esc(t("list.size")) + "</th></tr></thead><tbody>" +
    list.map((g) => {
      const s = sysById()[g.system_id] || { id: g.system_id, name: g.system_id };
      return '<tr><td><span class="nm"><span class="thumb' + hueClass(s) + '"></span><span>' + esc(g.title) + "</span></span></td>" +
        '<td class="num">' + (g.year == null ? dash : esc(g.year)) + "</td>" +
        "<td>" + (g.genre ? esc(g.genre) : '<span class="mut">' + dash + "</span>") + "</td>" +
        '<td class="num">' + esc(I18n.formatSize(g.size_bytes, LANG)) + "</td></tr>";
    }).join("") + "</tbody></table>";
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
    '</label><span class="sp"></span>' + sortSeg + dirSeg + viewSeg + "</div>";
}

function tilesHTML(rows) {
  if (!rows.length) return emptyBox("platforms.emptyTitle", "platforms.emptyHint", null);
  return rows.map(({ system: s, count }) => {
    const m = metaOf(s);
    const img = hasPhoto(s.id)
      ? '<img alt="" src="/admin/assets/' + esc(s.id) + '.png">'
      : '<span class="tile' + hueClass(s) + '">' + esc(m.short.slice(0, 4)) + "</span>";
    return '<a class="ptile" href="#/platform/' + esc(s.id) + '"><span class="pimg">' + img + "</span><b>" +
      esc(s.name) + '</b><span class="n">' + esc(I18n.gamesCount(count, LANG)) + "</span></a>";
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
  const list = Logic.sortGames(Logic.filterByTitle(all, S.pfq), S.sort, S.dir);
  const img = hasPhoto(s.id)
    ? '<img alt="" src="/admin/assets/' + esc(s.id) + '.png">'
    : '<span class="tile' + hueClass(s) + '">' + esc(m.short.slice(0, 4)) + "</span>";
  const showRail = S.view === "grid" && S.sort === "name" && list.length > 0;
  return '<main class="page"><div class="phead"><div class="pimg">' + img + "</div><div><h1>" + esc(s.name) + "</h1>" +
    '<div class="stats"><div class="stat"><b>' + all.length + "</b><span>" + esc(t("platform.games")) + "</span></div>" +
    '<div class="stat"><b>' + esc(I18n.formatSize(Logic.totalBytes(all), LANG)) + "</b><span>" + esc(t("platform.onDisk")) + "</span></div></div></div></div>" +
    '<nav class="tabs" aria-label="' + esc(t("platform.library")) + '"><a href="#/platform/' + esc(s.id) + '" aria-current="page">' + esc(t("platform.library")) + "</a></nav>" +
    toolbar({ id: "pf", ph: "platform.filterPlaceholder", label: "platform.filterLabel", val: S.pfq }) +
    '<div id="results">' + resultsHTML(list) + "</div>" +
    (showRail ? railHTML(list) : "") + "</main>";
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
  const h = location.hash.replace(/^#/, "") || "/platforms";
  const [path, qs] = h.split("?");
  return { p: path.split("/").filter(Boolean), q: new URLSearchParams(qs || "") };
}

let first = true;
function render() {
  const { p } = parse();
  const app = $("#app");
  const r = p[0] || "platforms";
  let html;
  if (LOAD_FAILED) { html = pLoadError(); document.title = t("platforms.title") + " - Retro Hub"; }
  else if (!LOADED) { html = pLoading(); document.title = t("title.admin"); }
  else if (r === "platforms") { html = topbar() + pPlatforms(); document.title = t("title.platforms"); }
  else if (r === "platform") {
    const s = sysById()[p[1]];
    html = s ? topbar() + pPlatform(p[1]) : pNotFound();
    document.title = s ? s.name + " - Retro Hub" : t("title.notFound");
  } else { html = pNotFound(); document.title = t("title.notFound"); }
  app.innerHTML = html;
  if (!first) {
    const h1 = $("h1");
    if (h1) { h1.tabIndex = -1; h1.focus({ preventScroll: true }); }
    window.scrollTo(0, 0);
  }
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
  const list = Logic.sortGames(Logic.filterByTitle(gamesOf(p[1]), S.pfq), S.sort, S.dir);
  const el = $("#results");
  if (el) el.innerHTML = resultsHTML(list);
  const old = $(".rail");
  if (old) old.remove();
  if (S.view === "grid" && S.sort === "name" && list.length) {
    const main = $("main");
    if (main) main.insertAdjacentHTML("beforeend", railHTML(list));
  }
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

document.addEventListener("click", (e) => {
  const el = e.target.closest("button");
  if (!el) return;
  const d = el.dataset;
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
      if (p[0] === "platform") { S.pfq = ""; } else { S.pq = ""; }
      render();
      const f = $("[data-search]");
      if (f) f.focus({ preventScroll: true });
      break;
    }
    case "resetf": S.pfq = ""; render(); break;
    case "home": location.hash = "#/platforms"; break;
    case "retry": LOADED = false; render(); loadLibrary(); break;
  }
});

document.addEventListener("input", (e) => {
  const el = e.target;
  if (el.id === "pf") { S.pfq = el.value; patchResults(); fixClear(el); }
  else if (el.id === "pq") { S.pq = el.value; patchPlatforms(); fixClear(el); }
});

document.addEventListener("keydown", (e) => {
  const tg = e.target;
  const typing = /^(INPUT|TEXTAREA|SELECT)$/.test(tg.tagName || "");
  if (e.key === "Escape") {
    if (typing && tg.value && (tg.id === "pf" || tg.id === "pq")) {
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
