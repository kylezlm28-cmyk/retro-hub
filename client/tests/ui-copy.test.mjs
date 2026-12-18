// Empty-library and pairing-only Settings copy (client UI).
// Run: node --test client/tests/ui-copy.test.mjs
// These read the shipped page/script as text: the empty state is
// the full-screen notice screen with its folder icon (#94), and
// no visible UI text may present a manual sign-in secret as a
// normal field.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const here = dirname(fileURLToPath(import.meta.url));
const html = readFileSync(join(here, "..", "src", "index.html"), "utf8");
const js = readFileSync(join(here, "..", "src", "app.js"), "utf8");
const css = readFileSync(join(here, "..", "src", "style.css"), "utf8");

test("empty library is the full-screen notice state with its folder icon (#94)", () => {
  // Slice 7 of #79 puts the empty library on the existing notice
  // screen (superseding the earlier inline hint): title, plain
  // help, Refresh button, folder icon. The old inline hint is gone
  // from the systems screen, and folder-layout paths stay out of
  // the main view (they live in Settings, pinned below).
  const systems = html.slice(html.indexOf('id="screen-systems"'), html.indexOf('id="screen-library"'));
  assert.ok(!systems.includes('id="empty-hint"'), "inline hint removed");
  assert.ok(!systems.includes("library\\xbox360"), "no folder paths on the home screen");
  assert.ok(js.includes('showNotice(t("library.empty.title"), t("library.empty.text"), t("library.empty.action"), refreshGames, "empty"'), "empty answer shows the localized notice");
  assert.ok(js.includes('"empty")'), "empty notice selects its folder icon");
  assert.ok(js.includes('t("library.empty.text")'), "plain help copy goes through i18n");
  assert.ok(!js.includes("EMPTY_LIBRARY_TEXT"), "folder layout is not rendered by app.js");
  const notice = html.slice(html.indexOf('id="notice"'), html.indexOf('id="launch-view"'));
  assert.ok(notice.includes('data-notice-icon="folder"'), "folder icon exists");
  assert.ok(notice.includes('id="notice-btn"'), "notice keeps its one button");
});

test("folder-layout instructions live in Settings, not the main view", () => {
  const pane = html.slice(html.indexOf('data-pane="server"'), html.indexOf('data-pane="storage"'));
  assert.ok(pane.includes("library\\xbox360\\MyGame.iso"), "ISO layout in Settings");
  assert.ok(pane.includes("default.xex"), "folder layout in Settings");
  assert.ok(pane.includes("GOD package"), "GOD layout in Settings");
});

test("first-access pairing screen owns the pair form; Settings has no pair form (#158)", () => {
  const screen = html.slice(html.indexOf('id="screen-pairing"'), html.indexOf('id="screen-settings"'));
  assert.ok(screen.includes('id="pairing-form"'), "pairing form exists");
  assert.ok(screen.includes('id="pairing-url"'), "server address field");
  assert.ok(screen.includes('id="pairing-code"') && screen.includes('data-osk="code"') && screen.includes('placeholder="XXXX-XXXX"'), "pairing code field with XXXX-XXXX format");
  assert.ok(screen.includes('id="pairing-submit"') && screen.includes('type="submit"'), "primary pair action");
  assert.ok(screen.includes('id="pairing-steps"') && screen.includes('id="pairing-title"'), "where-to-find-the-code steps");
  assert.ok(screen.includes('id="pairing-manual-field" hidden') && screen.includes('id="pairing-mode-toggle"'), "advanced sign-in starts folded");
  assert.ok(screen.includes('id="pairing-error" role="alert" hidden'), "error line is announced and starts hidden");
  assert.ok(screen.includes('id="pairing-back-legend" hidden'), "Back legend only shows in the repair view");
  assert.ok(screen.includes('id="pairing-legend"'), "pairing legend exists");
  // Steps for finding the code on the server (English fallback copy).
  assert.ok(screen.includes("Retro Hub Server window"), "step 1 names the server window");
  assert.ok(screen.includes("8-digit pairing code"), "step 2 mentions the 8-digit code");
  assert.ok(!html.includes('id="notice-steps"'), "old notice steps are gone");
  assert.ok(!js.includes('title === "Connect to your server"'), "notice no longer special-cases pairing");
  // Settings > Server: paired read-only row, no pair form by default.
  const pane = html.slice(html.indexOf('data-pane="server"'), html.indexOf('data-pane="storage"'));
  assert.ok(pane.includes('id="server-paired-address"') && pane.includes('id="server-paired-url"'), "paired server shown read-only");
  assert.ok(pane.includes('id="open-pairing"'), "unpaired pointer back to the pairing screen");
  assert.ok(!pane.includes('id="pair"'), "no pair button in Settings");
  assert.ok(!pane.includes('data-edit="pair-code"'), "no pairing code row in Settings");
  assert.ok(!pane.includes("<span>Pairing code</span>"), "no pairing code label in Settings");
  assert.ok(!/<span>Token<\/span>|Manual token/i.test(pane), "no normal sign-in-secret row");
  assert.ok(!pane.includes('id="manual-signin"'), "no manual sign-in row in Settings");
  assert.ok(!/id="pair-code"/.test(html), "pairing code input lives only on the pairing screen");
  assert.ok(!/id="manual-signin"/.test(html.slice(html.indexOf('id="screen-settings"'), html.indexOf('id="osk"'))), "manual sign-in input not in Settings");
  // Re-pair/disconnect live behind the collapsed Advanced fold.
  const foldAt = pane.indexOf('id="advanced-toggle"');
  const repairAt = pane.indexOf('id="re-pair"');
  const disconnectAt = pane.indexOf('id="disconnect"');
  assert.ok(foldAt > 0 && repairAt > foldAt && disconnectAt > repairAt, "Advanced fold sits above Re-pair and Disconnect");
  assert.ok(pane.includes('aria-expanded="false"'), "fold starts closed");
  assert.ok(pane.includes('id="advanced-server" hidden'), "fold content hidden by default");
  assert.ok(html.includes('id="re-pair-confirm-dialog"') && html.includes('id="re-pair-cancel"') && html.includes('id="re-pair-confirm"'), "confirmation dialog exists");
  assert.ok(html.indexOf('id="re-pair-cancel"') < html.indexOf('id="re-pair-confirm"'), "Cancel comes before the destructive confirm");
});

test("first-access pairing wiring: states, focus, post-pair library load, i18n (#158)", () => {
  assert.ok(html.includes('<script src="i18n.js"></script>'), "i18n helper loaded");
  assert.ok(html.includes("data-i18n=\"pairing.title\""), "pairing title is translated");
  assert.ok(html.includes("data-i18n-placeholder=\"pairing.code.placeholder\""), "placeholder is translated");
  assert.ok(js.includes('RetroNav.isValidServerUrl(url)'), "URL validated before invoke");
  assert.ok(js.includes('RetroNav.isPairingCodeComplete(digits)'), "8-digit code validated before invoke");
  assert.ok(js.includes('RetroNav.formatPairingCode(digits)'), "code sent formatted XXXX-XXXX");
  assert.ok(js.includes('invoke("pair_server", { serverUrl: url, code:'), "pair goes through the Rust command");
  assert.ok(js.includes('RetroNav.pairErrorKind(raw)'), "pair errors mapped with the tested helper");
  assert.ok(js.includes('setServerState("pairing")'), "top bar shows pairing only during the request");
  assert.ok(js.includes('pairingSubmit.dataset.busy = on ? "true" : "false"'), "loading state wired on the button");
  assert.ok(js.includes('el.readOnly = on'), "fields lock while pairing");
  assert.ok(js.includes("async function finishPairing(config)") && js.includes("const ok = await refreshGames();"), "pairing success refreshes the library straight away");
  assert.ok(js.includes('if (currentScreen === "pairing") {\n    if (pairingBusy) {'), "pairing key handling exists");
  assert.ok(js.includes("if (el && el.tagName === \"INPUT\") { playUiSound(\"confirm\"); openOsk(el, el); }"), "pad A opens the OSK on pairing fields");
  assert.ok(js.includes('if (currentScreen === "pairing") {\n    movePairingFocus(dir);'), "pad directions walk the pairing fields");
  assert.ok(js.includes('input.dataset.labelKey && window.RetroI18n'), "OSK label follows the language");
  // Settings wiring.
  assert.ok(js.includes('field("server-paired-rows").hidden = !isPaired;'), "paired rows follow pairing state");
  assert.ok(js.includes('field("advanced-toggle").addEventListener("click"'), "Advanced fold toggles");
  assert.ok(js.includes('openServerConfirm("repair"'), "Re-pair goes through the confirm dialog");
  assert.ok(js.includes('openServerConfirm("disconnect"'), "Disconnect goes through the confirm dialog");
  assert.ok(js.includes('invoke("unpair_server")'), "Disconnect calls the Rust unpair command");
  assert.ok(js.includes('openPairing("repair")'), "confirming Re-pair opens the prefilled repair screen");
  assert.ok(js.includes('rePairCancelBtn.focus()'), "Cancel holds the initial focus in the confirm");
  assert.ok(js.includes('tok = "pairing"') || js.includes('pairing: ["server.pairing"'), "pairing server state string exists");
  // CSS: one focus ring, 18u card, reduced-motion spinner off.
  assert.ok(css.includes('.pair-input:focus {'), "input focus rule");
  assert.ok(css.includes('outline: calc(var(--u) * 3) solid #ffffff;'), "3u white focus ring");
  assert.ok(css.includes('.pairing-card {') && css.includes('border-radius: calc(18 * var(--u));'), "18u pairing card");
  assert.ok(css.includes('.pairing-submit[data-busy="true"] .pairing-spinner'), "busy spinner rule");
  assert.ok(css.includes('.server-indicator[data-state="pairing"]'), "top-bar pairing state style");
  assert.ok(css.includes('#re-pair-confirm-dialog .options-panel'), "confirm dialog styled like the other confirms");
});

