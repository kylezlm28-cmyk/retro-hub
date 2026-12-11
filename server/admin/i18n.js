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
      "games.needsAttention": "Needs attention",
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
      "game.overview": "Overview",
      "game.files": "Files",
      "game.metadata": "Metadata",
      "game.source": "Source",
      "game.notYet": "Not available yet",
      "game.size": "Size",
      "game.genre": "Genre",
      "game.released": "Released",
      "game.developer": "Developer",
      "game.type": "Type",
      "game.kindFile": "Single file",
      "game.kindFolder": "Folder game",
      "game.visibleOn": "Visible on",
      "game.unknown": "Unknown",
      "game.noDescription": "No description yet.",
      "game.noDescriptionHint": "Descriptions arrive when a metadata source matches this game.",
      "game.matched": "Matched",
      "files.pathInLibrary": "Path in library",
      "files.copyPath": "Copy path",
      "files.copyHash": "Copy SHA-256",
      "files.copied": "Copied",
      "files.copyFailed": "Could not copy",
      "files.file": "File",
      "files.empty": "No files found on the server.",
      "files.loadFailed": "Could not load the files for this game.",
      "files.retry": "Try again",
      "hash.sha256": "SHA-256",
      "hash.notComputed": "Not computed yet",
      "meta.fileInfo": "File information",
      "meta.fileName": "File name",
      "meta.modified": "Modified",
      "meta.libraryPath": "Library path",
      "meta.hashes": "Hashes",
      "meta.verification": "Verification",
      "meta.verificationHint": "A check means that source identified this exact file, by hash or DAT name.",
      "meta.matchedBy": "Matched by",
      "meta.noMatch": "No source has matched this game yet.",
      "meta.linked": "Linked",
      "meta.notLinked": "Not linked",
      "meta.sources": "Metadata sources",
      "meta.sourcesHint": "Sources fill the facts above. When present, the local sidecar always wins.",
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
      "games.needsAttention": "Precisam de atenção",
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
      "game.overview": "Vis\u00e3o geral",
      "game.files": "Arquivos",
      "game.metadata": "Metadados",
      "game.source": "Fonte",
      "game.notYet": "Ainda n\u00e3o dispon\u00edvel",
      "game.size": "Tamanho",
      "game.genre": "G\u00eanero",
      "game.released": "Lan\u00e7amento",
      "game.developer": "Desenvolvedora",
      "game.type": "Tipo",
      "game.kindFile": "Arquivo \u00fanico",
      "game.kindFolder": "Jogo em pasta",
      "game.visibleOn": "Vis\u00edvel em",
      "game.unknown": "Desconhecido",
      "game.noDescription": "Sem descri\u00e7\u00e3o ainda.",
      "game.noDescriptionHint": "As descri\u00e7\u00f5es chegam quando uma fonte de metadados corresponde a este jogo.",
      "game.matched": "Identificado",
      "files.pathInLibrary": "Caminho na biblioteca",
      "files.copyPath": "Copiar caminho",
      "files.copyHash": "Copiar SHA-256",
      "files.copied": "Copiado",
      "files.copyFailed": "N\u00e3o foi poss\u00edvel copiar",
      "files.file": "Arquivo",
      "files.empty": "Nenhum arquivo encontrado no servidor.",
      "files.loadFailed": "Não foi possível carregar os arquivos deste jogo.",
      "files.retry": "Tentar de novo",
      "hash.sha256": "SHA-256",
      "hash.notComputed": "Ainda n\u00e3o calculado",
      "meta.fileInfo": "Informa\u00e7\u00f5es do arquivo",
      "meta.fileName": "Nome do arquivo",
      "meta.modified": "Modificado em",
      "meta.libraryPath": "Caminho na biblioteca",
      "meta.hashes": "Hashes",
      "meta.verification": "Verifica\u00e7\u00e3o",
      "meta.verificationHint": "Uma marca significa que aquela fonte identificou este arquivo exato, por hash ou nome do DAT.",
      "meta.matchedBy": "Identificado por",
      "meta.noMatch": "Nenhuma fonte identificou este jogo ainda.",
      "meta.linked": "Vinculado",
      "meta.notLinked": "N\u00e3o vinculado",
      "meta.sources": "Fontes de metadados",
      "meta.sourcesHint": "As fontes preenchem os dados acima. Quando presente, o arquivo local (sidecar) sempre vence.",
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

  // "1 needs attention" / "N need attention" (platform tiles).
  function attentionCount(n, lang) {
    const pt = pickLanguage([lang]) === "pt-BR";
    if (n === 1) return pt ? "1 precisa de atenção" : "1 needs attention";
    return pt ? n + " precisam de atenção" : n + " need attention";
  }

  // "1 file" / "N files", "1 arquivo" / "N arquivos".
  function filesCount(n, lang) {
    const pt = pickLanguage([lang]) === "pt-BR";
    if (n === 1) return pt ? "1 arquivo" : "1 file";
    return pt ? n + " arquivos" : n + " files";
  }

  const RetroAdminI18n = { STRINGS, pickLanguage, createTranslator, gamesCount, filesCount, formatSize, attentionCount };

  if (typeof module !== "undefined" && module.exports) {
    module.exports = RetroAdminI18n;
  }
  global.RetroAdminI18n = RetroAdminI18n;
})(typeof window !== "undefined" ? window : globalThis);
