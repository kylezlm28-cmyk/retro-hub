"use strict";
// Admin login/setup forms (issue #118, S6). Plain fetch POSTs
// (the admin CSP forbids inline scripts and form posts); the
// server answers JSON and sets the session cookie.
document.addEventListener("DOMContentLoaded", () => {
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
      showError("Could not reach the server. Is it running?");
      return false;
    }
    if (resp.ok) {
      location.href = "/admin/";
      return true;
    }
    let msg = "Sign-in failed.";
    try {
      const data = await resp.json();
      if (data && data.error) msg = String(data.error);
    } catch (_) { /* keep the generic line */ }
    showError(msg);
    return false;
  };
  const loginForm = document.getElementById("login-form");
  if (loginForm) {
    loginForm.addEventListener("submit", (e) => {
      e.preventDefault();
      post("/admin/api/login", {
        password: document.getElementById("login-password").value,
      });
    });
  }
  const setupForm = document.getElementById("setup-form");
  if (setupForm) {
    setupForm.addEventListener("submit", (e) => {
      e.preventDefault();
      post("/admin/api/setup", {
        code: document.getElementById("setup-code").value,
        password: document.getElementById("setup-password").value,
      });
    });
  }
});