test("no visible UI text names a token", () => {
  // The whole shipped page (labels, help texts, comments) is free
  // of the word; internal IPC names in app.js are not UI text.
  assert.ok(!/\btoken\b/i.test(html), "index.html must not mention it");
  assert.ok(!js.includes("rejected the token"), "old 401 wording is gone");
  assert.ok(!js.includes("enter the server token"), "old gate wording is gone");
});

test("picker legend says LB/RB Browse (same action as the arrows), never Switch (#32 Low2)", () => {
  const systems = html.slice(html.indexOf('id="screen-systems"'), html.indexOf('id="screen-library"'));
  assert.ok(systems.includes('aria-label="LB"'), "LB is an SVG shoulder glyph");
  assert.ok(systems.includes('aria-label="RB"'), "RB is an SVG shoulder glyph");
  assert.ok(systems.includes("Browse"), "LB/RB share the Browse label");
  assert.ok(!systems.includes("<kbd>LB</kbd>"), "no text LB key");
  assert.ok(!systems.includes("Switch"), "no separate Switch promise");
});

test("legends use SVG pad glyphs for controller buttons, text keys stay for the keyboard (#79 slice 1)", () => {
  // X left this list when X became the keyboard twin of the pad
  // X button in the library legend (#105): its keycap is a real
  // keyboard hint now, like Enter/Esc/R below.
  for (const label of ["A", "B", "Y"]) {
    assert.ok(html.includes(`class="pad-svg"`) && html.includes(`aria-label="${label}"`), `${label} pad glyph`);
  }
  // A/B pad buttons have no keyboard keycaps (Enter/Esc serve);
  // X and Y do since #104 (X cancels, Y opens Downloads), always
  // next to their SVG glyphs, never instead of them.
  for (const label of ["A", "B"]) {
    assert.ok(!html.includes(`<kbd>${label}</kbd>`), `no text ${label} key in a legend`);
  }
  assert.ok(html.includes('class="pad-svg shoulder"'), "shoulder pill glyphs");
  // Keyboard alternatives remain visible next to the pad glyphs.
  for (const key of ["<kbd>Enter</kbd>", "<kbd>Esc</kbd>", "<kbd>R</kbd>", "<kbd>Backspace</kbd>", "<kbd>X</kbd>"]) {
    assert.ok(html.includes(key), `${key} keyboard hint kept`);
  }
  // Y still refreshes in this slice: the legend must not promise
  // Downloads before the Downloads screen exists (#79 slice 3).
  assert.ok(html.includes('<kbd>Y</kbd></span><span data-i18n="legend.downloads"> Downloads</span>'), "Y glyph pairs with localized Downloads (#104)");
  assert.ok(html.includes('<kbd>R</kbd><span data-i18n="legend.refresh"> Refresh</span>'), "R alone refreshes (#104)");
});

test("adaptive hints: PlayStation glyphs, keycaps, mouse glyph and mode wiring (#81)", () => {
  for (const label of ["Cross", "Circle", "Square", "Triangle", "L1", "R1"]) {
    assert.ok(html.includes(`aria-label="${label}"`), `PlayStation ${label} glyph`);
    assert.ok(html.includes("ps-hint"), "PS glyphs sit in ps-hint spans");
  }
  assert.ok(html.includes('aria-label="Click"'), "mouse Click glyph on confirm items");
  assert.ok(html.includes("kbd-hint"), "keyboard hints wrapped as keycaps");
  assert.ok(css.includes('body[data-input-mode="playstation"] .ps-hint'), "PS mode shows PS glyphs");
  assert.ok(css.includes('body[data-input-mode="keyboard"] .pad-hint'), "keyboard mode hides pad glyphs");
  assert.ok(css.includes('body[data-input-mode="mouse"] .mouse-hint'), "mouse mode shows Click glyph");
  assert.ok(css.includes(".console-legend .kbd-hint kbd"), "keycap styling");
  assert.ok(js.includes("document.body.dataset.inputMode"), "app.js sets the mode");
  assert.ok(js.includes('noteInput("keyboard")'), "keyboard input noted");
  assert.ok(js.includes('noteInput("mouse")'), "mouse input noted");
  assert.ok(js.includes('noteInput("gamepad")'), "deliberate pad input noted");
  assert.ok(js.includes('addEventListener("gamepaddisconnected"'), "disconnect refreshes hints");
  assert.ok(html.includes('aria-label="Menu"') && html.includes('aria-label="Options"'), "picker Settings has adaptive Menu/Options glyphs");
  assert.ok(!html.includes("<kbd>Menu</kbd><kbd>Tab</kbd>"), "picker Settings no longer uses static Menu/Tab text");
  assert.ok(js.includes('addEventListener("wheel"'), "wheel browsing wired");
  assert.ok(css.includes(".box:hover .box-clip"), "mouse hover feedback on cards");
});

test("library legend is live and promises only existing bindings (#79 slice 2)", () => {
  const lib = html.slice(html.indexOf('id="screen-library"'), html.indexOf('id="notice"'));
  assert.ok(lib.includes('class="console-legend library-legend"'), "library legend footer");
  assert.ok(lib.includes('id="library-action"'), "live A-action label element");
  assert.ok(lib.includes("Switch console"), "LB/RB wording");
  assert.ok(lib.includes('aria-label="Cross"'), "library legend uses the adaptive glyphs");
  assert.ok(lib.includes("> Downloads</span>") || lib.includes(" Downloads</span>"), "Y Downloads wording (#104)");
  assert.ok(lib.includes('<kbd>R</kbd><span data-i18n="legend.refresh"> Refresh</span>'), "library legend keeps localized R Refresh (#104)");
  // Both formerly-promised bindings are real now (#104 Y, #105 X),
  // so the no-promise loop is gone entirely.
  assert.ok(js.includes('const actionKey = mine ? "library.action.downloading" : failed ? "library.action.tryAgain" : here ? "library.action.play" : "library.action.download";'), "A label follows job/failure state");
  assert.ok(js.includes('here ? "library.action.play" : "library.action.download"'), "A label follows local/server state");
  assert.ok(js.includes('box-chip "'), "cover chips built in renderShelf");
  assert.ok(css.includes(".box.server-only .box-chip.download"), "server-only chip style");
  assert.ok(css.includes(".box.failed .box-chip.fail"), "failure chip style");
  assert.ok(css.includes('body:has(#osk:not([hidden])) .library-legend'), "library legend hides under the OSK");
});

test("letter index at 8+ games: legend entry, sheet, dim letters (#79 slice 4)", () => {
  const lib = html.slice(html.indexOf('id="screen-library"'), html.indexOf('id="notice"'));
  assert.ok(lib.includes('id="legend-letters"'), "legend entry element");
  assert.ok(lib.includes('aria-label="LT"'), "pad glyph is LT (Xbox)");
  assert.ok(lib.includes('aria-label="L2"'), "pad glyph is L2 (PlayStation)");
  assert.ok(lib.includes("<kbd>L</kbd>"), "keyboard keycap");
  assert.ok(lib.includes("> Letter</span>"), "legend label");
  assert.ok(html.includes('id="letter-sheet"') && html.includes('id="letter-grid"'), "sheet dialog markup");
  assert.ok(js.includes("RetroNav.letterIndexVisible(currentGames.length)"), "8+ gate in app.js");
  assert.ok(js.includes("RetroNav.firstIndexForLetter"), "jump uses the pure helper");
  assert.ok(js.includes("pad.buttons, 6") && js.includes("pad.buttons, 7"), "LT/RT edges open the sheet");
  assert.ok(js.includes('event.key === "l"'), "keyboard L opens the sheet");
  assert.ok(css.includes(".letter-key:disabled"), "empty letters styled disabled");
  assert.ok(css.includes("rgb(255 255 255 / .46)"), "Round 10 dim contrast for empty letters");
  assert.ok(css.includes("repeat(7, 1fr)"), "7-column letter grid");
});

test("Round 10 presentation tokens: glyph size, OSK corners, hidden legend, Pair button, focus ring (#79 slice 1)", () => {
  assert.ok(css.includes(".console-legend svg.pad-svg { width: calc(var(--u) * 40);"), "40u pad glyphs");
  assert.ok(css.includes(".console-legend svg.pad-svg.shoulder { width: calc(var(--u) * 60); }"), "60u shoulder pills");
  assert.ok(css.includes("#osk .dialog-panel { border-radius: calc(var(--u) * 18); }"), "18u OSK panel");
  assert.ok(css.includes("border-radius: calc(var(--u) * 12);"), "12u OSK field/keys");
  assert.ok(css.includes('body:has(#osk:not([hidden])) .stage-legend'), "underlying legend hides under the OSK");
  assert.ok(css.includes(".menu-action.primary {"), "primary button rule");
  assert.ok(css.includes(".menu-action.primary:focus { background: #ffffff;"), "Pair button solid only when focused");
  assert.ok(css.includes("#osk .osk-key:focus { outline: calc(var(--u) * 3) solid #ffffff;"), "3u OSK focus ring");
  assert.ok(css.includes("border: calc(var(--u) * 3) solid #ffffff;"), "3u shelf focus frame");
});

