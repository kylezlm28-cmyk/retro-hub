"use strict";
// Admin login/setup forms (issue #118, S6; username + password
// registration since #157). Plain fetch POSTs (the admin CSP
// forbids inline scripts and form posts); the server answers JSON
// and sets the session cookie. Strings come from the shared i18n
// table (English/pt-BR by system language, ?lang= override like
// the main admin); the English text baked into the HTML stays as
// the no-script fallback.
let translateAuth = (key) =>
  ({
    "auth.unreachable": "Could not reach the server. Is it running?",
    "auth.genericFailure": "Sign-in failed.",
  })[key] || key;
const AUTH_ERROR_KEYS = {
  "password too short": "auth.errorPasswordShort",
  "username required": "auth.errorUsernameRequired",
  "invalid username": "auth.errorUsernameInvalid",
  "account already exists": "auth.errorAccountExists",
  "invalid username or password": "auth.errorInvalidLogin",
  "wrong password": "auth.errorInvalidLogin",
  "setup required": "auth.errorSetupRequired",
  "try again later": "auth.errorTryAgain",
  "busy, try again": "auth.errorTryAgain",
};
document.addEventListener("DOMContentLoaded", () => {
  const I18n = window.RetroAdminI18n;
  if (I18n) {
    const lang = I18n.pickLanguage(
      navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language],
      new URLSearchParams(location.search).get("lang"),
    );
    const { t } = I18n.createTranslator(lang);
    translateAuth = t;
    document.documentElement.lang = lang;
    document.querySelectorAll("[data-i18n]").forEach((el) => {
      el.textContent = t(el.getAttribute("data-i18n"));
    });
    const titleEl = document.querySelector("[data-i18n-title]");
    if (titleEl) document.title = t(titleEl.getAttribute("data-i18n-title"));
  }
  const err = document.getElementById("auth-error");
  const showError = (msg) => {
    if (!err) return;
    err.textContent = msg;
    err.hidden = false;
  };
  const post = async (url, body) => {
    let resp;
    try {
      resp = await fetch(url, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });
    } catch (_) {
      showError(translateAuth("auth.unreachable"));
      return false;
    }
    if (resp.ok) {
      location.href = "/admin/";
      return true;
    }
    let serverError = "";
    try {
      const data = await resp.json();
      if (data && data.error) serverError = String(data.error);
    } catch (_) { /* keep the generic line */ }
    const key = AUTH_ERROR_KEYS[serverError];
    showError(key ? translateAuth(key) : translateAuth("auth.genericFailure"));
    return false;
  };
  const loginForm = document.getElementById("login-form");
  if (loginForm) {
    loginForm.addEventListener("submit", (e) => {
      e.preventDefault();
      post("/admin/api/login", {
        username: document.getElementById("login-username").value,
        password: document.getElementById("login-password").value,
      });
    });
  }
  const setupForm = document.getElementById("setup-form");
  if (setupForm) {
    setupForm.addEventListener("submit", (e) => {
      e.preventDefault();
      post("/admin/api/setup", {
        username: document.getElementById("setup-username").value,
        password: document.getElementById("setup-password").value,
      });
    });
  }
});
