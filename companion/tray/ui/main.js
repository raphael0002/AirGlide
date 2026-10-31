// AirGlide tray window. Builds the DOM with textContent only (never innerHTML), so nothing the
// companion reports can inject markup. Talks to Rust only through Tauri's IPC.
"use strict";

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

// Follow the system: the tokens default to dark, light swaps every role at once.
const light = window.matchMedia("(prefers-color-scheme: light)");
const applyTheme = () => {
  document.documentElement.dataset.theme = light.matches ? "light" : "dark";
};
light.addEventListener("change", applyTheme);
applyTheme();

function el(tag, attrs, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs || {})) {
    if (key === "onclick") node.addEventListener("click", value);
    else if (value !== false && value !== null && value !== undefined) node.setAttribute(key, value);
  }
  for (const child of children) {
    if (child === null || child === undefined || child === false) continue;
    node.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
  return node;
}

function icon(name, className) {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("viewBox", "0 -960 960 960");
  svg.setAttribute("aria-hidden", "true");
  svg.setAttribute("class", `icon ${className || ""}`);
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", ICONS[name] || "");
  svg.append(path);
  return svg;
}

function button(label, className, onclick, iconName) {
  return el("button", { type: "button", class: className, onclick }, iconName && icon(iconName), label);
}

// Short-lived messages at the bottom. Errors stay longer and are announced assertively.
function toast(text, tone) {
  const node = el("div", { class: `toast ${tone || ""}`, role: tone === "error" ? "alert" : "status" }, text);
  $("toasts").append(node);
  setTimeout(() => node.classList.add("leaving"), tone === "error" ? 6000 : 3000);
  setTimeout(() => node.remove(), tone === "error" ? 6400 : 3400);
}

// Calls a command and turns a refusal into a message instead of silence.
async function call(command, args) {
  try {
    return await invoke(command, args);
  } catch (e) {
    toast(`Something went wrong: ${e}`, "error");
    return undefined;
  }
}

// ---- Signal ---------------------------------------------------------------------------------

// Arrival spread, not round trip: Good while the companion sees no unevenness, Poor past 30 ms.
function signal(link) {
  const ms = Number.parseFloat(link.p95_ms);
  if (!link.hint) return { bars: 3, word: "Good", tone: "good" };
  return ms < 30 ? { bars: 2, word: "Fair", tone: "fair" } : { bars: 1, word: "Poor", tone: "poor" };
}

// Color never stands alone: filled bars, then the number and the word.
function signalLine(link) {
  const s = signal(link);
  const bars = el("span", { class: `bars ${s.tone}`, "aria-hidden": "true" });
  for (let i = 1; i <= 3; i++) bars.append(el("span", { class: i <= s.bars ? "on" : "" }));
  return el("span", { class: "signal" }, bars, el("span", { class: "num" }, `${link.p95_ms} ms · ${s.word}`));
}

// ---- Main page ------------------------------------------------------------------------------

function card(className, ...children) {
  return el("section", { class: `card ${className || ""}` }, ...children);
}

function hero(iconName, title, text, tone, ...extra) {
  return card(
    `hero ${tone || ""}`,
    el("div", { class: "hero-icon" }, icon(iconName)),
    el("h2", {}, title),
    text && el("p", { class: "muted" }, text),
    ...extra,
  );
}

function heroCard(state) {
  if (state.error) return hero("error", "AirGlide can't run", state.error, "error");
  if (state.connected) {
    const c = state.connected;
    return hero(
      "touch_app",
      "Connected",
      `Phone ${c.short}… at ${c.from}`,
      "connected",
      state.link && el("p", {}, signalLine(state.link)),
      state.link?.hint && el("p", { class: "note" }, state.link.hint),
    );
  }
  if (!state.paired.length) {
    return hero(
      "qr_code_scanner",
      "Pair your phone",
      "Scan a code with the AirGlide app to use your phone as a mouse, touchpad and keyboard.",
      "",
      el(
        "div",
        { class: "actions center" },
        button("Show pairing code", "primary", () => openPairing(), "qr_code_scanner"),
        button("How it works", "text", () => $("help").showModal()),
      ),
    );
  }
  return hero(
    "touch_app",
    "Waiting for your phone",
    "Open AirGlide on your phone. It finds this computer and connects by itself.",
    "waiting",
    el("span", { class: "pulse", "aria-hidden": "true" }),
  );
}