test("no preview badge remains in the shipped client (#66)", () => {
  // The removed badge's id, built dynamically so this assertion
  // itself leaves no reference to it in the client tree. The mock
  // plumbing (isPreview / mock invoke) stays; only the marker goes.
  const needle = ["preview", "badge"].join("-");
  assert.ok(!html.includes(needle), "no badge markup");
  assert.ok(!js.includes(needle), "no badge lookup or unhide");
  assert.ok(!css.includes(needle), "no badge styles");
  assert.ok(js.includes("const isPreview"), "mock-data plumbing kept");
});

test("picker state clearing and focus keeping go through the tested helpers (#32 Lows 1+3)", () => {
  assert.ok(js.includes("RetroNav.clearedForScreen({ activeSystem, currentGames }, name)"), "applyScreen clears on landing");
  assert.ok(js.includes("RetroNav.keptSystemId({ screen: currentScreen, systems, sysIndex, activeSystem })"), "renderGames uses the helper");
});

test("updates never take over the home screen; only the top-bar icon speaks (#88)", () => {
  assert.ok(!js.includes('showNotice(\n        "Update available"') && !js.includes('"Update available",\n'), "no full-screen takeover");
  assert.ok(html.includes('id="update-btn"'), "round top-bar update button exists");
  assert.ok(html.includes('id="update-btn" class="top-btn icon update-btn"'), "update button styling hook");
  assert.ok(js.includes("updateBtn.hidden = false"), "icon shown only for an available candidate");
  assert.ok(js.includes("updateBtn.hidden = true"), "icon hidden when current/unavailable");
  assert.ok(js.includes("topItems = () => [systemBtn, updateBtn, profileBtn]"), "icon reachable in the top-bar focus order (v3: no Settings button, avatar instead, #138)");
  assert.ok(js.includes('openMenu("about")'), "icon opens Settings About");
  assert.ok(js.includes('setCategory(mode === "profile" || mode === "about" ? mode : "server", false)'), "openMenu passes about through instead of falling back to server (#91 QA high)");
  assert.ok(css.includes('#topbar .update-btn[data-state="busy"]'), "busy icon state");
  assert.ok(css.includes('#topbar .update-btn[data-state="done"] .update-check'), "done icon state");
  assert.ok(css.includes('.menu-pane[data-pane="about"] .menu-row'), "compact About rows");
  assert.ok(css.includes('#update-disclaimer'), "About disclaimer budget rule");
});

test("About pane offers a manual update check that never installs by itself (#35 slice 1)", () => {
  const about = html.slice(html.indexOf('data-pane="about"'), html.indexOf('id="menu-help"'));
  assert.ok(about.includes('id="update-check" data-i18n="settings.about.check">Check for updates</button>'), "localized check button");
  assert.ok(about.includes('id="update-download" data-i18n="settings.about.download" hidden>Download update</button>'), "download starts hidden until an update exists");
  assert.ok(about.includes('id="update-show" data-i18n="settings.about.show" hidden>Show downloaded installer</button>'), "show-in-folder starts hidden");
  assert.ok(about.includes("never installs an update by itself"), "manual-install promise in the UI text");
  assert.ok(about.includes("Test builds are unsigned"), "unsigned-build warning is visible");
  // The page only ever asks Rust to check/download/show: no
  // installer execution path exists in the frontend.
  assert.ok(js.includes('invoke("check_for_update")'), "check goes through the Rust command");
  assert.ok(js.includes('invoke("download_update"'), "download goes through the Rust command");
  assert.ok(js.includes('invoke("show_update_file"'), "show-in-folder goes through the Rust command");
  assert.ok(js.includes('"update-progress"'), "download progress is wired");
  assert.ok(js.includes("checkForUpdateAtStartup"), "startup check is wired");
});

test("focus stays sensible on the empty notice screen (#94)", () => {
  // The notice button is the Refresh control: A/Enter/click runs
  // its action through playCurrent, and Tab/Menu still reach
  // Settings from the home screens.
  assert.ok(js.includes('t("library.empty.action"), refreshGames, "empty"'), "empty notice Refresh wired to refreshGames");
  assert.ok(js.includes("if (noticeActive) {\n    if (document.activeElement === noticeSecondaryBtn && noticeSecondaryAction) noticeSecondaryAction();\n    else if (noticeAction) noticeAction();"), "A/Enter runs the focused notice action");
  assert.ok(js.includes('noticeBtn.addEventListener("click", playCurrent)'), "click runs the same action");
  assert.ok(js.includes('noticeSecondaryBtn.addEventListener("click"'), "secondary notice button wired");
});

test("the launch view is modal: Tab traps or is ignored, pad Menu and openMenu cannot open Settings under it (#94 QA Medium)", () => {
  // Keyboard: Tab inside the visible launch view never falls
  // through to the Tab -> Settings shortcut below it.
  assert.ok(js.includes("RetroNav.launchTabAction({"), "keydown asks the launch Tab action");
  assert.ok(js.includes('trapDialog(event, [launchRetryBtn, launchBackBtn])'), "failure view traps Tab between Try again and Back");
  assert.ok(js.includes('if (launchTab === "ignore")'), "steps phase ignores Tab");
  const tabBranch = js.indexOf('if (event.key === "Tab") {\n    const launchTab');
  const settingsTab = js.indexOf("if (!busy) openSettings();");
  assert.ok(tabBranch >= 0 && settingsTab > tabBranch, "launch Tab handling runs before the Settings shortcut");
  // Pad Menu/Start (button 9) skips Settings while the view is up.
  assert.ok(js.includes("RetroNav.settingsBlockedByLaunch(!launchViewEl.hidden)"), "launch guard consulted by pad and menu paths");
  const padMenu = js.indexOf("padPrevButtons, pad.buttons, 9) && !busy");
  const padGuard = js.indexOf("settingsBlockedByLaunch", padMenu);
  const padOpen = js.indexOf("else if (isHome(currentScreen)) openQuickProfile();", padMenu);
  assert.ok(padMenu >= 0 && padGuard > padMenu && padGuard < padOpen, "pad Menu guard sits before the quick menu opens (v3: Menu toggles the avatar card, #138)");
  // Defense in depth: openMenu itself refuses while the view is up.
  const openMenuAt = js.indexOf("function openMenu(");
  assert.ok(js.indexOf("settingsBlockedByLaunch", openMenuAt) > openMenuAt, "openMenu refuses under the launch view");
  // The letter sheet (#95 merged after #94) must not open over the
  // failure view either (L key / LT-RT pad buttons reach it there).
  const letterAt = js.indexOf("function openLetterSheet()");
  assert.ok(letterAt >= 0 && js.indexOf("settingsBlockedByLaunch", letterAt) > letterAt, "letter sheet refuses under the launch view");
  // The view announces itself as a modal dialog.
  assert.ok(html.includes('id="launch-view" role="dialog" aria-modal="true"'), "launch view is a modal dialog");
});

test("Profile has an Interface sounds row wired like the music rows (#98)", () => {
  const pane = html.slice(html.indexOf('data-pane="profile"'), html.indexOf('data-pane="about"'));
  assert.ok(pane.includes('id="ui-sounds-toggle"'), "toggle row in Profile");
  assert.ok(pane.includes('<span data-i18n="settings.uiSounds">Interface sounds</span>'), "localized row label");
  assert.ok(pane.includes('data-value="ui-sounds-on"'), "row shows the draft value");
  assert.ok(js.includes("RetroNav.normalizeUiSoundSettings(savedProfile)"), "setting loads with the profile");
  assert.ok(js.includes("draftProfile.uiSoundsOn !== savedProfile.uiSoundsOn"), "Save sees an unsaved toggle");
  assert.ok(js.includes('playUiSound("move")') && js.includes('playUiSound("confirm")') && js.includes('playUiSound("back")'), "move/confirm/back clicks wired");
  assert.ok(js.includes("RetroNav.uiSoundAllowed(musicSettingsNow(), musicUnlocked)"), "player is gated on setting + first input");
});

test("letter sheet and launch view sounds ride the central movers (#98 rebase)", () => {
  assert.ok(js.includes('function jumpToLetter(idx) {\n  playUiSound("confirm");'), "letter jump confirms");
  assert.ok(js.includes('function moveLetterFocus(dir) {\n  playUiSound("move");'), "letter moves click");
  assert.ok(js.includes('if (letterSheetOpen) { playUiSound("back"); closeLetterSheet(); return; }'), "letter back clicks via goBack");
});

test("standalone Profile dialog fits its grown surface without clipping Save (#102)", () => {
  // Like About (#91 QA): surface grows to 700u while Profile
  // shows, the Save row insets inside the card, and standalone
  // spacing compacts (72u option lines, tighter preview bar).
  assert.ok(css.includes('.menu-surface:has(.menu-pane[data-pane="profile"]:not([hidden]))'), "profile grows the surface");
  assert.ok(css.includes('#settings:has(.menu-pane[data-pane="profile"]:not([hidden])) .menu-save'), "Save row insets for profile");
  assert.ok(css.includes("top: calc(872 * var(--u))"), "Save row top inside grown card");
  assert.ok(css.includes('min-height: calc(var(--u) * 72)'), "standalone option lines compacted to 72u");
  assert.ok(css.includes('height: calc(var(--u) * 72)'), "standalone choice buttons compacted to 72u");
  assert.ok(css.includes('margin-top: calc(var(--u) * 12)'), "preview bar margin compacted");
  assert.ok(css.includes('padding-top: calc(var(--u) * 14)'), "preview bar padding compacted");
  assert.ok(html.includes('<h3 id="panel-profile" data-i18n="settings.profile.title">Profile</h3><span class="status-chip" data-i18n="settings.onDevice">On this device</span>'), "profile chip wording matches v3 (#138 compare)");
  assert.ok(!html.includes("<span>On this PC</span>"), "no On-this-PC wording left in Profile");
});

