"use strict";

// Pure library grouping/sorting/filtering for the admin UI
// (issue #36, slice S1). No DOM access: app.js owns rendering,
// this file only computes lists from the /api/systems and
// /api/games payloads, so it is unit-testable under Node.

(function (global) {
  // HTML-escape any server-supplied string before it enters
  // markup (titles come from filenames). The single quote is
  // escaped too so values stay safe inside attribute values
  // delimited either way (S1 review finding).
  function esc(s) {
    return String(s == null ? "" : s).replace(/[&<>"']/g, (c) =>
      ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]),
    );
  }

  const sortKey = (t) => String(t).replace(/^(the|a)\s+/i, "").toLowerCase();
  const letterOf = (t) => {
    const c = sortKey(t).charAt(0).toUpperCase();
    return /[A-Z]/.test(c) ? c : "#";
  };

  // A game needs attention when no metadata source has matched
  // it yet (S4): the server reports `metadata_source` once a
  // source (sidecar, DAT, Hasheous) identified the file, and a
  // cover implies a match too.
  function needsAttention(g) {
    return !(g && (g.metadata_source || g.cover));
  }

  // [{ system, count, bytes, attention }] in the order systems
  // were given.
  function summarizeSystems(systems, games) {
    const byId = new Map();
    for (const g of games || []) {
      const cur = byId.get(g.system_id) || { count: 0, bytes: 0, attention: 0 };
      cur.count += 1;
      cur.bytes += Number(g.size_bytes) || 0;
      if (needsAttention(g)) cur.attention += 1;
      byId.set(g.system_id, cur);
    }
    return (systems || []).map((s) => {
      const cur = byId.get(s.id) || { count: 0, bytes: 0, attention: 0 };
      return { system: s, count: cur.count, bytes: cur.bytes, attention: cur.attention };
    });
  }

  function totalBytes(games) {
    return (games || []).reduce((a, g) => a + (Number(g.size_bytes) || 0), 0);
  }

  function filterByTitle(games, query) {
    const w = String(query || "").trim().toLowerCase();
    if (!w) return (games || []).slice();
    return (games || []).filter((g) => String(g.title).toLowerCase().includes(w));
  }

  function filterSystems(summaries, query) {
    const w = String(query || "").trim().toLowerCase();
    if (!w) return (summaries || []).slice();
    return (summaries || []).filter((s) =>
      (s.system.name + " " + s.system.id).toLowerCase().includes(w),
    );
  }

  // sort: "name" | "year" | "size"; dir: 1 asc, -1 desc.
  // Games without a year sort as year 0 (first ascending).
  function sortGames(games, sort, dir) {
    const d = dir < 0 ? -1 : 1;
    const byTitle = (a, b) => {
      const x = sortKey(a.title);
      const y = sortKey(b.title);
      return x < y ? -1 : x > y ? 1 : 0;
    };
    return (games || []).slice().sort((a, b) => {
      let primary = 0;
      if (sort === "year") primary = (a.year || 0) - (b.year || 0);
      else if (sort === "size") primary = (a.size_bytes || 0) - (b.size_bytes || 0);
      else primary = byTitle(a, b);
      return d * (primary || byTitle(a, b));
    });
  }

  // sort: "name" | "games" | "size" over summarizeSystems rows.
  function sortSummaries(rows, sort) {
    return (rows || []).slice().sort((a, b) => {
      if (sort === "games") return b.count - a.count || a.system.name.localeCompare(b.system.name);
      if (sort === "size") return b.bytes - a.bytes || a.system.name.localeCompare(b.system.name);
      return a.system.name.localeCompare(b.system.name);
    });
  }

  // Verification status from what the server actually reports
  // (issue #84): "verified" only when a SHA-256 is present.
  // A deferred hash (or no hash at all) is never shown as
  // verified, whatever metadata source matched the game.
  function hashStatus(g) {
    if (g && typeof g.sha256 === "string" && g.sha256.trim()) return "verified";
    if (g && g.hash_state === "deferred") return "deferred";
    return "none";
  }

  // Direct search URLs (issue #110 smoke): "#/search?q=mario"
  // seeds the search box. Returns the q value ("" allowed), or
  // null when the hash is not a search route / carries no q.
  function searchQueryFromHash(hash) {
    const m = String(hash || "").match(/^#\/search(?:\?(.*))?$/);
    if (!m) return null;
    return new URLSearchParams(m[1] || "").get("q");
  }

  // Provider status display (issue #92, from /admin/api/providers):
  // an unwired or disabled provider is always "off", never shown
  // as working. Only enabled+keyed distinguishes keyed-on.
  function providerDisplay(p) {
    const status = String((p && p.status) || "");
    if (!p || !p.enabled) {
      return { state: /not wired/i.test(status) ? "not-wired" : "off", keyed: Boolean(p && p.keyed) };
    }
    return { state: p.keyed ? "on-keyed" : "on", keyed: Boolean(p.keyed) };
  }

  // Verification (issue #92 + #90 item 2): the server's
  // verification object is authoritative when present. A sha256
  // is only ever returned for rendering when the state is
  // verified; a stale stored hash under "unverified" yields null.
  // Without a verification object, fall back to hashStatus(game).
  function verifiedSha256(game, verification) {
    const shaOf = (o) => (o && typeof o.sha256 === "string" && o.sha256.trim() ? o.sha256 : null);
    if (verification && typeof verification === "object") {
      if (verification.state !== "verified") return null;
      return shaOf(verification) || shaOf(game);
    }
    return hashStatus(game) === "verified" ? shaOf(game) : null;
  }
  function verificationState(game, verification) {
    if (verification && typeof verification === "object") {
      return verifiedSha256(game, verification) ? "verified" : "unverified";
    }
    const st = hashStatus(game);
    return st === "verified" ? "verified" : st;
  }

  // Media presence (issue #92 Low 2): detail.media is
  // authoritative when present (a deleted sidecar file reports
  // present:false even though game.cover is still set).
  // Without a media entry, fall back to the game field.
  function mediaPresent(detail, kind, game) {
    const list = detail && Array.isArray(detail.media) ? detail.media : null;
    if (list) {
      const item = list.find((m) => m && m.kind === kind);
      if (item) return Boolean(item.present);
    }
    if (!game) return false;
    return kind === "cover" ? Boolean(game.cover) : kind === "art" ? Boolean(game.art) : false;
  }

  // Client-side search over /api/games (issue #92): title,
  // system name/id, genre and developer when the server
  // reports them. `systems` may be a list or an id->system map.
  function searchGames(games, query, systems) {
    const w = String(query || "").trim().toLowerCase();
    const list = (games || []).slice();
    if (!w) return list;
    const byId = {};
    if (Array.isArray(systems)) for (const s of systems) if (s && s.id) byId[s.id] = s;
    else if (systems && typeof systems === "object") Object.assign(byId, systems);
    return list.filter((g) => {
      const s = byId[g.system_id] || {};
      const hay = [g.title, g.system_id, s.name, s.id, g.genre, g.developer]
        .map((v) => String(v == null ? "" : v).toLowerCase())
        .join(" ");
      return hay.includes(w);
    });
  }

  // Most recently modified games by the real modified_unix
  // file-time field (issue #92 Home). Games with no timestamp
  // (0/missing) are omitted, never ranked as recent.
  function recentGames(games, limit) {
    const n = Math.max(0, Number(limit) || 0);
    return (games || [])
      .filter((g) => Number(g && g.modified_unix) > 0)
      .slice()
      .sort((a, b) => Number(b.modified_unix) - Number(a.modified_unix) || String(a.title).localeCompare(String(b.title)))
      .slice(0, n);
  }

  // Roving-tabindex helper for the tab strips (issue #84):
  // Arrow keys move and wrap, Home/End jump to the ends, any
  // other key leaves the active tab where it is.
  function nextTabIndex(current, count, key) {
    if (!count || count < 1) return 0;
    const cur = Math.min(Math.max(Number(current) || 0, 0), count - 1);
    switch (key) {
      case "ArrowRight":
      case "ArrowDown":
        return (cur + 1) % count;
      case "ArrowLeft":
      case "ArrowUp":
        return (cur - 1 + count) % count;
      case "Home":
        return 0;
      case "End":
        return count - 1;
      default:
        return cur;
    }
  }

  const RetroAdminLogic = {
    esc,
    sortKey,
    letterOf,
    needsAttention,
    summarizeSystems,
    totalBytes,
    filterByTitle,
    filterSystems,
    sortGames,
    sortSummaries,
    hashStatus,
    providerDisplay,
    verifiedSha256,
    verificationState,
    mediaPresent,
    searchGames,
    recentGames,
    searchQueryFromHash,
    nextTabIndex,
  };

  if (typeof module !== "undefined" && module.exports) {
    module.exports = RetroAdminLogic;
  }
  global.RetroAdminLogic = RetroAdminLogic;
})(typeof window !== "undefined" ? window : globalThis);
