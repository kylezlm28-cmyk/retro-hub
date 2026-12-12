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
      "nav.home": "Home",
      "nav.search": "Search",
      "nav.sources": "Sources",
      "nav.logout": "Log out",
      "title.home": "Home - Retro Hub",
      "title.search": "Search - Retro Hub",
      "title.sources": "Sources - Retro Hub",
      "home.title": "Home",
      "home.games": "Games",
      "home.platforms": "Platforms",
      "home.onDisk": "On disk",
      "home.attention": "Needs attention",
      "home.recentTitle": "Recently modified",
      "home.recentHint": "By file modification time on the server.",
      "home.noRecent": "No games with a modification time to show.",
      "home.browsePlatforms": "Browse platforms",
      "search.title": "Search",
      "search.placeholder": "Search titles, platforms, genres...",
      "search.label": "Search the library",
      "search.emptyTitle": "Nothing matches",
      "search.emptyHint": "Try a different word, or clear the search.",
      "search.clear": "Clear search",
      "sources.title": "Sources",
      "sources.hint": "Metadata providers this server reports. Read-only: nothing here writes or stores a key.",
      "sources.on": "On",
      "sources.onKeyed": "On (key configured)",
      "sources.off": "Off",
      "sources.notWired": "Not wired up",
      "sources.loadFailedTitle": "Could not load sources",
      "sources.loadFailedHint": "The server did not answer for provider status. Nothing is shown as working.",
      "sources.retry": "Try again",
      "sources.empty": "The server reported no providers.",
      "prov.genre": "Genre",
      "prov.year": "Year",
      "prov.developer": "Developer",
      "prov.description": "Description",
      "prov.cover": "Cover",
      "prov.art": "Art",
      "meta.provenance": "Provenance by field",
      "meta.noSource": "No source",
      "meta.media": "Media",
      "media.present": "Present",
      "media.absent": "Not present",
      "media.cover": "Cover",
      "media.art": "Art",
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
      "platform.settings": "Settings",
      "platform.settingsHint": "Read-only: platform settings cannot be changed here yet. Nothing on this page writes to the server.",
      "platform.filterPlaceholder": "Filter by title",
      "platform.filterLabel": "Filter this platform",
      "cover.image": "Cover image",
      "cover.none": "No cover",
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
      "hash.verified": "SHA-256 recorded",
      "hash.deferred": "Hash deferred",
      "hash.none": "No hash data",
      "game.platform": "Platform",
      "game.backgroundArt": "Background art",
      "meta.fileInfo": "File information",
      "meta.fileName": "File name",
      "meta.modified": "Modified",
      "meta.libraryPath": "Library path",
      "meta.hashes": "Hashes",
      "meta.verification": "Verification",
      "meta.verificationHint": "Recorded only when the server has computed and stored a SHA-256 for this game. That does not mean the hash matches a known dump. The cards below show provenance, not verification.",
      "meta.matchedBy": "Matched by",
      "meta.noMatch": "No source has matched this game yet.",
      "meta.linked": "Linked",
      "meta.notLinked": "Not linked",
      "meta.sources": "Metadata sources",
      "meta.sourcesHint": "Sources fill the facts above. When present, the local sidecar always wins.",
      "auth.title.login": "Sign in - Retro Hub Admin",
      "auth.title.setup": "Set up admin password - Retro Hub",
      "auth.heading": "Retro Hub Admin",
      "auth.loginHint": "Sign in with the admin password for this server.",
      "auth.password": "Admin password",
      "auth.signIn": "Sign in",
      "auth.noPasswordYet": "No password set yet?",
      "auth.setOneUp": "Set one up",
      "auth.setupHeading": "Set the admin password",
      "auth.setupHint": "The server wrote a one-time setup code to a private file on the server PC (the server window prints its path). Enter that code and choose a password of at least 12 characters. The code works once and expires after 15 minutes.",
      "auth.setupCode": "Setup code",
      "auth.newPassword": "New admin password",
      "auth.setPassword": "Set password and sign in",
      "auth.unreachable": "Could not reach the server. Is it running?",
      "auth.genericFailure": "Sign-in failed.",
    },
    "pt-BR": {
      "title.admin": "Admin - Retro Hub",
      "title.platforms": "Plataformas - Retro Hub",
      "title.platform": "Plataforma - Retro Hub",
      "title.notFound": "N\u00e3o encontrado - Retro Hub",
      "nav.platforms": "Plataformas",
      "nav.main": "Principal",
      "nav.home": "In\u00edcio",
      "nav.search": "Buscar",
      "nav.sources": "Fontes",
      "nav.logout": "Sair",
      "title.home": "In\u00edcio - Retro Hub",
      "title.search": "Buscar - Retro Hub",
      "title.sources": "Fontes - Retro Hub",
      "home.title": "In\u00edcio",
      "home.games": "Jogos",
      "home.platforms": "Plataformas",
      "home.onDisk": "No disco",
      "home.attention": "Precisam de aten\u00e7\u00e3o",
      "home.recentTitle": "Modificados recentemente",
      "home.recentHint": "Pela data de modifica\u00e7\u00e3o do arquivo no servidor.",
      "home.noRecent": "Nenhum jogo com data de modifica\u00e7\u00e3o para mostrar.",
      "home.browsePlatforms": "Ver plataformas",
      "search.title": "Buscar",
      "search.placeholder": "Buscar t\u00edtulos, plataformas, g\u00eaneros...",
      "search.label": "Buscar na biblioteca",
      "search.emptyTitle": "Nada corresponde",
      "search.emptyHint": "Tente outra palavra ou limpe a busca.",
      "search.clear": "Limpar busca",
      "sources.title": "Fontes",
      "sources.hint": "Provedores de metadados que este servidor informa. Somente leitura: nada aqui grava ou guarda uma chave.",
      "sources.on": "Ativada",
      "sources.onKeyed": "Ativada (chave configurada)",
      "sources.off": "Desativada",
      "sources.notWired": "N\u00e3o ligada",
      "sources.loadFailedTitle": "N\u00e3o foi poss\u00edvel carregar as fontes",
      "sources.loadFailedHint": "O servidor n\u00e3o respondeu pelo estado dos provedores. Nada aparece como funcionando.",
      "sources.retry": "Tentar de novo",
      "sources.empty": "O servidor n\u00e3o informou provedores.",
      "prov.genre": "G\u00eanero",
      "prov.year": "Ano",
      "prov.developer": "Desenvolvedora",
      "prov.description": "Descri\u00e7\u00e3o",
      "prov.cover": "Capa",
      "prov.art": "Arte",
      "meta.provenance": "Proveni\u00eancia por campo",
      "meta.noSource": "Sem fonte",
      "meta.media": "M\u00eddia",
      "media.present": "Presente",
      "media.absent": "N\u00e3o presente",
      "media.cover": "Capa",
      "media.art": "Arte",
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
      "platform.settings": "Configura\u00e7\u00f5es",
      "platform.settingsHint": "Somente leitura: as configura\u00e7\u00f5es da plataforma ainda n\u00e3o podem ser alteradas aqui. Nada nesta p\u00e1gina grava no servidor.",
      "platform.filterPlaceholder": "Filtrar por t\u00edtulo",
      "platform.filterLabel": "Filtrar esta plataforma",
      "cover.image": "Imagem de capa",
      "cover.none": "Sem capa",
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
      "hash.verified": "SHA-256 registrado",
      "hash.deferred": "Hash adiado",
      "hash.none": "Sem dados de hash",
      "game.platform": "Plataforma",
      "game.backgroundArt": "Arte de fundo",
      "meta.fileInfo": "Informa\u00e7\u00f5es do arquivo",
      "meta.fileName": "Nome do arquivo",
      "meta.modified": "Modificado em",
      "meta.libraryPath": "Caminho na biblioteca",
      "meta.hashes": "Hashes",
      "meta.verification": "Verifica\u00e7\u00e3o",
      "meta.verificationHint": "Registrado apenas quando o servidor calculou e guardou um SHA-256 para este jogo. Isso n\u00e3o significa que o hash corresponde a um dump conhecido. Os cart\u00f5es abaixo mostram proveni\u00eancia, n\u00e3o verifica\u00e7\u00e3o.",
      "meta.matchedBy": "Identificado por",
      "meta.noMatch": "Nenhuma fonte identificou este jogo ainda.",
      "meta.linked": "Vinculado",
      "meta.notLinked": "N\u00e3o vinculado",
      "meta.sources": "Fontes de metadados",
      "meta.sourcesHint": "As fontes preenchem os dados acima. Quando presente, o arquivo local (sidecar) sempre vence.",
      "auth.title.login": "Entrar - Retro Hub Admin",
      "auth.title.setup": "Definir senha de administrador - Retro Hub",
      "auth.heading": "Retro Hub Admin",
      "auth.loginHint": "Entre com a senha de administrador deste servidor.",
      "auth.password": "Senha de administrador",
      "auth.signIn": "Entrar",
      "auth.noPasswordYet": "Ainda sem senha definida?",
      "auth.setOneUp": "Defina uma agora",
      "auth.setupHeading": "Defina a senha de administrador",
      "auth.setupHint": "O servidor gravou um código de configuração único em um arquivo privado no PC do servidor (a janela do servidor mostra o caminho). Digite esse código e escolha uma senha de pelo menos 12 caracteres. O código funciona uma vez e expira após 15 minutos.",
      "auth.setupCode": "Código de configuração",
      "auth.newPassword": "Nova senha de administrador",
      "auth.setPassword": "Definir senha e entrar",
      "auth.unreachable": "Não foi possível alcançar o servidor. Ele está em execução?",
      "auth.genericFailure": "Falha ao entrar.",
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