test("notice focus, Esc dismissal and letter-sheet focus return (#102 Lows 1-3)", () => {
  assert.ok(js.includes("if (!noticeEl.hidden && !noticeBtn.hidden) noticeBtn.focus();"), "showNotice focuses its primary button");
  assert.ok(js.includes("const noticeButtons = [noticeBtn, noticeSecondaryBtn].filter((b) => !b.hidden);"), "notice Tab trap includes both actions");
  assert.ok(js.includes("trapDialog(event, noticeButtons)"), "Tab traps on the notice buttons instead of opening Settings");
  const goBack = js.slice(js.indexOf("function goBack()"), js.indexOf("function playCurrent()"));
  assert.ok(goBack.includes("if (noticeActive && isHome(currentScreen))"), "goBack has a notice branch");
  assert.ok(goBack.includes("clearNotice();"), "Esc on a notice clears it");
  assert.ok(js.includes("box.tabIndex = -1"), "game boxes can take programmatic focus");
  assert.ok(js.includes("const box = gamesList.children[RetroNav.clampIndex(focusedIndex, currentGames.length)];"), "letter sheet close refocuses the game");
  assert.ok(js.includes("if (box) box.focus({ preventScroll: true });"), "letter sheet close focuses the box");
});

test("Esc at the systems root stays silent (#102 Low 4)", () => {
  const goBack = js.slice(js.indexOf("function goBack()"), js.indexOf("function playCurrent()"));
  assert.ok(goBack.length > 0, "goBack found");
  // The unconditional back click before the branches is gone:
  // only effective steps (home-close, blur, library->systems,
  // notice dismissal) play it, so the root falls through silent.
  assert.ok(!goBack.includes('playUiSound("back");\n  if (!isHome(currentScreen)) goHome();'), "no unconditional back click");
  assert.ok((goBack.match(/playUiSound\("back"\)/g) || []).length >= 3, "effective branches still click");
  assert.ok(goBack.includes('else if (currentScreen === "library")'), "library step back kept");
});

test("Downloads screen is wired: Y opens, R only refreshes, actions ride the movers (#104)", () => {
  assert.ok(html.includes('id="downloads-dialog"'), "dialog exists");
  assert.ok(html.includes('id="downloads-list"'), "job list exists");
  assert.ok(html.includes('id="downloads-empty"'), "empty state exists");
  assert.ok(html.includes("Pause or resume") && html.includes("Cancel or clear"), "dialog legend actions");
  for (const cmd of ["list_downloads", "pause_download", "resume_download", "cancel_download", "clear_download"]) {
    assert.ok(js.includes(`"${cmd}"`), `frontend calls ${cmd}`);
  }
  assert.ok(js.includes("RetroNav.downloadActionFor(job.state, kind)"), "actions come from the tested state table");
  assert.ok(js.includes('if (downloadsOpen) { moveDownloadsFocus(dir); return; }'), "pad/keys move through handleDirection");
  assert.ok(js.includes('if (downloadsOpen) { void downloadsAction("primary"); return; }'), "A/Enter activates through activateFocused");
  assert.ok(js.includes('if (downloadsOpen) { playUiSound("back"); closeDownloads(); return; }'), "B/Esc goes back through goBack");
  // R is the only refresh key now: pad Y opens Downloads instead.
  assert.ok(js.includes('event.key === "y" || event.key === "Y"'), "keyboard Y opens Downloads");
  assert.ok(js.includes("void openDownloads();"), "pad Y opens Downloads");
  assert.ok(!/buttons, 3\)[^\n]*\n\s*refreshGames\(\)/.test(js), "pad Y no longer refreshes");
  assert.ok(js.includes('event.key === "r" || event.key === "R"'), "keyboard R still refreshes");
  // Downloads stays reachable while Play is preparing/downloading (#175).
  const openDl = js.slice(js.indexOf("async function openDownloads()"), js.indexOf("function closeDownloads()"));
  assert.ok(!openDl.includes("playing") && !openDl.includes("settingsBlockedByLaunch"), "openDownloads is not blocked by the launch view");
});

test("game options sheet (X): rows, gated remove, saves and restore (#105, #79 slice 6)", () => {
  const sheet = html.slice(html.indexOf('id="options-sheet"'), html.indexOf('<script src="nav.js">'));
  assert.ok(sheet.includes('role="dialog" aria-modal="true"'), "sheet is a modal dialog");
  assert.ok(sheet.includes('id="opt-play"') && sheet.includes('id="opt-saves"') && sheet.includes('id="opt-info"'), "Play/Saves/Information rows exist");
  assert.ok(sheet.includes('id="opt-saves-count"'), "Saves row carries the count slot");
  // Remove from this device starts disabled in markup; app.js
  // enables it only for a downloaded, non-downloading copy.
  assert.ok(/<button id="opt-remove"[^>]*disabled/.test(sheet), "remove row starts disabled until JS gates it");
  assert.ok(!sheet.includes("opt-remove-note") && !sheet.includes("Only a downloaded copy can be removed"), "no helper paragraph under Remove (v3, #138 compare)");
  assert.ok(!js.includes("optRemoveNote"), "no JS writes a remove helper note");
  assert.ok(!sheet.includes("Restoring replaces this PC's save"), "no extra explanation line in Saves (v3, #138 compare)");
  // Nothing in the sheet deletes: no Delete/Delete-save control at all.
  assert.ok(!sheet.includes("Delete"), "no delete wording or button in the sheet");
  assert.ok(sheet.includes('id="saves-list"') && sheet.includes('id="saves-empty"'), "saves list + empty state");
  // History slice (issue #6): server versions list + restore
  // confirm inside the same Saves view, Cancel focused first.
  assert.ok(sheet.includes('id="saves-versions-list"'), "versions list slot");
  assert.ok(sheet.includes('id="saves-restore-confirm"'), "restore confirm slot");
  assert.ok(
    sheet.indexOf('id="saves-restore-cancel"') < sheet.indexOf('id="saves-restore-confirm-btn"'),
    "Cancel row comes before Restore in the confirm",
  );
  assert.ok(js.includes('invoke("list_save_versions", { gameId: game.id })'), "versions come from the Rust list");
  assert.ok(js.includes('invoke("restore_save_version"'), "restore goes through the Rust command");
  assert.ok(js.includes("restoreConfirmOpen") && js.includes("saveVersionsError[game.id]"), "restore state + honest error line wired");
  assert.ok(js.includes('case "list_save_versions"') && js.includes('case "restore_save_version"'), "preview mock serves both commands");
  // Library legend gained the real X Options binding.
  const lib = html.slice(html.indexOf('id="screen-library"'), html.indexOf('id="notice"'));
  assert.ok(lib.includes('aria-label="X"') && lib.includes("> Options</span>"), "library legend X Options item");
  assert.ok(lib.includes("<kbd>X</kbd>"), "keyboard X hint");
  // Wiring: keyboard X and pad button 2 open it; the sheet is modal
  // for direction/activate/back and Tab; counts come from the
  // read-only Rust list and land on the facts line after Size.
  assert.ok(js.includes('openOptionsForFocused()'), "open entry point wired");
  assert.ok(js.includes("padPrevButtons, pad.buttons, 2)"), "pad X (button 2) wired");
  assert.ok(js.includes('invoke("list_game_saves", { gameId: game.id })'), "read-only Rust list call");
  assert.ok(js.includes('case "list_game_saves"'), "preview mock serves the same command");
  assert.ok(js.includes("if (optionsOpen) { moveOptionsFocus(dir); return; }"), "direction enters the sheet");
  assert.ok(js.includes("trapDialog(event, optionsFocusable())"), "Tab traps in the sheet");
  assert.ok(js.includes('here && saveCounts[game.id] > 0 ? RetroNav.saveCountText(saveCounts[game.id]) : null'), "where-line shows the count only when known and local (#138 v3)");
  assert.ok(js.includes("RetroNav.gameInformationRows(game, {"), "information rows go through the tested helper");
  assert.ok(css.includes(".options-panel"), "sheet panel styling");
  assert.ok(css.includes(".option-row:disabled"), "gated remove row styling");
  assert.ok(css.includes("body:has(#options-sheet:not([hidden])) .library-legend"), "library legend hides under the sheet");
  // #150: the Saves view scrolls inside the flex panel and the
  // legend is pinned (flex: none), so a long saves/versions list
  // cannot push the legend below the panel/viewport at 1080p/720p.
  assert.ok(css.includes("#options-saves-view {\n  flex: 1 1 auto; min-height: 0; overflow-y: auto;"), "saves content is the scrolling flex child");
  assert.ok(css.includes("display: flex; flex-direction: column; overflow: hidden;"), "saves panel stays viewport-high instead of growing with content");
  assert.ok(css.includes("padding-inline: calc(var(--u) * 8);"), "saves scrollport leaves room for the focus outline (#150 QA Low)");
  assert.ok(css.includes("#options-saves-view:not([hidden])) .options-panel > .console-legend { flex: none;"), "saves legend never shrinks out of the panel");
});