function phonesCard(state) {
  if (!state.paired.length) return null;
  const connected = state.connected?.short;
  const rows = state.paired.map((p) => {
    const forget = button("", "icon-button", () => confirmForget(p), "close");
    forget.setAttribute("aria-label", `Forget phone ${p.short}`);
    forget.setAttribute("title", "Forget");
    return el(
      "li",
      { class: "row" },
      el("span", { class: "row-icon" }, icon("touch_app")),
      el(
        "span",
        { class: "row-text" },
        el("span", {}, `Phone ${p.short}…`),
        el("span", { class: "muted small" }, p.short === connected ? "Connected now" : "Paired"),
      ),
      forget,
    );
  });
  return card(
    "",
    el(
      "div",
      { class: "card-head" },
      el("h2", {}, "Phones"),
      button("Pair another", "tonal small-button", () => openPairing(), "qr_code_scanner"),
    ),
    el("ul", { class: "list" }, ...rows),
  );
}

const UNLOCK = {
  missing: ["Not installed", "Install AirGlide again to add it (needs an administrator)."],
  broken: ["Not answering", "Install AirGlide again to repair it."],
  off: ["Off", "Unlock this computer from your phone with a fingerprint."],
  phone: ["Finish on phone", "Confirm with your fingerprint or face in AirGlide."],
  on: ["On", "When this computer is locked, tap Unlock on your phone."],
  paused: ["Paused", "Windows no longer accepts the saved password. Set it up again."],
  disabled: ["Off", "Too many failed attempts. Sign in here to turn it back on."],
  blocked: ["Not available", "This computer has no TPM, or your organization blocks it."],
};

function unlockCard(state) {
  const u = state.unlock;
  if (state.error || (!state.paired.length && u.state === "missing")) return null;
  const [word, text] = UNLOCK[u.state] || ["", ""];
  let action = null;
  if (u.state === "off" || u.state === "paused") action = button("Set up", "tonal small-button", () => openUnlockSetup());
  if (u.state === "on" || u.state === "phone" || u.state === "disabled") {
    action = button("Turn off", "text danger small-button", () =>
      confirmAction(
        "Turn off Remote Unlock?",
        "Your phone will no longer unlock this computer. You can set it up again any time.",
        "Turn off",
        () => call("unlock_remove"),
      ),
    );
  }
  return card(
    "",
    el(
      "div",
      { class: "row" },
      el("span", { class: "row-icon" }, icon("fingerprint")),
      el(
        "span",
        { class: "row-text" },
        el("span", {}, "Remote Unlock ", el("span", { class: `pill ${u.state}` }, word)),
        el("span", { class: "muted small" }, text),
      ),
      action,
    ),
  );
}

