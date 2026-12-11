"use strict";

// Admin UI strings (issue #36, slice S1). The web admin ships in
// English and Brazilian Portuguese, picked from the browser/system
// language with English as fallback; every later slice reuses this
// table. Pure helpers only (no DOM), so this file is unit-testable
// under Node and loaded in the browser as RetroAdminI18n.

(function (global) {
  const STRINGS = {
    en: {
      "title.admin": "Admin - Retro Hub",
      "title.platforms": "Platforms - Retro Hub",
      "title.platform": "Platform - Retro Hub",
      "title.notFound": "Not found - Retro Hub",
      "nav.platforms": "Platforms",
      "nav.main": "Main",
      "platforms.title": "Platforms",
      "platforms.filterPlaceholder": "Filter by name",
      "platforms.filterLabel": "Filter platforms",
      "platforms.emptyTitle": "No platform matches",
      "platforms.emptyHint": "Try a shorter word.",
      "sort.by": "Sort by",
      "sort.name": "Name",
      "sort.games": "Games",
      "sort.size": "Size",
      "sort.year": "Year",
      "order.label": "Order",
      "order.ascending": "Ascending",
      "order.descending": "Descending",
      "view.label": "View",
      "view.grid": "Cover grid",
      "view.list": "List",
      "platform.games": "Games",
      "platform.onDisk": "On disk",
      "platform.library": "Library",
      "platform.filterPlaceholder": "Filter by title",
      "platform.filterLabel": "Filter this platform",
      "cover.image": "Cover image",
      "games.emptyTitle": "No games match",
      "games.emptyHint": "Change the filter or clear it.",
      "games.clearFilters": "Clear filters",
      "filter.clear": "Clear filter",
      "list.game": "Game",
      "list.year": "Year",
      "list.genre": "Genre",
      "list.size": "Size",
      "rail.jump": "Jump to letter",
      "rail.jumpTo": "Jump to",
      "notFound.title": "Not found",
      "notFound.heading": "This page does not exist",
      "notFound.hint": "Go back to Platforms.",
      "notFound.back": "Back to Platforms",
      "loading": "Loading library...",
      "loadError.title": "Could not load the library",
      "loadError.hint": "The server did not answer. Check that it is running, then try again.",
      "loadError.retry": "Try again",
    },
    "pt-BR": {
      "title.admin": "Admin - Retro Hub",
      "title.platforms": "Plataformas - Retro Hub",
      "title.platform": "Plataforma - Retro Hub",
      "title.notFound": "N\u00e3o encontrado - Retro Hub",
      "nav.platforms": "Plataformas",
      "nav.main": "Principal",
      "platforms.title": "Plataformas",
      "platforms.filterPlaceholder": "Filtrar por nome",
      "platforms.filterLabel": "Filtrar plataformas",
      "platforms.emptyTitle": "Nenhuma plataforma corresponde",
      "platforms.emptyHint": "Tente uma palavra mais curta.",
      "sort.by": "Ordenar por",
      "sort.name": "Nome",
      "sort.games": "Jogos",
      "sort.size": "Tamanho",
      "sort.year": "Ano",
      "order.label": "Ordem",
      "order.ascending": "Crescente",
      "order.descending": "Decrescente",
      "view.label": "Visualiza\u00e7\u00e3o",
      "view.grid": "Grade de capas",
      "view.list": "Lista",
      "platform.games": "Jogos",
      "platform.onDisk": "No disco",
      "platform.library": "Biblioteca",
      "platform.filterPlaceholder": "Filtrar por t\u00edtulo",
      "platform.filterLabel": "Filtrar esta plataforma",
      "cover.image": "Imagem de capa",
      "games.emptyTitle": "Nenhum jogo corresponde",
      "games.emptyHint": "Altere o filtro ou limpe-o.",
      "games.clearFilters": "Limpar filtros",
      "filter.clear": "Limpar filtro",
      "list.game": "Jogo",
      "list.year": "Ano",
      "list.genre": "G\u00eanero",
      "list.size": "Tamanho",
      "rail.jump": "Ir para a letra",
      "rail.jumpTo": "Ir para",
      "notFound.title": "N\u00e3o encontrado",
      "notFound.heading": "Esta p\u00e1gina n\u00e3o existe",
      "notFound.hint": "Volte para Plataformas.",
      "notFound.back": "Voltar \u00e0s plataformas",
      "loading": "Carregando a biblioteca...",
      "loadError.title": "N\u00e3o foi poss\u00edvel carregar a biblioteca",
      "loadError.hint": "O servidor n\u00e3o respondeu. Verifique se ele est\u00e1 em execu\u00e7\u00e3o e tente de novo.",
      "loadError.retry": "Tentar de novo",
    },
  };

  // Pick pt-BR when any preferred language is Portuguese (pt-BR or
  // a bare pt); otherwise English. An explicit override ("en" or
  // "pt-BR", e.g. from ?lang=) wins. Anything unknown falls back
  // to English, never to a missing table.
  function pickLanguage(languages, override) {
    if (override === "pt-BR" || override === "pt") return "pt-BR";
    if (override === "en") return "en";
    const list = Array.isArray(languages) ? languages : [languages];
    for (const lang of list) {
      if (typeof lang === "string" && /^pt(-|$)/i.test(lang.trim())) return "pt-BR";
    }
    return "en";
  }

  function createTranslator(lang) {
    const table = STRINGS[pickLanguage([lang])] || STRINGS.en;
    const fallback = STRINGS.en;
    function t(key) {
      if (table[key] !== undefined) return table[key];
      if (fallback[key] !== undefined) return fallback[key];
      return key;
    }
    return { lang: pickLanguage([lang]), t };
  }

  // "1 game" / "N games", "1 jogo" / "N jogos".
  function gamesCount(n, lang) {
    const pt = pickLanguage([lang]) === "pt-BR";
    if (n === 1) return pt ? "1 jogo" : "1 game";
    return pt ? n + " jogos" : n + " games";
  }

  // Human size; pt-BR uses a decimal comma ("1,5 GB").
  function formatSize(bytes, lang) {
    const pt = pickLanguage([lang]) === "pt-BR";
    const num = (v, digits) => {
      const s = v.toFixed(digits);
      return pt ? s.replace(".", ",") : s;
    };
    const n = Number(bytes) || 0;
    if (n >= 1024 * 1024 * 1024) return num(n / (1024 * 1024 * 1024), 1) + " GB";
    if (n >= 1024 * 1024) return num(n / (1024 * 1024), 1) + " MB";
    if (n >= 1024) return num(n / 1024, 0) + " KB";
    return n + " B";
  }

  const RetroAdminI18n = { STRINGS, pickLanguage, createTranslator, gamesCount, formatSize };

  if (typeof module !== "undefined" && module.exports) {
    module.exports = RetroAdminI18n;
  }
  global.RetroAdminI18n = RetroAdminI18n;
})(typeof window !== "undefined" ? window : globalThis);