test("remove from this device: Keep-first confirm, cache-only delete, gated (#79 slice 6, R2)", () => {
  assert.ok(html.includes('id="remove-confirm-dialog"'), "confirm dialog exists");
  assert.ok(
    html.indexOf('id="remove-keep"') < html.indexOf('id="remove-confirm"'),
    "Keep row comes before Remove in the dialog",
  );
  assert.ok(html.includes("Only the downloaded copy on this PC is deleted."), "confirm says cache-only scope");
  assert.ok(html.includes("your saves are not touched"), "confirm promises saves stay");
  // Only the confirm invokes the deletion, and only through the
  // one Rust command; the sheet itself never deletes saves.
  assert.ok(js.includes('invoke("remove_game_from_device", { gameId: game.id })'), "delete goes through the Rust command");
  assert.ok(js.includes('case "remove_game_from_device"'), "preview mock serves the same command");
  const open = js.slice(js.indexOf("function openRemoveConfirm"), js.indexOf("function closeRemoveConfirm"));
  assert.ok(open.includes("removeKeepBtn.focus()"), "Keep is focused by default, never Remove");
  assert.ok(open.includes("pendingBack = false;"), "opening the confirm drops a queued transition back step");
  const openSheet = js.slice(js.indexOf("function openOptionsForFocused()"), js.indexOf("function closeOptionsSheet()"));
  assert.ok(openSheet.includes('job.state === "downloading"'), "downloading copies cannot be removed");
  assert.ok(openSheet.includes("optRemoveBtn.disabled = !optionsRemoveEnabled"), "remove row gated at open time");
  assert.ok(js.includes("if (removeConfirmOpen) { playUiSound(\"back\"); closeRemoveConfirm(); return; }"), "Esc/B keeps the game");
  assert.ok(js.includes("trapDialog(event, [removeKeepBtn, removeConfirmBtn])"), "Tab traps in the confirm");
  assert.ok(js.includes("game.cached = false;"), "success marks the copy gone locally");
  assert.ok(js.includes('t("remove.done", { title: game.title })'), "success status line goes through i18n");
  assert.ok(js.includes("downloadsJobs = downloadsJobs.filter((j) => j.gameId !== game.id);"), "stale finished job cleared locally after removal");
  // Closing the confirm while the invoke is pending resets the
  // busy flag, so a reopened confirm is never stuck unconfirmable.
  const closeConfirm = js.slice(js.indexOf("function closeRemoveConfirm"), js.indexOf("function moveRemoveConfirmFocus"));
  assert.ok(closeConfirm.includes("removeConfirmBusy = false;"), "closing the confirm resets its busy flag");
  const closeSheet = js.slice(js.indexOf("function closeOptionsSheet"), js.indexOf("function optionsStepBack"));
  assert.ok(closeSheet.includes("removeConfirmBusy = false;"), "closing the sheet over the confirm resets its busy flag");
});

test("X and Y ownership across Downloads and the options sheet (#104/#105 QA)", () => {
  // X means cancel/clear on the Downloads screen: the pad branch
  // for that sits before the options branch and owns button 2
  // while Downloads is open; the options opener also refuses
  // while Downloads is open (keyboard X included).
  const dlX = js.indexOf('downloadsOpen && RetroNav.edgePressed(padPrevButtons, pad.buttons, 2)');
  const optX = js.indexOf("openOptionsForFocused();\n    }\n    // Y opens Downloads");
  assert.ok(dlX >= 0 && optX > dlX, "pad X: Downloads cancel/clear branch comes first");
  assert.ok(js.includes("!downloadsOpen && !userPickerOpen && !quickOpen) {\n      openOptionsForFocused();"), "pad X options branch excludes the Downloads screen, the user picker and the quick menu");
  const openOpt = js.slice(js.indexOf("function openOptionsForFocused()"), js.indexOf("function closeOptionsSheet()"));
  assert.ok(openOpt.includes("downloadsOpen"), "openOptionsForFocused refuses over Downloads");
  // Y opens Downloads, never over the options sheet: the open
  // guard and the pad condition both exclude an open sheet, and
  // pad Y still never refreshes (#104: R is the only refresh).
  const openDl = js.slice(js.indexOf("async function openDownloads()"), js.indexOf("function closeDownloads()"));
  assert.ok(openDl.includes("optionsOpen"), "openDownloads refuses over the options sheet");
  assert.ok(js.includes("!downloadsOpen && !optionsOpen && !saveConflictOpen && !userPickerOpen && !quickOpen) {\n      void openDownloads();"), "pad Y excludes the open sheet, the save-conflict dialog, the user picker and the quick menu (#6 slice 2, #79 slice 8, #138)");
  assert.ok(!/buttons, 3\)[^\n]*\n\s*refreshGames\(\)/.test(js), "pad Y does not refresh");
  // Save sizes read in KB/MB, not raw bytes (#105 QA Low).
  assert.ok(js.includes('if (bytes >= 1024) return one(bytes / 1024) + " KB";'), "formatSize has the KB tier");
});

test("focus returns land on the box: Downloads Esc/B and Settings return (#108)", () => {
  // Downloads close focuses the home box first (letter-sheet
  // style); body is never a valid restore target, because plain
  // arrow-key play leaves DOM focus on body.
  const close = js.slice(js.indexOf("function closeDownloads()"), js.indexOf("async function downloadsAction"));
  assert.ok(close.includes("box.focus({ preventScroll: true })"), "closeDownloads focuses the home box");
  assert.ok(close.indexOf("box.focus") < close.indexOf("origin !== document.body"), "box comes before the origin fallback");
  assert.ok(close.includes("origin !== document.body"), "body origin is rejected");
  // Returning from Settings with no top-bar origin lands on the
  // focused box instead of the body the blur above left behind.
  const apply = js.slice(js.indexOf("function applyScreen(name)"), js.indexOf("function navigate(name, how, prepare)"));
  assert.ok(apply.includes('if (home && from === "settings")'), "settings-return focus branch");
  assert.ok(apply.includes("const list = name === \"library\" ? gamesList : systemsList;"), "settings return picks the home list");
  assert.ok(apply.includes("box.focus({ preventScroll: true })"), "settings return focuses the box");
});

test("a fast second Esc/B during a transition is queued, not lost (#108)", () => {
  assert.ok(js.includes("let pendingBack = false;"), "one queued back step is tracked");
  assert.ok(js.includes("if (busy) { pendingBack = true; return; }"), "goBack queues instead of dropping while busy");
  const nav = js.slice(js.indexOf("function navigate(name, how, prepare)"), js.indexOf("function showScreen(name, how)"));
  assert.ok(nav.includes("pendingBack = false;\n      goBack();"), "transition end replays the queued back step");
  assert.ok(nav.indexOf("run();") < nav.indexOf("endTransition();"), "catch path applies the screen before replaying");
});

test("downloads progress refreshes are throttled with a trailing refresh (#108)", () => {
  const sched = js.slice(js.indexOf("function scheduleDownloadsRefresh()"), js.indexOf("async function refreshDownloads()"));
  assert.ok(sched.includes("RetroNav.downloadRefreshDue"), "leading edge uses the tested throttle decision");
  assert.ok(sched.includes("setTimeout"), "a trailing refresh is scheduled inside the window");
  assert.ok(sched.includes("if (!downloadsOpen) return;"), "trailing refresh no-ops once closed");
  assert.ok(js.includes("if (downloadsOpen) scheduleDownloadsRefresh();"), "progress listener goes through the throttle");
  assert.ok(!js.includes("if (downloadsOpen) void refreshDownloads();"), "progress no longer re-renders unthrottled");
});

test("preview mock saves: uncached games have none, like the real command (#108)", () => {
  const mock = js.slice(js.indexOf('case "list_game_saves"'), js.indexOf('case "install_xenia"'));
  assert.ok(mock.includes("game.cached !== true"), "mock returns no saves for an uncached game");
  assert.ok(mock.includes('game.system_id !== "snes" && game.system_id !== "gba"'), "mock samples stay RetroArch-only");
  assert.ok(mock.includes('game.system_id !== "gb" && game.system_id !== "gbc"'), "mock samples cover GB/GBC (#119)");
  assert.ok(mock.includes('game.system_id !== "nds"'), "mock samples cover DS (#26)");
});

