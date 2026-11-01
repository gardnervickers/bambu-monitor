const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const $ = (id) => document.getElementById(id);

const STATE_LABELS = {
  IDLE: "Idle",
  PREPARE: "Preparing",
  RUNNING: "Printing",
  PAUSE: "Paused",
  FINISH: "Finished",
  FAILED: "Failed",
};
const SPEEDS = { 1: "Silent", 2: "Standard", 3: "Sport", 4: "Ludicrous" };
const ACTIVE = new Set(["RUNNING", "PAUSE", "PREPARE"]);
const STALL_MS = 8000;

const ICONS = {
  ok: '<svg viewBox="0 0 20 20"><path d="M5 10.5l3.2 3.2L15 6.8"/></svg>',
  bad: '<svg viewBox="0 0 20 20"><path d="M6 6l8 8M14 6l-8 8"/></svg>',
  idle: '<svg viewBox="0 0 20 20"><path d="M6 10h8"/></svg>',
  expand: "M3 8V3h5M17 12v5h-5M3 3l5.5 5.5M17 17l-5.5-5.5",
  collapse: "M8.5 3v5.5H3M11.5 17v-5.5H17M8.5 8.5 3 3M11.5 11.5 17 17",
};

let printers = [];
let selected = 0;
// The popover starts hidden; the backend announces when it opens.
let visible = false;
let expanded = false;
// Per printer: { state, message, src, at }. Every camera streams while the
// popover is open, so switching tabs just swaps in the cached latest frame.
const cams = {};
let stopArmed = null;

try {
  selected = Number(localStorage.getItem("selected")) || 0;
} catch {}

function select(id) {
  if (id === selected) return;
  selected = id;
  try {
    localStorage.setItem("selected", String(id));
  } catch {}
  stopArmed = null;
  showFrame();
  render();
}

function cam(id) {
  return (cams[id] ??= { state: "connecting", message: null, src: null, at: 0 });
}

function showFrame() {
  const img = $("frame");
  const { src } = cam(selected);
  if (src) {
    if (img.src !== src) img.src = src;
    img.classList.add("on");
  } else {
    img.classList.remove("on");
  }
}

function syncCamera() {
  invoke("set_streaming", { on: visible && printers.length > 0 });
}

function setExpanded(value) {
  expanded = value;
  document.body.classList.toggle("expanded", expanded);
  $("expand-path").setAttribute("d", expanded ? ICONS.collapse : ICONS.expand);
  $("expand").title = expanded ? "Shrink" : "Enlarge";
  invoke("set_expanded", { expanded });
}

function duration(min) {
  if (min == null) return "—";
  const h = Math.floor(min / 60);
  const m = min % 60;
  return h ? `${h}h ${m}m` : `${m}m`;
}

function finishTime(min) {
  if (min == null || min <= 0) return "—";
  const at = new Date(Date.now() + min * 60000);
  const time = at.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return at.toDateString() === new Date().toDateString()
    ? time
    : `${at.toLocaleDateString([], { weekday: "short" })} ${time}`;
}

function dotClass(p) {
  if (p.connection !== "online") return p.connection === "offline" ? "offline" : "";
  if (p.state === "PAUSE") return "paused";
  if (p.state === "FAILED" || p.print_error) return "error";
  if (ACTIVE.has(p.state)) return "busy";
  return "online";
}

function sentence(s) {
  return s.charAt(0).toUpperCase() + s.slice(1);
}

function el(tag, className, text) {
  const e = document.createElement(tag);
  if (className) e.className = className;
  if (text != null) e.textContent = text;
  return e;
}

function renderTabs() {
  $("tabs").replaceChildren(
    ...printers.map((p) => {
      const b = el("button", "tab");
      b.setAttribute("role", "tab");
      b.setAttribute("aria-selected", String(p.id === selected));
      b.title = p.model.toUpperCase();
      b.append(el("span", `dot ${dotClass(p)}`), el("span", null, p.name));
      if (ACTIVE.has(p.state) && p.percent != null) b.append(el("span", "sub", `${Math.round(p.percent)}%`));
      b.onclick = () => select(p.id);
      return b;
    }),
  );
}

