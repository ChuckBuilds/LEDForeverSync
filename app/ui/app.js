// The settings window. Two views: setup (WoW folder -> display -> code) and,
// once paired, the status view. All work happens in the Rust side through
// `invoke` (see src-tauri/src/lib.rs); this file only shows state.
//
// Safety: text that comes from the network (display names, character names,
// error messages) is always set with textContent, never as HTML.
"use strict";
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);
let state = null;
let chosenHost = null;

/** "5 min ago" for a Unix time in seconds. */
function ago(secs) {
  if (!secs) return "";
  const d = Math.max(0, Math.floor(Date.now() / 1000) - secs);
  if (d < 45) return "just now";
  if (d < 3600) return `${Math.round(d / 60)} min ago`;
  if (d < 86400) return `${Math.round(d / 3600)} h ago`;
  return `${Math.round(d / 86400)} days ago`;
}

/** A message at the bottom of the window for six seconds (instead of alert()). */
function toast(msg) {
  const el = $("toast");
  el.textContent = msg; el.hidden = false;
  clearTimeout(toast.timer); toast.timer = setTimeout(() => { el.hidden = true; }, 6000);
}

const STATUS_TEXT = {
  ok: "Synced", error: "Can't reach the display", unpaired: "No longer paired",
  waiting: "Waiting for WoW data", setup: "Not set up",
};

/** Redraw the window from `state` (the View the Rust side returns). */
function render() {
  if (!state) return;
  $("version").textContent = `Version ${state.version}`;
  $("setup").hidden = state.paired;
  $("ready").hidden = !state.paired;
  if (!state.paired) return renderSetup();

  const st = state.status;
  $("dot").className = `dot ${st.state}`;
  $("status-text").textContent = STATUS_TEXT[st.state] || st.state;
  const when = st.state === "ok" ? `Last sent ${ago(st.last_sync)}` : st.message;
  $("status-when").textContent = when || "";
  $("chars").replaceChildren(...(st.characters || []).map((c) => {
    const li = document.createElement("li"); li.textContent = c; return li;
  }));
  $("ready-hint").hidden = state.has_addon_data;
  $("display-name").textContent = `${state.pi_name || "Display"} (${state.pi_host})`;
  $("ready-wow").textContent = state.wow_path || "Not chosen";
  $("autostart").checked = state.autostart;
}

/** The setup view: which steps are done, which are still locked. */
function renderSetup() {
  const wowOk = !!state.wow_path;
  $("wow-path").textContent = wowOk ? state.wow_path : "Couldn't find WoW: Forever on this computer.";
  $("step-wow").classList.toggle("done", wowOk);
  const hint = $("wow-hint");
  hint.hidden = !wowOk || state.has_addon_data;
  hint.textContent = "Found WoW, but no LEDForeverSync data yet. Install the addon with WowUp, " +
    "log in to a character, then log out or type /reload. You can pair now anyway.";
  $("step-display").classList.toggle("locked", !wowOk);
  $("step-code").classList.toggle("locked", !wowOk || !currentHost());
  $("step-display").classList.toggle("done", !!currentHost());
}

/** The display to pair with: a typed address wins over one picked from the list. */
function currentHost() {
  const typed = $("manual-host").value.trim();
  return typed || chosenHost;
}

let lastShown = { host: null, at: 0 };

// Put the pairing card on the panel: automatically when a display is picked,
// and from the button. The panel holds it for about two minutes.
async function showCode(manual) {
  const host = currentHost();
  if (!host) return;
  if (!manual && lastShown.host === host && Date.now() - lastShown.at < 90000) return;
  const hint = $("code-hint");
  try {
    $("show-code").disabled = true;
    await invoke("show_code", { host });
    lastShown = { host, at: Date.now() };
    hint.textContent = "The code is on the panel now.";
    hint.className = "hint good";
  } catch (e) {
    hint.textContent = manual ? String(e) : "Couldn't reach that display yet.";
    hint.className = "hint warn";
  } finally {
    $("show-code").disabled = false;
  }
}