test("OSK legend: adaptive Done glyphs and the Space keycap (#81, #108)", () => {
  const osk = html.slice(html.indexOf('id="osk"'), html.indexOf('id="cache-dialog"'));
  assert.ok(!osk.includes("<kbd>Menu</kbd>"), "no static Menu chip in the OSK legend");
  assert.ok(osk.includes('aria-label="Menu"') && osk.includes('aria-label="Options"'), "Done adapts: Xbox Menu / PS Options glyphs");
  assert.ok(osk.includes('class="pad-hint xbox-hint"') && osk.includes('class="pad-hint ps-hint"'), "Done glyphs follow the input mode");
  assert.ok(osk.includes('class="mouse-hint"'), "Done has a mouse glyph");
  // #114 QA Low: in keyboard mode Done must show its key (Enter
  // presses the focused Done key). The item is has-mouse like
  // Select, so mouse mode hides the keycap behind the Click glyph.
  assert.ok(osk.includes('class="legend-item has-mouse"><span class="pad-hint xbox-hint"><svg class="pad-svg" viewBox="0 0 36 36" role="img" aria-label="Menu"'), "Done item carries has-mouse");
  const done = osk.slice(osk.indexOf('aria-label="Menu"'));
  assert.ok(done.includes("<kbd>Enter</kbd>"), "Done shows the Enter keycap in keyboard mode");
  assert.ok(done.indexOf("<kbd>Enter</kbd>") < done.indexOf("mouse-hint"), "Enter keycap sits with the Done glyphs");
  assert.ok(css.includes('body[data-input-mode="mouse"] .legend-item.has-mouse .kbd-hint'), "mouse mode hides keycaps on has-mouse items");
  // #81 leftover: Enter only presses the focused key, so in
  // keyboard mode the label must not read as "Enter Done"
  // (commits directly). Pad/mouse keep plain "Done" (button 9
  // / clicking the Done key really does finish); keyboard
  // mode swaps to the truthful finishing description.
  assert.ok(done.includes('<span class="lbl-done" data-i18n="osk.done">Done</span>'), "pad/mouse label stays Done (translated, #158)");
  assert.ok(done.includes('<span class="lbl-done-kbd" data-i18n="osk.doneKbd">Finish on Done key</span>'), "keyboard label describes the real finish: Enter presses the focused Done key");
  assert.ok(done.indexOf("<kbd>Enter</kbd>") < done.indexOf("lbl-done-kbd"), "keyboard label sits with its Enter keycap");
  assert.ok(css.includes('.console-legend .lbl-done-kbd { display: none; }'), "keyboard Done label hidden outside keyboard mode");
  assert.ok(css.includes('body[data-input-mode="keyboard"] .lbl-done-kbd { display: inline; }'), "keyboard Done label shows in keyboard mode");
  assert.ok(css.includes('body[data-input-mode="keyboard"] .lbl-done { display: none; }'), "plain Done label hidden in keyboard mode");
  assert.ok(css.includes('#osk .console-legend { gap: calc(18 * var(--u)); }'), "OSK legend gaps tightened so the longer keyboard label fits the panel");
  assert.ok(osk.includes('id="osk-space-hint" class="legend-item has-mouse"'), "Space hint hides its keycap in mouse mode (click the space key)");
  assert.ok(osk.includes("<kbd>Space</kbd>"), "Space keycap asked for by #81");
  assert.ok(osk.includes('id="osk-space-hint"'), "Space hint is addressable for digits-only fields");
  assert.ok(js.includes("oskSpaceHintEl.hidden = input.type === \"number\" || input.dataset.osk === \"code\""), "Space hint hides where spaces are stripped");
});

test("game cover tiles show the whole art, backdrop stays full-bleed (#116)", () => {
  assert.ok(css.includes(".box img {"), "shelf tile rule present");
  const boxImg = css.slice(css.indexOf(".box img {"), css.indexOf(".box.trim img {"));
  assert.ok(boxImg.includes("object-fit: contain;"), "shelf tiles letterbox landscape art instead of cropping");
  const launchImg = css.slice(css.indexOf(".launch-cover img {"), css.indexOf(".launch-cover-system {"));
  assert.ok(launchImg.includes("object-fit: contain;"), "launch cover letterboxes too");
  const bgImg = css.slice(css.indexOf(".bg-layer img {"), css.indexOf(".bg-layer img {") + 300);
  assert.ok(bgImg.includes("object-fit: cover;"), "backdrop stays full-bleed on purpose");
});

test("save-conflict dialog blocks Play and rides the central movers (#6 slice 2)", () => {
  assert.ok(html.includes('id="save-conflict-dialog"'), "dialog exists");
  for (const choice of ["local", "remote", "latest", "cancel"]) {
    assert.ok(html.includes(`data-choice="${choice}"`), `row for ${choice}`);
  }
  assert.ok(html.includes("Cancel — do not start the game"), "cancel row wording");
  assert.ok(js.includes('listen("save-conflict"'), "dialog opens from the Rust event");
  assert.ok(js.includes('invoke("resolve_save_conflict", { choice })'), "pick answers the waiting prepare");
  assert.ok(js.includes('if (saveConflictOpen) { moveSaveConflictFocus(dir); return; }'), "pad/keys move through handleDirection");
  assert.ok(js.includes("void chooseSaveConflict(\"cancel\")"), "B/Esc cancels through goBack/keydown");
  assert.ok(js.includes('String(e).includes("save conflict cancelled")'), "play() recognises the cancel marker");
  assert.ok(js.includes("hideLaunchView();"), "cancel hides the launch view instead of showing failure");
  assert.ok(js.includes('t("status.saveConflictCancelled", { title })'), "cancel status line goes through i18n");
  // The dialog closes only after the pick reached Rust: closing
  // first would strand Play if the invoke rejects.
  const choose = js.slice(
    js.indexOf("async function chooseSaveConflict"),
    js.indexOf("saveConflictRows.forEach"),
  );
  assert.ok(choose.length > 0, "chooseSaveConflict found");
  assert.ok(
    choose.indexOf('await invoke("resolve_save_conflict"') <
      choose.lastIndexOf("closeSaveConflict();"),
    "close happens after the awaited pick, not before",
  );
  assert.ok(choose.includes("saveConflictAnswering = false;"), "a failed pick re-arms the dialog");
  // A pick that arrives after Rust already resolved (its 120s
  // timeout, say) gets "no save conflict is waiting": that must
  // close the dialog, not leave keys trapped behind it.
  assert.ok(choose.includes('includes("no save conflict is waiting")'), "late pick recognises the closed prompt");
  // Opening the dialog drops a queued transition Esc (#108), so
  // its replay cannot cancel the dialog unasked.
  const openConflict = js.slice(js.indexOf("function openSaveConflict"), js.indexOf("function closeSaveConflict"));
  assert.ok(openConflict.includes("pendingBack = false;"), "queued back cleared when the dialog opens");
  assert.ok(choose.split("closeSaveConflict();").length >= 3, "late-pick branch closes the dialog too");
  // play()'s cancelled branch closes the dialog as well, so a
  // Rust-side timeout cancel cannot strand it open either.
  const cancelBranch = js.slice(
    js.indexOf('String(e).includes("save conflict cancelled")'),
    js.indexOf("playError = {"),
  );
  assert.ok(cancelBranch.includes("closeSaveConflict();"), "cancelled branch closes the dialog");
  assert.ok(
    cancelBranch.indexOf("closeSaveConflict();") < cancelBranch.indexOf("hideLaunchView();"),
    "dialog closes before the launch view hides",
  );
  // Kept-copy wording matches where each copy really lives: the
  // other PC's on the server, this PC's in the local backups.
  assert.ok(html.includes("an unpicked save from the other PC stays on the server"), "kept-copy wording");
  assert.ok(!html.includes("stays on the server and in this PC's backups"), "old both-places wording gone");
});

test("Game Boy and Game Boy Color on the selection screen, shared pixel-family art (#119, #182)", () => {
  assert.ok(js.includes('gb: { name: "Game Boy", maker: "Nintendo", year: 1989, aspect: 1.11'), "GB SYSTEM_INFO entry");
  assert.ok(js.includes('gbc: { name: "Game Boy Color", maker: "Nintendo", year: 1998, aspect: 1.11'), "GBC SYSTEM_INFO entry");
  assert.ok(js.includes('gb: ["#20261c", "#8a9a7b"]'), "GB stage room");
  assert.ok(js.includes('gbc: ["#2b2110", "#c9a94f"]'), "GBC stage room");
  assert.ok(js.includes('system_id: "gb"') && js.includes('system_id: "gbc"'), "preview mock carries GB/GBC games");
  // #182 replaces the photo cutouts and letter tiles with one original
  // SVG family shared by the client and the admin.
  const art = js.slice(js.indexOf("const SYSTEM_ART = {"), js.indexOf("function stageFallback"));
  assert.ok(art.includes('gb: "systems/gb.svg"') && art.includes('gbc: "systems/gbc.svg"'), "GB/GBC use the shared SVG art family");
  assert.ok(art.includes('gba: "systems/gba.svg"'), "GBA uses the shared SVG art family");
  assert.ok(!js.includes("controllers/"), "no controller photo cutouts remain");
});