// Whoever sits at the computer sees that it was unlocked remotely (cannot be turned off).
function unlockBanner(state) {
  const last = state.unlock.last;
  if (!last || Date.now() - last.at_ms > 10 * 60 * 1000) return null;
  const at = new Date(last.at_ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  return last.unlocked
    ? card("banner", icon("lock"), el("span", {}, `Unlocked remotely from phone ${last.phone}… at ${at}.`))
    : card("banner error", icon("error"), el("span", {}, `Remote unlock refused at ${at}: ${last.outcome}.`));
}

function settingsCard(state) {
  if (state.error || state.autostart === null) return null;
  const box = el("input", { type: "checkbox", role: "switch", id: "autostart" });
  box.checked = Boolean(state.autostart);
  box.addEventListener("change", async () => {
    await call("set_autostart", { enabled: box.checked });
    toast(box.checked ? "AirGlide starts when you sign in" : "AirGlide won't start on its own");
  });
  return card(
    "",
    el(
      "label",
      { class: "row", for: "autostart" },
      el("span", { class: "row-icon" }, icon("power_settings_new")),
      el(
        "span",
        { class: "row-text" },
        el("span", {}, "Start when I sign in"),
        el("span", { class: "muted small" }, "So your phone can connect any time."),
      ),
      box,
    ),
  );
}

function statusChip(state) {
  if (state.error) return ["Not running", "error"];
  if (state.connected) return ["Connected", "good"];
  if (state.pending.length) return ["Needs your OK", "attention"];
  if (state.address) return [state.paired.length ? "Ready" : "Not paired", ""];
  return ["Starting…", ""];
}

// ---- Dialogs --------------------------------------------------------------------------------

let lastState = null;
let pairingCode = null; // { token, expires } of the code on screen, until it is closed
let pairingTimer = null;
let showCodes = false;
let dismissed = null; // token the user closed: an update still carrying it must not reopen it

function openPairing() {
  showCodes = false;
  call("open_pairing");
}

$("pairing").addEventListener("close", () => {
  clearInterval(pairingTimer);
  pairingTimer = null;
  // Closed by the user: the code stops working at once.
  if (pairingCode) {
    dismissed = pairingCode.token;
    pairingCode = null;
    call("close_pairing");
  }
});
$("pairing-close").addEventListener("click", () => $("pairing").close());
$("pairing-toggle").addEventListener("click", () => {
  showCodes = !showCodes;
  drawPairing(lastState);
});

// "abcdef0123" as "abcd ef01 23", the way the phone shows it while you type.
function groups(hex) {
  return hex.match(/.{1,4}/g).join(" ");
}

function drawPairing(state) {
  const code = state?.pairing;
  if (!code) return;
  if (pairingCode?.token !== code.token) pairingCode = { token: code.token, expires: Date.now() + code.minutes * 60_000 };
  const left = Math.max(0, pairingCode.expires - Date.now());
  const expired = left === 0;
  const clock = `${Math.floor(left / 60_000)}:${String(Math.floor((left % 60_000) / 1000)).padStart(2, "0")}`;
  $("pairing-title").textContent = expired ? "Code expired" : showCodes ? "Connect by hand" : "Scan with your phone";
  $("pairing-toggle").textContent = showCodes ? "Show QR code" : "Can't scan?";
  $("pairing-toggle").hidden = expired;
  let body;
  if (expired) {
    body = [
      el(
        "div",
        { class: "expired" },
        icon("history"),
        el("p", { class: "muted" }, "For safety, a pairing code works for a few minutes only."),
        button("New code", "primary", () => openPairing(), "refresh"),
      ),
    ];
  } else if (showCodes) {
    body = [
      el("p", { class: "muted" }, 'In the app, tap "Connect by hand" and type these:'),
      el(
        "dl",
        { class: "codes" },
        el("dt", {}, "Address"),
        el("dd", { class: "mono" }, code.port === 50707 ? code.host : `${code.host}:${code.port}`),
        el("dt", {}, "Computer key"),
        el("dd", { class: "mono" }, groups(code.key)),
        el("dt", {}, "One-time code"),
        el("dd", { class: "mono" }, groups(code.token)),
      ),
    ];
  } else {
    body = [
      el("p", { class: "muted" }, 'Open AirGlide on your phone and tap "Scan pairing code".'),
      el("img", { class: "qr", alt: "Pairing QR code", src: `data:image/svg+xml;charset=utf-8,${encodeURIComponent(code.qr_svg)}` }),
    ];
  }
  if (!expired) body.push(el("p", { class: "muted small center num" }, `Works on this network for ${clock}`));
  $("pairing-body").replaceChildren(...body);
}

function syncPairing(state) {
  const dialog = $("pairing");
  if (state.pairing && state.pairing.token !== dismissed) {
    drawPairing(state);
    if (!dialog.open) dialog.showModal();
    // The countdown ticks only while the dialog shows.
    pairingTimer ??= setInterval(() => drawPairing(lastState), 1000);
  } else if (!state.pairing && dialog.open) {
    pairingCode = null; // the companion closed it (a phone was allowed): nothing left to cancel
    dialog.close();
  }
}

let answering = null;
$("approval-icon").append(icon("touch_app"));
$("approval-allow").addEventListener("click", () => answer(true));
$("approval-deny").addEventListener("click", () => answer(false));
$("approval").addEventListener("cancel", (event) => event.preventDefault()); // Esc must not decide
function answer(allow) {
  if (!answering) return;
  call("answer", { phone: answering, allow });
  toast(allow ? "Phone allowed. It connects in a moment." : "Phone refused");
  answering = null;
  $("approval").close();
}

function syncApproval(state) {
  const p = state.pending[0];
  if (p && answering !== p.phone) {
    answering = p.phone;
    $("approval-text").textContent = `A phone at ${p.from} (key ${p.short}…) scanned the pairing code and wants to control this computer.`;
    if (!$("approval").open) $("approval").showModal();
  } else if (!p && $("approval").open) {
    answering = null;
    $("approval").close();
  }
}

let unlockBusy = false;
$("unlock-icon").append(icon("fingerprint"));
$("unlock-cancel").addEventListener("click", () => $("unlock-setup").close());
$("unlock-setup").addEventListener("close", () => {
  $("unlock-password").value = "";
  setUnlockBusy(false);
});
$("unlock-form").addEventListener("submit", (event) => {
  event.preventDefault();
  const password = $("unlock-password").value;
  $("unlock-password").value = "";
  if (!password) return;
  $("unlock-error").hidden = true;
  setUnlockBusy(true);
  call("unlock_enroll", { password });
});
function setUnlockBusy(busy) {
  unlockBusy = busy;
  $("unlock-submit").disabled = busy;
  $("unlock-submit").textContent = busy ? "Turning on…" : "Turn on";
}
function openUnlockSetup() {
  $("unlock-error").hidden = true;
  $("unlock-setup").showModal();
  $("unlock-password").focus();
}

function syncUnlock(state, before) {
  const u = state.unlock;
  if (unlockBusy && u.error && u.error !== before?.unlock.error) {
    setUnlockBusy(false);
    $("unlock-error").textContent = u.error;
    $("unlock-error").hidden = false;
  }
  if (unlockBusy && u.state === "phone") {
    $("unlock-setup").close();
    toast("Now confirm on your phone with your fingerprint");
  }
  if (before && before.unlock.state !== "on" && u.state === "on") toast("Remote Unlock is on", "good");
  if (before && before.unlock.state === "on" && u.state === "off") toast("Remote Unlock is off");
}

let confirmed = null;
$("confirm-cancel").addEventListener("click", () => $("confirm").close());
$("confirm-ok").addEventListener("click", () => {
  $("confirm").close();
  confirmed?.();
});
function confirmAction(title, text, ok, action) {
  $("confirm-title").textContent = title;
  $("confirm-text").textContent = text;
  $("confirm-ok").textContent = ok;
  confirmed = action;
  $("confirm").showModal();
}
function confirmForget(p) {
  confirmAction(`Forget phone ${p.short}…?`, "It will need a new pairing code to connect again.", "Forget", async () => {
    await call("forget", { phone: p.key });
    toast("Phone forgotten");
  });
}

$("help-close").addEventListener("click", () => $("help").close());

// ---- Render ---------------------------------------------------------------------------------

function announce(state, before) {
  if (!before) return;
  if (state.connected && !before.connected) toast(`Phone ${state.connected.short}… connected`, "good");
  if (!state.connected && before.connected) toast("Phone disconnected");
  if (state.paired.length > before.paired.length) toast("Phone paired", "good");
  const fresh = state.warnings.length && state.warnings[state.warnings.length - 1];
  if (fresh && fresh !== before.warnings[before.warnings.length - 1]) toast(fresh, "error");
  if (state.permission && state.permission !== before.permission) toast(state.permission, "error");
}

function render(state) {
  const before = lastState;
  lastState = state;
  $("name").textContent = state.name;
  const [word, tone] = statusChip(state);
  $("status").textContent = word;
  $("status").className = `chip ${tone}`;

  $("content").replaceChildren(
    ...[
      state.permission && card("banner error", icon("error"), el("span", {}, state.permission)),
      unlockBanner(state),
      heroCard(state),
      phonesCard(state),
      unlockCard(state),
      settingsCard(state),
    ].filter(Boolean),
  );
  const vpn = state.remote ? ` · VPN ${state.remote}` : "";
  $("footer").textContent = state.address && !state.error ? `Listening on ${state.address}${vpn}` : "";

  syncPairing(state);
  syncApproval(state);
  syncUnlock(state, before);
  announce(state, before);
}

listen("state", (event) => render(event.payload));
invoke("get_state")
  .then(render)
  .catch((e) => {
    $("status").textContent = "Not running";
    $("content").replaceChildren(card("hero error", el("h2", {}, "AirGlide can't start"), el("p", {}, String(e))));
  });