function renderTemps(p) {
  const temps = [...p.nozzles, p.bed, p.chamber].filter(Boolean);
  $("temps").hidden = temps.length === 0;
  $("temps").replaceChildren(
    ...temps.map((t) => {
      const heating = t.target > 0 && Math.abs(t.target - t.current) > 3;
      const box = el("div", `temp${heating ? " heating" : ""}`);
      const v = el("span", "v", `${Math.round(t.current)}°`);
      if (t.target > 0) v.append(el("span", "t", `${heating ? "→" : "/"} ${Math.round(t.target)}°`));
      box.append(el("span", "k", t.label), v);
      return box;
    }),
  );
}

function renderCamera(p) {
  const msg = $("camera-msg");
  const c = cam(selected);
  const live = c.state === "live" && c.at > 0;
  const stalled = live && Date.now() - c.at > STALL_MS;
  $("live").hidden = !live;
  $("live").classList.toggle("stalled", stalled);
  $("live-text").textContent = stalled ? "STALLED" : "LIVE";

  let text = "";
  if (!live) {
    if (p.connection === "offline") text = "Printer offline";
    else if (c.state === "error") text = sentence(c.message || "camera unavailable");
    else text = "Connecting to camera…";
  }
  $("camera-text").textContent = text;
  $("camera-off").toggleAttribute("hidden", live || text.startsWith("Connecting"));
  // While reconnecting, the last frame beats a blank loading screen.
  const connecting = text.startsWith("Connecting");
  msg.hidden = live || (connecting && c.src != null);
  msg.classList.toggle("loading", connecting);

  const active = ACTIVE.has(p.state);
  $("cam-progress-fill").parentElement.hidden = !active;
  $("cam-progress-fill").style.width = `${active ? p.percent ?? 0 : 0}%`;
  $("cam-progress-fill").className = p.state === "PAUSE" ? "paused" : "";
}

function renderJob(p) {
  const online = p.connection === "online";
  const active = online && ACTIVE.has(p.state);
  const stage = $("stage");
  const percent = $("percent");

  $("task").textContent = p.task || (online ? "No print job" : p.name);
  stage.className = "stage";
  percent.replaceChildren();
  $("progress").hidden = !active;

  if (!online) {
    stage.textContent = p.connection === "offline" ? p.connection_error || "Can't reach the printer" : "Connecting…";
    if (p.connection === "offline") stage.classList.add("bad");
    return;
  }
  if (p.print_error) {
    stage.textContent = `Error ${p.print_error.toString(16).toUpperCase()}`;
    stage.classList.add("bad");
  } else if (active) {
    const eta = p.remaining_min > 0 ? `Done at ${finishTime(p.remaining_min)}` : STATE_LABELS[p.state];
    stage.textContent = p.state === "PAUSE" ? p.stage || "Paused" : p.stage || eta;
    if (p.state === "PAUSE") stage.classList.add("warn");
  } else if (p.state === "FINISH") {
    stage.textContent = p.total_layers ? `Finished · ${p.total_layers} layers` : "Finished";
    stage.classList.add("ok");
  } else if (p.state === "FAILED") {
    stage.textContent = p.layer ? `Failed at layer ${p.layer}` : "Failed";
    stage.classList.add("bad");
  } else {
    stage.textContent = p.hms_count ? `${p.hms_count} printer notice${p.hms_count > 1 ? "s" : ""}` : "Ready to print";
  }

  if (active) {
    percent.innerHTML = `${Math.round(p.percent ?? 0)}<small>%</small>`;
    const fill = $("bar-fill");
    fill.style.width = `${p.percent ?? 0}%`;
    fill.className = `bar-fill${p.state === "PAUSE" ? " paused" : ""}`;
    $("layer").textContent = p.total_layers ? `${p.layer ?? 0} / ${p.total_layers}` : "—";
    $("remaining").textContent = duration(p.remaining_min);
    $("speed").textContent = SPEEDS[p.speed_level] || "—";
  } else {
    const kind = p.state === "FINISH" ? "ok" : p.state === "FAILED" || p.print_error ? "bad" : "idle";
    const badge = el("span", `badge ${kind}`);
    badge.innerHTML = ICONS[kind];
    percent.append(badge);
  }
}