test("local user picker: name+color on this PC only, nothing sent to the server (#79 slice 8)", () => {
  assert.ok(html.includes('id="user-picker-dialog"'), "picker dialog exists");
  assert.ok(html.includes("Who is playing?"), "picker title");
  assert.ok(html.includes("Pick your user. No password."), "subtitle matches v3 (#138 compare)");
  assert.ok(html.includes('id="switch-user"'), "Switch user row in the profile pane");
  assert.ok(js.includes('field("switch-user")'), "switch user is wired");
  assert.ok(js.includes('readStore("retro-hub.users"'), "users persist in local storage");
  assert.ok(js.includes('readStore("retro-hub.current-user"'), "last user is remembered locally");
  assert.ok(js.includes("RetroNav.normalizeUsers"), "stored users are normalized before use");
  assert.ok(js.includes("RetroNav.withUserAdded"), "add-user goes through the pure helper");
  assert.ok(js.includes("!hadCurrentUser || userPickerOpen || noticeActive"), "startup picker only on later runs, never over a notice");
  assert.ok(js.includes('localStorage.getItem("retro-hub.current-user") !== null'), "stored index 0 counts as a returning user (readStore would miss it)");
  assert.ok(js.includes("pad.buttons, 6) || RetroNav.edgePressed(padPrevButtons, pad.buttons, 7)) && !letterSheetOpen && !downloadsOpen && !optionsOpen && !userPickerOpen"), "pad LT/RT letter sheet gated on the picker");
  assert.ok(js.includes("padPrevButtons, pad.buttons, 2) && !optionsOpen && !letterSheetOpen && !downloadsOpen && !userPickerOpen"), "pad X options gated on the picker");
  assert.ok(css.includes(".user-picker-rows { display: flex; justify-content: flex-start;"), "picker cards left-aligned under the title (v3)");
  assert.ok(js.includes("disc.textContent = (Array.from((user.name || \"\").trim())[0]"), "picker disc shows one letter, not initials (v3)");
  assert.ok(js.includes("if (document.contains(back)) back.focus();"), "closing returns focus to the opener (Switch user)");
  assert.ok(js.includes("if (userPickerOpen) { backUserPicker(); return; }"), "Esc/B steps back out of the picker");
  assert.ok(js.includes("if (userPickerOpen) { moveUserPickerFocus(dir); return; }"), "arrows move through the central mover");
  assert.ok(js.includes("pendingBack = false;"), "opening the picker drops a queued transition back step");
  // Picking a user only rewrites the local profile store: no
  // invoke anywhere in the picker block may reach the server.
  const picker = js.slice(js.indexOf("// ---- Local user picker"), js.indexOf("// ---- Background music"));
  assert.ok(picker.length > 0, "picker block found");
  assert.ok(!picker.includes("invoke("), "picker never calls the backend");
});

test("RetroArch auto-install progress rides the launch view (#127)", () => {
  assert.ok(js.includes('listen("retroarch-progress"'), "frontend listens for the install progress event");
  assert.ok(js.includes('"launch.downloading.retroarch"'), "launch detail names the emulator download");
  assert.ok(js.includes('"launch.downloading.cores"'), "launch detail names the cores download");
  assert.ok(js.includes('p.stage === "cores"'), "stage picks the cores wording");
  assert.ok(js.includes('mockEmit("retroarch-progress"'), "preview mock serves the same event");
  assert.ok(js.includes('["snes", "gba", "gb", "gbc", "nds"].includes(game.system_id)'), "mock installs only for RetroArch systems (incl. DS, #26)");
});

test("PSP (#26): system entry, PPSSPP install progress, no RetroArch saves samples", () => {
  // Selection/stage entries are what groupSystems reads: without
  // the SYSTEM_INFO key a PSP game would fall back to its raw id.
  assert.ok(js.includes('psp: { name: "PlayStation Portable", maker: "Sony", year: 2004'), "PSP system info entry");
  assert.ok(js.includes('psp: ["#17263a", "#7fb2d9"]'), "PSP stage room entry");
  // The managed PPSSPP download rides the launch view like the
  // Xenia/RetroArch installs, and the preview mock serves it.
  assert.ok(js.includes('listen("ppsspp-progress"'), "frontend listens for the PPSSPP progress event");
  assert.ok(js.includes('t("launch.downloading.ppsspp", { size })'), "launch detail names the PPSSPP download");
  assert.ok(js.includes('mockEmit("ppsspp-progress"'), "preview mock serves the same event");
  assert.ok(js.includes('game.system_id === "psp"'), "mock installs PPSSPP for PSP only");
  assert.ok(js.includes("27658759"), "mock serves the pinned PPSSPP size");
  // PSP saves are emulator-local (managed memstick) with no sync
  // samples in the preview mock, so the RetroArch-only guard list
  // stays exactly as it was for DS.
  assert.ok(js.includes('game.system_id !== "nds"'), "mock save samples stay RetroArch-only (no PSP, #26)");
});

test("v3 home/library port: top bar, stage footer, where-line, neutral covers (#138)", () => {
  // Top bar: no Settings button (avatar menu instead), round
  // avatar on the right, server indicator with real states.
  assert.ok(!html.includes('id="settings-btn"'), "no Settings button in the top bar");
  assert.ok(html.includes('id="server-status"'), "server indicator present");
  assert.ok(html.includes('id="server-status-label" data-i18n="server.connecting">Connecting…'), "indicator starts checking");
  const topRight = html.slice(html.indexOf('id="top-right"'), html.indexOf("</header>"));
  assert.ok(topRight.indexOf('id="server-status"') < topRight.indexOf('id="profile-btn"'), "indicator sits before the avatar");
  assert.ok(topRight.indexOf('id="profile-btn"') < topRight.indexOf('id="clock"'), "avatar sits before the clock");
  assert.ok(js.includes('serverStatusEl.dataset.state = state'), "indicator state is driven by JS");
  assert.ok(js.includes('setServerState("online")'), "online only after a real successful list");
  assert.ok(js.includes('e && e.kind === "unauthorized" ? "accessDenied" : "offline"'), "offline after a failed list (401/403 is Access denied instead)");
  assert.ok(css.includes('#topbar #profile-btn { width: calc(56 * var(--u)); padding: 0; border-radius: 50%;'), "round 56u avatar");
  assert.ok(css.includes('#topbar #profile-btn #profile-name { display: none; }'), "avatar shows no boxed name");
  assert.ok(css.includes('.server-indicator[data-state="online"]::after'), "online dot");
  assert.ok(css.includes('#app[data-in-menu] #server-status { display: none; }'), "indicator hides in menus");
  // Settings + Refresh reachable through the avatar menu.
  assert.ok(html.includes('id="menu-refresh"'), "Refresh row lives in the avatar menu");
  assert.ok(js.includes('document.getElementById("menu-refresh")'), "Refresh row wired to refreshGames");
  // Stage: chevrons, centred dots + legend in one footer.
  assert.ok(html.includes('id="sys-arrows"') && html.includes('class="stage-arrow"'), "stage chevrons exist");
  assert.ok(js.includes('btn.dataset.direction === "right"'), "chevrons step the picker");
  assert.ok(html.includes('class="stage-footer"'), "dots and legend share the stage footer");
  assert.ok(css.includes('.stage-footer { position: absolute; left: 0; right: 0; bottom: calc(var(--u) * 54); }'), "stage footer placement");
  assert.ok(css.includes('.stage-arrow[data-direction="left"] { left: calc(var(--u) * 68); }'), "left chevron placement");
  assert.ok(html.includes('aria-label="Up"') && html.includes("> Profile</span>"), "stage legend ends with Profile (Up), not Settings");
  // Library: where-line with icon, divided facts, neutral
  // typeset covers, 18px corners, rounded focus ring, raised shelf.
  assert.ok(html.includes('id="detail-where"'), "where-line element exists");
  assert.ok(js.includes('"where.onDevice"') && js.includes('"where.onServer"'), "where-line names device vs server from real cache state");
  assert.ok(!js.includes('["Saves", RetroNav.saveCountText'), "save count left the facts columns");
  assert.ok(css.includes('#screen-library .facts > div { padding: 0 calc(var(--u) * 44); border-left: 2px solid var(--line); }'), "divided facts row");
  assert.ok(css.includes('.box-face { background: var(--s3); }'), "neutral grey typeset covers");
  assert.ok(!js.includes("face.style.backgroundColor = tileColor(game)"), "no per-game typeset colour");
  assert.ok(css.includes('.box-clip { border-radius: calc(var(--u) * 18); background: var(--s2); }'), "18u cover corners");
  assert.ok(css.includes('#screen-library .box.focused .box-clip { outline: calc(var(--u) * 4) solid var(--ink);'), "rounded focus ring follows the corner");
  assert.ok(css.includes('#screen-library .box { top: calc(var(--u) * (967 - var(--bh))); }'), "raised shelf (round 4)");
  // Carousel (#138 QA): wrap-around neighbour slots at the
  // proto geometry, so both sides stay filled at the ends.
  assert.ok(js.includes("const STAGE_STEP = 610;"), "proto stage step");
  assert.ok(js.includes("const STAGE_SIDE = 0.43;"), "proto side scale");
  assert.ok(js.includes("(i - index + items.length) % items.length"), "neighbour slots wrap around the ends");
  assert.ok(js.includes("item.dataset.slot = slot;"), "slots remembered for the flank hop");
  // No-art fallback (v3 darkened room, #138 QA): plain/stage
  // backdrops sit at 5% lightness, never the saturated wash.
  assert.ok(js.includes('kind === "plain" || kind === "stage" ? 0.05 : 0.19'), "dark neutral no-art fallback");
});

