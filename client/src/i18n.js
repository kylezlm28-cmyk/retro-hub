"use strict";

// Minimal pairing-screen translations (issue #158): pt-BR and en.
// English is the fallback for every other system language.
// Detection follows the system/browser language list; `?lang=pt-BR`
// or `?lang=en` overrides it (handy for preview and QA captures).
// No DOM is touched until apply() is called; app.js calls it once at
// load and again whenever a translated dynamic state changes.
(function (global) {
  const STRINGS = {
    en: {
      "pairing.title": "Connect to your server",
      "pairing.step1": "Open the Retro Hub Server window on the PC that stores your games.",
      "pairing.step2": "The server shows an 8-digit pairing code, like 4821‑7730.",
      "pairing.step3": "Type the server address and the code here, then pair.",
      "pairing.card": "Pair this PC",
      "pairing.card.repair": "Re-pair this PC",
      "pairing.url.label": "Server address",
      "pairing.url.placeholder": "http://192.168.2.4:8080",
      "pairing.url.hint": "Shown in the server window. Starts with http:// or https://.",
      "pairing.code.label": "Pairing code",
      "pairing.code.placeholder": "XXXX-XXXX",
      "pairing.code.hint": "8 digits, as shown on the server.",
      "pairing.submit": "Pair and open library",
      "pairing.submit.busy": "Pairing…",
      "pairing.manual.toggle": "Advanced sign-in",
      "pairing.manual.back": "Use a pairing code instead",
      "pairing.manual.label": "Manual sign-in value",
      "pairing.manual.placeholder": "Value from the server owner",
      "pairing.manual.hint": "Only if pairing is turned off on this server. Ask the server owner for the value.",
      "pairing.manual.submit": "Sign in and open library",
      "pairing.manual.busy": "Signing in…",
      "pairing.legend.select": "Select",
      "pairing.legend.back": "Back",
      "osk.delete": "Delete",
      "osk.clear": "Clear",
      "osk.done": "Done",
      "osk.shift": "Shift",
      "osk.space": "Space",
      "osk.cancel": "Cancel",
      "osk.insertSpace": "Insert space",
      "osk.doneKbd": "Finish on Done key",

      "pairing.error.url.required": "Enter the server address shown in the server window.",
      "pairing.error.url.invalid": "Enter the full address, starting with http:// or https://.",
      "pairing.error.code.required": "Enter the 8-digit pairing code shown on the server.",
      "pairing.error.code.invalid": "The pairing code has 8 digits, like 4821‑7730.",
      "pairing.error.manual.required": "Enter the sign-in value the server owner gave you.",
      "pairing.error.expired": "This code is wrong or has expired. Check the code in the server window, or restart the server to get a new one.",
      "pairing.error.manual.rejected": "That sign-in value was not accepted. Check it with the server owner.",
      "pairing.error.locked": "Too many wrong codes. Pairing is locked for a few minutes. Wait, then try the code shown on the server.",
      "pairing.error.unreachable": "Cannot reach the server at {url}. Check that the address is right and the server is on.",
      "pairing.error.unavailable": "Pairing is turned off on this server. Use advanced sign-in if the server owner gave you a value.",
      "pairing.error.use_manual": "Use advanced sign-in",
      "pairing.error.server": "The server answered with an error{code}. Try again in a moment.",
      "pairing.error.unknown": "Could not pair. Check the address and the code, then try again.",

      "server.online": "Server connected",
      "server.offline": "Server unavailable",
      "server.notPaired": "Not paired",
      "server.accessDenied": "Access denied",
      "server.connecting": "Connecting…",
      "server.pairing": "Pairing…",
      "quick.online": "Online",
      "quick.unavailable": "Unavailable",

      "settings.server.title": "Server",
      "settings.paired": "Paired",
      "settings.notPaired": "Not paired",
      "settings.server.address": "Server address",
      "settings.server.addressHelp": "Use the URL shown on the server window.",
      "settings.server.openPairing": "Open pairing",
      "settings.server.openPairingValue": "Not connected",
      "settings.server.openPairingHelp": "Go back to the pairing screen.",
      "settings.advanced": "Advanced",
      "settings.repair": "Re-pair this PC",
      "settings.repair.value": "Needs a new code",
      "settings.repair.help": "Only if you changed servers or lost access. Needs a new pairing code from the server.",
      "settings.disconnect": "Disconnect this PC",
      "settings.disconnect.value": "Forgets the pairing",
      "settings.disconnect.help": "Clears the pairing on this PC and returns to the first-access screen. Games and saves stay on the server.",
      "settings.server.note": "On the server PC put games in library\\xbox360\\MyGame.iso, library\\xbox360\\MyGame\\default.xex or library\\xbox360\\MyGame.data\\Data0000 (GOD package), then restart the server.",
      "settings.backPairing": "Pairing",

      "repair.title": "Re-pair this PC?",
      "repair.body": "You will need a new pairing code from the server. Your library and saves stay as they are.",
      "repair.cancel": "Cancel",
      "repair.confirm": "Re-pair",
      "disconnect.title": "Disconnect this PC?",
      "disconnect.body": "This PC will need a new pairing code to connect again. Games on the server and your saves are not changed.",
      "disconnect.confirm": "Disconnect",
      "disconnect.busy": "Disconnecting…",
    },
    "pt-BR": {
      "pairing.title": "Conecte-se ao\nseu servidor",
      "pairing.step1": "Abra a janela do Retro Hub Server no PC que guarda seus jogos.",
      "pairing.step2": "O servidor mostra um código de 8 dígitos, como 4821‑7730.",
      "pairing.step3": "Digite o endereço do servidor e o código aqui e pareie.",
      "pairing.card": "Parear este PC",
      "pairing.card.repair": "Parear este PC de novo",
      "pairing.url.label": "Endereço do servidor",
      "pairing.url.placeholder": "http://192.168.2.4:8080",
      "pairing.url.hint": "Aparece na janela do servidor. Começa com http:// ou https://.",
      "pairing.code.label": "Código de pareamento",
      "pairing.code.placeholder": "XXXX-XXXX",
      "pairing.code.hint": "8 dígitos, como aparece no servidor.",
      "pairing.submit": "Parear e abrir a biblioteca",
      "pairing.submit.busy": "Pareando…",
      "pairing.manual.toggle": "Acesso avançado",
      "pairing.manual.back": "Usar um código de pareamento",
      "pairing.manual.label": "Valor de acesso manual",
      "pairing.manual.placeholder": "Valor dado por quem cuida do servidor",
      "pairing.manual.hint": "Só se o pareamento estiver desligado neste servidor. Peça o valor a quem cuida do servidor.",
      "pairing.manual.submit": "Entrar e abrir a biblioteca",
      "pairing.manual.busy": "Entrando…",
      "pairing.legend.select": "Selecionar",
      "pairing.legend.back": "Voltar",
      "osk.delete": "Apagar",
      "osk.clear": "Limpar",
      "osk.done": "Pronto",
      "osk.shift": "Maiúsc.",
      "osk.space": "Espaço",
      "osk.cancel": "Cancelar",
      "osk.insertSpace": "Inserir espaço",
      "osk.doneKbd": "Termine na tecla Pronto",

      "pairing.error.url.required": "Digite o endereço do servidor que aparece na janela do servidor.",
      "pairing.error.url.invalid": "Digite o endereço completo, começando com http:// ou https://.",
      "pairing.error.code.required": "Digite o código de pareamento de 8 dígitos que aparece no servidor.",
      "pairing.error.code.invalid": "O código de pareamento tem 8 dígitos, como 4821‑7730.",
      "pairing.error.manual.required": "Digite o valor de acesso que o responsável pelo servidor passou.",
      "pairing.error.expired": "Código errado ou expirado. Confira o código na janela do servidor ou reinicie o servidor para gerar um novo.",
      "pairing.error.manual.rejected": "Esse valor de acesso não foi aceito. Confira com quem cuida do servidor.",
      "pairing.error.locked": "Muitas tentativas erradas. O pareamento fica bloqueado por alguns minutos. Espere e tente o código que aparece no servidor.",
      "pairing.error.unreachable": "Não foi possível alcançar o servidor em {url}. Confira se o endereço está certo e se o servidor está ligado.",
      "pairing.error.unavailable": "O pareamento está desligado neste servidor. Use o acesso avançado se o responsável passou um valor.",
      "pairing.error.use_manual": "Usar acesso avançado",
      "pairing.error.server": "O servidor respondeu com um erro{code}. Tente de novo em instantes.",
      "pairing.error.unknown": "Não foi possível parear. Confira o endereço e o código e tente de novo.",

      "server.online": "Servidor conectado",
      "server.offline": "Servidor indisponível",
      "server.notPaired": "Não pareado",
      "server.accessDenied": "Acesso negado",
      "server.connecting": "Conectando…",
      "server.pairing": "Pareando…",
      "quick.online": "Online",
      "quick.unavailable": "Indisponível",

      "settings.server.title": "Servidor",
      "settings.paired": "Pareado",
      "settings.notPaired": "Não pareado",
      "settings.server.address": "Endereço do servidor",
      "settings.server.addressHelp": "Use o endereço que aparece na janela do servidor.",
      "settings.server.openPairing": "Abrir pareamento",
      "settings.server.openPairingValue": "Sem conexão",
      "settings.server.openPairingHelp": "Voltar para a tela de pareamento.",
      "settings.advanced": "Avançado",
      "settings.repair": "Parear este PC de novo",
      "settings.repair.value": "Precisa de novo código",
      "settings.repair.help": "Só se você trocou de servidor ou perdeu o acesso. Precisa de um novo código do servidor.",
      "settings.disconnect": "Desconectar este PC",
      "settings.disconnect.value": "Apaga o pareamento",
      "settings.disconnect.help": "Apaga o pareamento deste PC e volta para a tela de primeiro acesso. Jogos e saves continuam no servidor.",
      "settings.server.note": "No PC do servidor, coloque os jogos em library\\xbox360\\MyGame.iso, library\\xbox360\\MyGame\\default.xex ou library\\xbox360\\MyGame.data\\Data0000 (pacote GOD) e reinicie o servidor.",
      "settings.backPairing": "Pareamento",

      "repair.title": "Parear este PC de novo?",
      "repair.body": "Você vai precisar de um novo código de pareamento do servidor. Sua biblioteca e seus saves continuam como estão.",
      "repair.cancel": "Cancelar",
      "repair.confirm": "Parear de novo",
      "disconnect.title": "Desconectar este PC?",
      "disconnect.body": "Este PC vai precisar de um novo código de pareamento para se conectar de novo. Os jogos no servidor e seus saves não mudam.",
      "disconnect.confirm": "Desconectar",
      "disconnect.busy": "Desconectando…",
    },
  };

  const LANGS = ["pt-BR", "en"];

  function normalizeLang(raw) {
    const value = String(raw || "").trim().toLowerCase();
    if (value === "pt" || value.startsWith("pt-") || value.startsWith("pt_")) return "pt-BR";
    return "en";
  }

  // First preferred language wins (so ["en-US","pt-BR"] stays English);
  // any Portuguese entry when nothing earlier matched maps to pt-BR;
  // everything else falls back to English.
  function detectLang(search, languages) {
    let override = "";
    try { override = new URLSearchParams(search || "").get("lang") || ""; } catch (e) { /* no URLSearchParams */ }
    if (override) return normalizeLang(override);
    const list = (Array.isArray(languages) ? languages : [languages])
      .filter((l) => typeof l === "string" && l.trim());
    for (const entry of list) {
      const lang = entry.trim().toLowerCase();
      if (lang === "pt" || lang.startsWith("pt-") || lang.startsWith("pt_")) return "pt-BR";
      if (lang === "en" || lang.startsWith("en-") || lang.startsWith("en_")) return "en";
    }
    return "en";
  }

  let current = "en";

  function setLang(lang) {
    current = normalizeLang(lang);
    return current;
  }

  function t(key, vars) {
    const table = STRINGS[current] || STRINGS.en;
    let text = table[key];
    if (text === undefined) text = STRINGS.en[key];
    if (text === undefined) text = key;
    if (vars) {
      text = text.replace(/\{(\w+)\}/g, (m, name) =>
        vars[name] === undefined || vars[name] === null ? "" : String(vars[name]));
    }
    return text;
  }

  // Translates declarative hooks in the markup:
  //   data-i18n="key"               -> textContent
  //   data-i18n-placeholder="key"   -> placeholder
  //   data-i18n-aria-label="key"    -> aria-label
  //   data-i18n-help="key"          -> data-help (Settings help line)
  function apply(root) {
    const scope = root || (typeof document !== "undefined" ? document : null);
    if (!scope) return;
    if (typeof document !== "undefined" && scope === document) {
      document.documentElement.lang = current;
    }
    scope.querySelectorAll("[data-i18n]").forEach((el) => {
      el.textContent = t(el.dataset.i18n);
    });
    scope.querySelectorAll("[data-i18n-placeholder]").forEach((el) => {
      el.setAttribute("placeholder", t(el.dataset.i18nPlaceholder));
    });
    scope.querySelectorAll("[data-i18n-aria-label]").forEach((el) => {
      el.setAttribute("aria-label", t(el.dataset.i18nAriaLabel));
    });
    scope.querySelectorAll("[data-i18n-help]").forEach((el) => {
      el.dataset.help = t(el.dataset.i18nHelp);
    });
  }

  function init(search, languages) {
    if (arguments.length === 0) {
      const nav = typeof navigator !== "undefined" ? navigator : {};
      const langs = Array.isArray(nav.languages) && nav.languages.length ? nav.languages : [nav.language];
      const q = typeof location !== "undefined" ? location.search : "";
      return setLang(detectLang(q, langs));
    }
    return setLang(detectLang(search, languages));
  }

  const RetroI18n = { STRINGS, LANGS, get lang() { return current; }, init, setLang, t, detectLang, normalizeLang, apply };
  if (typeof module !== "undefined" && module.exports) module.exports = RetroI18n;
  global.RetroI18n = RetroI18n;

  // Loaded before app.js: pick the language and translate the static markup.
  if (typeof document !== "undefined") {
    init();
    if (document.readyState === "loading") {
      document.addEventListener("DOMContentLoaded", () => apply(document));
    } else {
      apply(document);
    }
  }
})(typeof window !== "undefined" ? window : globalThis);