function renderControls(p) {
  const online = p.connection === "online";
  const active = online && ACTIVE.has(p.state);
  const light = $("light");
  light.disabled = !online;
  light.classList.toggle("on", p.light === true);
  light.title = p.light ? "Turn chamber light off" : "Turn chamber light on";

  $("controls").hidden = !active;
  $("pause").textContent = p.state === "PAUSE" ? "Resume" : "Pause";
  $("pause").classList.toggle("primary", p.state === "PAUSE");
  const stop = $("stop");
  stop.classList.toggle("confirm", stopArmed === selected);
  stop.textContent = stopArmed === selected ? "Confirm stop" : "Stop";
}

function render() {
  const empty = printers.length === 0;
  $("empty").hidden = !empty;
  $("printer").hidden = empty;
  renderTabs();
  if (empty) return;
  if (!printers[selected]) selected = 0;
  const p = printers[selected];

  const online = p.connection === "online";
  $("state-pill").textContent = online
    ? STATE_LABELS[p.state] || "Connected"
    : p.connection === "offline"
      ? "Offline"
      : "Connecting";

  renderCamera(p);
  renderJob(p);
  renderTemps(p);
  renderControls(p);
}

async function command(action) {
  const notice = $("notice");
  notice.hidden = true;
  try {
    await invoke("printer_command", { id: selected, action });
  } catch (e) {
    notice.textContent = `Couldn't ${action.replace("_", " ")}: ${e}`;
    notice.hidden = false;
  }
}

$("light").onclick = (e) => {
  e.stopPropagation();
  command(printers[selected].light ? "light_off" : "light_on");
};
$("expand").onclick = (e) => {
  e.stopPropagation();
  setExpanded(!expanded);
};
$("camera").ondblclick = () => setExpanded(!expanded);
$("pause").onclick = () => command(printers[selected].state === "PAUSE" ? "resume" : "pause");
$("stop").onclick = () => {
  if (stopArmed === selected) {
    stopArmed = null;
    command("stop");
  } else {
    stopArmed = selected;
    setTimeout(() => {
      stopArmed = null;
      render();
    }, 3000);
  }
  render();
};

const menu = $("menu");
$("menu-button").onclick = (e) => {
  e.stopPropagation();
  menu.hidden = !menu.hidden;
};
document.addEventListener("click", () => (menu.hidden = true));
document.addEventListener("keydown", (e) => {
  if (e.key === "Escape" && expanded) setExpanded(false);
});
document.querySelectorAll("[data-menu]").forEach((b) => {
  b.onclick = () => {
    menu.hidden = true;
    const action = b.dataset.menu;
    if (action === "config") invoke("open_config");
    if (action === "reload") invoke("reload");
    if (action === "quit") invoke("quit");
  };
});

listen("status", ({ payload }) => {
  printers[payload.id] = payload;
  render();
});
listen("camera", ({ payload }) => {
  const c = cam(payload.id);
  c.state = payload.state;
  c.message = payload.message;
  if (payload.state === "error") {
    c.src = null;
    c.at = 0;
  }
  if (payload.id === selected) {
    showFrame();
    render();
  }
});
listen("frame", ({ payload }) => {
  const c = cam(payload.id);
  const wasLive = c.at > 0 && Date.now() - c.at <= STALL_MS;
  c.src = `data:image/jpeg;base64,${payload.jpeg}`;
  c.at = Date.now();
  if (payload.id !== selected) return;
  showFrame();
  if (!wasLive) render();
});
listen("visibility", ({ payload }) => {
  visible = payload;
  if (visible) {
    showFrame();
    render();
    syncCamera();
  } else {
    // Keep the last frames to show while cameras reconnect next time.
    for (const c of Object.values(cams)) {
      c.state = "connecting";
      c.at = 0;
    }
    menu.hidden = true;
  }
});

// Notices stalled frames and keeps the "Done at" clock current.
setInterval(() => visible && printers.length && render(), 2000);

new ResizeObserver(([entry]) => {
  invoke("fit_height", { height: Math.ceil(entry.target.getBoundingClientRect().height) });
}).observe($("app"));

(async () => {
  const state = await invoke("get_state");
  printers = state.printers;
  visible = state.visible;
  if (state.config_error) $("empty-detail").textContent = state.config_error;
  render();
  syncCamera();
})();