test("v3 remaining screens: quick menu, settings sizes, sheets, notices, picker (#138)", () => {
  // Avatar quick menu: card markup, actions wired to the
  // existing screens, central pad/keyboard ownership.
  assert.ok(html.includes('id="quick-profile"'), "quick menu card exists");
  assert.ok(html.includes('aria-controls="quick-profile"'), "avatar button controls the card");
  for (const action of ["profile", "settings", "storage", "server", "switch-user", "refresh"]) {
    assert.ok(html.includes(`data-profile-action="${action}"`), `quick action ${action} exists`);
  }
  assert.ok(html.includes('id="quick-server-status"'), "quick menu shows the server state");
  assert.ok(js.includes("function openQuickProfile()"), "avatar opens the quick menu");
  assert.ok(js.includes('else if (isHome(currentScreen)) openQuickProfile();'), "pad Menu opens the quick menu on home screens");
  assert.ok(js.includes("if (quickOpen) { moveQuickFocus(dir); return; }"), "arrows move through the quick menu");
  assert.ok(js.includes("if (quickOpen) { playUiSound(\"back\"); closeQuickProfile(); return; }"), "B/Esc closes the quick menu");
  assert.ok(js.includes("trapDialog(event, quickActions)"), "Tab traps in the quick menu");
  assert.ok(js.includes('quickAction(btn.dataset.profileAction)'), "quick actions click through");
  assert.ok(css.includes("#quick-profile { position: absolute;"), "quick card anchored under the avatar");
  assert.ok(css.includes('.quick-profile-card { padding: calc(var(--u) * 19);'), "proto card padding");
  assert.ok(css.includes('#app:has(#profile-btn[aria-expanded="true"])'), "screen dims while the card is open");
  // Settings/profile: final v3 sizes (title, surface, rows,
  // chips, choices) and the compact profile pane budget.
  assert.ok(css.includes('.menu-title { font-size: calc(var(--u) * 64); }'), "64u menu title");
  assert.ok(css.includes('.menu-surface { padding: calc(var(--u) * 26) calc(var(--u) * 34); border-radius: calc(var(--u) * 18); }'), "proto surface padding and 18u corner");
  assert.ok(css.includes('.menu-row { min-height: calc(var(--u) * 64); border-radius: calc(var(--u) * 12); }'), "64u rows, 12u corners");
  assert.ok(css.includes('.status-chip { min-height: calc(var(--u) * 44);'), "pill status chip height");
  assert.ok(css.includes('.avatar-choice, .color-choice { width: calc(var(--u) * 76); height: calc(var(--u) * 72);'), "76x72 selectors");
  assert.ok(css.includes('.menu-pane[data-pane="profile"] .menu-row { min-height: calc(var(--u) * 56); }'), "profile pane rows compact so Switch/Refresh fit");
  // Downloads sheet: full-bleed layout, wide rows, SVG icons.
  assert.ok(css.includes('#downloads-dialog { place-items: stretch; background: var(--bg); }'), "downloads is a sheet");
  assert.ok(css.includes('#downloads-title { margin: 0; font-size: calc(var(--u) * 64);'), "sheet title size");
  assert.ok(css.includes('.download-row { min-height: calc(var(--u) * 100);'), "100u sheet rows");
  assert.ok(js.includes("icon.innerHTML = DOWNLOAD_ICONS[job.state]"), "download state icons are SVG glyphs");
  assert.ok(html.includes('id="downloads-empty"') && html.includes('viewBox="0 0 24 24" aria-hidden="true"><path d="M4 14h4l1.5 3h5L16 14h4M4 14l2.5-8h11L20 14v5H4z"/></svg>'), "empty downloads tray icon");
  // Options card + saves sheet (incl. server versions/restore).
  assert.ok(css.includes('#options-sheet:has(#options-saves-view:not([hidden]))'), "saves view switches the panel to a sheet");
  assert.ok(css.includes('#options-sheet .options-panel, #remove-confirm-dialog .options-panel,'), "card panel group");
  assert.ok(html.includes('id="opt-play-icon-down"'), "Play/Download glyph exists");
  assert.ok(js.includes('optPlayIconDownEl.toggleAttribute("hidden", here)'), "glyph follows the cached state");
  assert.ok(html.includes('id="saves-versions-list"'), "server versions list kept");
  assert.ok(html.includes('id="saves-restore-confirm-btn"'), "restore confirm kept");
  assert.ok(css.includes('#saves-restore-confirm .options-rows { display: flex;'), "restore choices are pills");
  // Notices keep their select legend; pairing steps moved to the
  // pairing screen itself (#158).
  assert.ok(html.includes('id="notice-legend"'), "notice legend exists");
  assert.ok(html.includes('id="notice-secondary"'), "notice keeps a secondary action button (#158)");
  assert.ok(css.includes(".notice-actions:not(:has(button:not([hidden]))) + .notice-legend { display: none; }"), "legend hides without a notice action button");
  assert.ok(css.includes('#notice-title { font-size: calc(var(--u) * 84); }'), "84u notice title");
  // User picker: cards on a sheet, preview + error in add view.
  assert.ok(css.includes('#user-picker-dialog { place-items: stretch; background: var(--bg); }'), "picker is a sheet");
  assert.ok(css.includes('#user-picker-dialog .user-initial { width: calc(var(--u) * 160);'), "160u user discs");
  assert.ok(html.includes('id="user-picker-avatar-preview"'), "create-user preview disc");
  assert.ok(html.includes('id="user-picker-error"'), "create-user error line");
  assert.ok(js.includes('userPickerErrorEl.textContent = userPickerNameInput.value.trim() ? t("userPicker.error.duplicate") : t("userPicker.error.empty");'), "create errors land on the error line");
  assert.ok(js.includes('i === currentUserIndex ? t("userPicker.lastUsed") : ""'), "current user marked Last used");
  // Letter sheet geometry follows the prototype grid.
  assert.ok(css.includes('.letter-grid { grid-template-columns: repeat(7, calc(var(--u) * 124));'), "124u letter keys");
  // Server indicator states are distinct (QA #139 Low): Not
  // paired and Access denied never masquerade as offline.
  assert.ok(js.includes('setServerState("notPaired")'), "unpaired shows its own state");
  assert.ok(js.includes('notPaired: ["server.notPaired", "server.notPaired"]'), "Not paired label (translated, #158)");
  assert.ok(js.includes('e && e.kind === "unauthorized" ? "accessDenied" : "offline"'), "401/403 shows Access denied, not offline");
  assert.ok(js.includes('accessDenied: ["server.accessDenied", "server.accessDenied"]'), "Access denied label (translated, #158)");
  assert.ok(css.includes('.server-indicator[data-state="notPaired"]'), "amber dot styling for the new states");
  assert.ok(css.includes('#settings[data-menu-mode="profile"] .profile-bar, #settings .profile-bar { display: none; }'), "top-bar preview bar hidden so it cannot overlap the help line");
});

test("v3 gap fixes: initial avatars, legend order, wide art, sliding dots (#138 follow-up)", () => {
  // Top bar + quick menu avatars show the active user's
  // initial (round 10); settings previews keep the chosen art.
  assert.ok(js.includes("function setInitialAvatar(el, profile)"), "initial avatar helper");
  assert.ok(js.includes("setInitialAvatar(profileBtn.querySelector"), "top bar shows the initial");
  assert.ok(js.includes("setInitialAvatar(quickProfileEl.querySelector"), "quick menu shows the initial");
  assert.ok(css.includes('#topbar #profile-btn .menu-avatar { font-size: calc(var(--u) * 24);'), "initial sized for the round avatar");
  // Library legend order is the fixed A B X Y LB/RB order.
  const lib = html.slice(html.indexOf('id="screen-library"'), html.indexOf('id="notice"'));
  assert.ok(lib.indexOf("> Downloads</span>") < lib.indexOf("Switch console"), "Downloads (Y) before Switch console (LB/RB)");
  // About carries no Preview chip (removed in round 5).
  const about = html.slice(html.indexOf('data-pane="about"'), html.indexOf('id="update-notes"'));
  assert.ok(!about.includes(">Preview</span>"), "no Preview chip on About");
  // Wide background art: small blur, darkened, overscanned.
  assert.ok(css.includes(".bg-layer.wide img {"), "wide art rule exists");
  assert.ok(css.includes("filter: blur(calc(var(--u) * 4)) brightness(.62);"), "prototype 4u blur on wide art");
  // Stage dots: one sliding marker, not per-dot dashes.
  assert.ok(html.includes('class="stage-dots" id="sys-dots"') || html.includes('id="sys-dots"'), "dots container exists");
  assert.ok(js.includes('sysDotMarker.className = "stage-dot-marker"'), "marker recreated with the dots");
  assert.ok(js.includes('"translateX(calc(" + sysIndex + " * var(--dot-step))) translateY(-50%)"'), "marker slides to the active system");
  assert.ok(css.includes(".stage-footer .stage-dots span.on::before { width: calc(var(--u) * 8);"), "dots stay plain under the marker");
  assert.ok(css.includes(".stage-footer .stage-dots span.stage-dot-marker {"), "marker styling");
  // Saves Back is a pill button like the other sheet actions.
  assert.ok(css.includes("#options-saves-view #saves-back {"), "saves Back pill");
  assert.ok(css.includes("border-radius: calc(var(--u) * 38);"), "pill radius");
});

test("initial avatar keeps a leading emoji whole (#138 QA Low)", () => {
  // charAt(0) splits a surrogate pair and shows a broken glyph;
  // Array.from takes the first full code point instead.
  assert.ok(js.includes("Array.from(name)[0]"), "first code point, not first code unit");
  assert.ok(!js.includes("name.charAt(0)"), "no charAt initial");
  const match = js.match(/function setInitialAvatar[\s\S]*?\n\}/);
  assert.ok(match, "setInitialAvatar is extractable");
  const setInitialAvatar = new Function("colors", match[0] + "; return setInitialAvatar;")([[null, "#f00"]]);
  const el = () => ({ textContent: "", style: { setProperty() {} } });
  const emoji = el();
  setInitialAvatar(emoji, { name: "🎮Player", color: 0 });
  assert.equal(emoji.textContent, "🎮", "emoji initial stays whole");
  const lower = el();
  setInitialAvatar(lower, { name: "  alice", color: 0 });
  assert.equal(lower.textContent, "A", "letter initial uppercased after trim");
  const empty = el();
  setInitialAvatar(empty, { name: "", color: 0 });
  assert.equal(empty.textContent, "?", "empty name falls back to ?");
});