/** Look for displays on the network and list them; a single one is picked automatically. */
async function search() {
  const box = $("displays");
  box.replaceChildren(Object.assign(document.createElement("p"), { className: "empty", textContent: "Searching your network…" }));
  $("search").disabled = true;
  let found = [];
  try { found = await invoke("find_displays"); } catch (e) { console.error(e); }
  $("search").disabled = false;
  if (!found.length) {
    box.replaceChildren(Object.assign(document.createElement("p"), {
      className: "empty",
      textContent: "No display found yet. Check the Transport setting, or type the address shown at the bottom of the pairing card.",
    }));
  } else {
    box.replaceChildren(...found.map((d) => {
      const el = document.createElement("div");
      el.className = "choice";
      el.innerHTML = "<span></span><small></small>";
      el.children[0].textContent = d.name;
      el.children[1].textContent = d.host.replace(/:5771$/, "");
      el.onclick = () => {
        chosenHost = d.host; $("manual-host").value = "";
        box.querySelectorAll(".choice").forEach((c) => c.classList.toggle("selected", c === el));
        renderSetup(); $("code").focus();
        showCode(false);
      };
      return el;
    }));
    if (found.length === 1) box.firstChild.click();
  }
  renderSetup();
}

/** Pair with the typed code; on success the window switches to the status view. */
async function pair() {
  const err = $("pair-error");
  err.hidden = true;
  const code = $("code").value.replace(/\D/g, "");
  if (code.length !== 6) { err.textContent = "The code has six digits."; err.hidden = false; return; }
  $("pair").disabled = true; $("pair").textContent = "Connecting…";
  try {
    state = await invoke("pair", { host: currentHost(), code });
    $("code").value = "";
    render();
  } catch (e) {
    err.textContent = String(e); err.hidden = false;
  } finally {
    $("pair").disabled = false; $("pair").textContent = "Connect";
  }
}

/** Choose the WoW folder with the system folder picker. */
async function pickWow() {
  try {
    const v = await invoke("pick_wow");
    if (v) { state = v; render(); }
  } catch (e) {
    const hint = state.paired ? null : $("wow-hint");
    if (hint) { hint.textContent = String(e); hint.hidden = false; } else toast(String(e));
  }
}

$("wow-pick").onclick = pickWow;
$("ready-wow-pick").onclick = pickWow;
$("search").onclick = search;
let typingTimer = null;
$("manual-host").oninput = () => {
  if ($("manual-host").value.trim()) document.querySelectorAll(".choice").forEach((c) => c.classList.remove("selected"));
  renderSetup();
  clearTimeout(typingTimer);
  typingTimer = setTimeout(() => showCode(false), 1200);  // once they stop typing
};
$("show-code").onclick = () => showCode(true);
$("code").addEventListener("keydown", (e) => { if (e.key === "Enter") pair(); });
$("pair").onclick = pair;
$("sync-now").onclick = async () => {
  $("sync-now").disabled = true;
  try { state = await invoke("sync_now"); render(); } finally { $("sync-now").disabled = false; }
};
let unpairArmed = null;
$("unpair").onclick = async () => {
  const btn = $("unpair");
  if (!unpairArmed) {  // two clicks, no pop-up: "Disconnect" -> "Really disconnect?"
    btn.textContent = "Click again"; btn.classList.add("danger");
    unpairArmed = setTimeout(() => { btn.textContent = "Disconnect"; btn.classList.remove("danger"); unpairArmed = null; }, 4000);
    return;
  }
  clearTimeout(unpairArmed); unpairArmed = null;
  btn.textContent = "Disconnect"; btn.classList.remove("danger");
  state = await invoke("unpair"); render(); search();
};
$("autostart").onchange = async (e) => {
  try { state = await invoke("set_autostart", { on: e.target.checked }); } catch (err) { toast(String(err)); }
  render();
};

listen("status", (ev) => { if (state) { state.status = ev.payload; render(); } });
setInterval(render, 30000);

(async () => {
  state = await invoke("get_state");
  render();
  if (!state.paired) search();
})();
