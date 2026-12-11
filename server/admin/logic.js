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
  };

  if (typeof module !== "undefined" && module.exports) {
    module.exports = RetroAdminLogic;
  }
  global.RetroAdminLogic = RetroAdminLogic;
})(typeof window !== "undefined" ? window : globalThis);
