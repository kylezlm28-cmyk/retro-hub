"use strict";
// Admin login/setup forms (issue #118, S6; username + password
// registration since #157). Plain fetch POSTs (the admin CSP
// forbids inline scripts and form posts); the server answers JSON
// and sets the session cookie. Strings come from the shared i18n
// table (English/pt-BR by stored choice, then system language, with
// ?lang= override like the main admin); the English text baked into
// the HTML stays as the no-script fallback. The forms use novalidate
// plus localized inline errors (#180) so the browser cannot show
// OS-locale bubbles (e.g. pt-PT wording on a pt-BR page).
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
  const query = new URLSearchParams(location.search);
  let currentLang = "en";
  let lastErrorKey = "";
  let noticeKey = "";
  const err = document.getElementById("auth-error");
  const notice = document.getElementById("auth-notice");
  const registerHint = document.getElementById("register-hint");

  const showError = (key, field) => {
    lastErrorKey = key;
    if (err) {
      err.textContent = translateAuth(key);
      err.hidden = false;
    }
    if (field) {
      field.setAttribute("aria-invalid", "true");
      field.focus({ preventScroll: false });
    }
  };
  const clearError = () => {
    lastErrorKey = "";
    if (err) {
      err.textContent = "";
      err.hidden = true;
    }
    document.querySelectorAll("[aria-invalid]").forEach((el) => el.removeAttribute("aria-invalid"));
  };
  // `/admin/setup` redirects here with ?notice=exists once the one
  // admin account exists (#181). Only show it when the server also
  // hid the register hint, so a hand-typed query can never claim an
  // account exists on a fresh server.
  if (notice && registerHint && registerHint.hidden && query.get("notice") === "exists") {
    noticeKey = "auth.noticeAccountExists";
  }

  const applyAuthLanguage = (lang) => {
    currentLang = I18n ? I18n.pickLanguage([lang]) : "en";
    if (I18n) {
      translateAuth = I18n.createTranslator(currentLang).t;
      document.documentElement.lang = currentLang;
      document.querySelectorAll("[data-i18n]").forEach((el) => {
        el.textContent = translateAuth(el.getAttribute("data-i18n"));
      });
      document.querySelectorAll("[data-i18n-aria-label]").forEach((el) => {
        el.setAttribute("aria-label", translateAuth(el.getAttribute("data-i18n-aria-label")));
      });
      const titleEl = document.querySelector("[data-i18n-title]");
      if (titleEl) document.title = translateAuth(titleEl.getAttribute("data-i18n-title"));
    }
    document.querySelectorAll("[data-set-lang]").forEach((b) => {
      b.setAttribute("aria-pressed", String(b.getAttribute("data-set-lang") === currentLang));
    });
    if (notice) {
      notice.textContent = noticeKey ? translateAuth(noticeKey) : "";
      notice.hidden = !noticeKey;
    }
    if (err && lastErrorKey) err.textContent = translateAuth(lastErrorKey);
  };

  if (I18n) {
    const override = query.get("lang");
    const detected = I18n.pickLanguage(
      navigator.languages && navigator.languages.length ? navigator.languages : [navigator.language],
      override || I18n.readStoredLang() || undefined,
    );
    applyAuthLanguage(detected);
    document.querySelectorAll("[data-set-lang]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const next = btn.getAttribute("data-set-lang");
        if (next !== "en" && next !== "pt-BR") return;
        I18n.saveLang(next);
        // A ?lang= override in the address bar would win on reload;
        // drop it once the user picks a language explicitly.
        if (query.has("lang")) {
          const url = new URL(location.href);
          url.searchParams.delete("lang");
          history.replaceState(null, "", url.pathname + (url.search ? url.search : "") + url.hash);
        }
        applyAuthLanguage(next);
      });
    });
  }

  const post = async (url, body) => {
    let resp;
    try {
      resp = await fetch(url, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
      });
    } catch (_) {
      showError("auth.unreachable");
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
    showError(key || "auth.genericFailure");
    return false;
  };

  document.querySelectorAll(".auth-form input").forEach((input) => {
    input.addEventListener("input", () => {
      if (lastErrorKey) clearError();
      else input.removeAttribute("aria-invalid");
    });
  });

  const loginForm = document.getElementById("login-form");
  if (loginForm) {
    loginForm.addEventListener("submit", (e) => {
      e.preventDefault();
      clearError();
      const usernameEl = document.getElementById("login-username");
      const passwordEl = document.getElementById("login-password");
      const username = usernameEl.value.trim();
      const password = passwordEl.value;
      if (!username) {
        showError("auth.errorUsernameRequired", usernameEl);
        return;
      }
      if (!password) {
        showError("auth.errorPasswordRequired", passwordEl);
        return;
      }
      post("/admin/api/login", { username, password });
    });
  }

  const setupForm = document.getElementById("setup-form");
  if (setupForm) {
    setupForm.addEventListener("submit", (e) => {
      e.preventDefault();
      clearError();
      const usernameEl = document.getElementById("setup-username");
      const passwordEl = document.getElementById("setup-password");
      const username = usernameEl.value.trim();
      const password = passwordEl.value;
      if (!username) {
        showError("auth.errorUsernameRequired", usernameEl);
        return;
      }
      if (username.length > 64 || /[\u0000-\u001f\u007f]/.test(username)) {
        showError("auth.errorUsernameInvalid", usernameEl);
        return;
      }
      if ([...password].length < 5) {
        showError("auth.errorPasswordShort", passwordEl);
        return;
      }
      post("/admin/api/setup", { username, password });
    });
  }
});
