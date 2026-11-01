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
const ACTIVE = new Set(["RUNNING", "PAUSE", "PREPARE"]);

let printers = [];
let selected = 0;
// The popover starts hidden; the backend announces when it opens.
let visible = false;
let camera = { id: null, state: "connecting", message: null };
let stopArmed = null;

try {
  selected = Number(localStorage.getItem("selected")) || 0;
} catch {}

function select(id) {
  selected = id;
  try {
    localStorage.setItem("selected", String(id));
  } catch {}
  $("frame").classList.remove("on");
  camera = { id, state: "connecting", message: null };
  syncCamera();
  render();
}

function syncCamera() {
  invoke("set_camera", { id: visible && printers.length ? selected : null });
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

function renderTabs() {
  const tabs = $("tabs");
  tabs.replaceChildren(
    ...printers.map((p) => {
      const b = document.createElement("button");
      b.className = "tab";
      b.setAttribute("role", "tab");
      b.setAttribute("aria-selected", String(p.id === selected));
      const dot = document.createElement("span");
      dot.className = `dot ${dotClass(p)}`;
      const name = document.createElement("span");
      name.textContent = p.name;
      b.append(dot, name);
      if (ACTIVE.has(p.state) && p.percent != null) {
        const sub = document.createElement("span");
        sub.className = "sub";
        sub.textContent = `${Math.round(p.percent)}%`;
        b.append(sub);
      }
      b.onclick = () => select(p.id);
      return b;
    }),
  );
}

function renderTemps(p) {
  const temps = [...p.nozzles, p.bed, p.chamber].filter(Boolean);
  $("temps").replaceChildren(
    ...temps.map((t) => {
      const el = document.createElement("div");
      const heating = t.target > 0 && Math.abs(t.target - t.current) > 3;
      el.className = `temp${heating ? " heating" : ""}`;
      const k = document.createElement("span");
      k.className = "k";
      k.textContent = t.label;
      const v = document.createElement("span");
      v.className = "v";
      v.textContent = `${Math.round(t.current)}°`;
      el.append(k, v);
      if (t.target > 0) {
        const tgt = document.createElement("span");
        tgt.className = "t";
        tgt.textContent = `/ ${Math.round(t.target)}°`;
        el.append(tgt);
      }
      return el;
    }),
  );
}

function renderCamera(p) {
  const msg = $("camera-msg");
  const live = camera.id === selected && camera.state === "live";
  $("live").hidden = !live;
  if (live) {
    msg.textContent = "";
  } else if (camera.id === selected && camera.state === "error") {
    msg.textContent = `Camera unavailable: ${camera.message || "unknown error"}`;
  } else if (p.connection === "offline") {
    msg.textContent = "Printer offline";
  } else {
    msg.textContent = "Connecting to camera…";
  }
}

function render() {
  const empty = printers.length === 0;
  $("empty").hidden = !empty;
  $("printer").hidden = empty;
  renderTabs();
  if (empty) return;
  if (!printers[selected]) selected = 0;
  const p = printers[selected];

  const active = ACTIVE.has(p.state);
  const label =
    p.connection === "online"
      ? STATE_LABELS[p.state] || (p.state ? p.state.toLowerCase() : "Connected")
      : p.connection === "offline"
        ? "Offline"
        : "Connecting";
  $("state-pill").textContent = label;

  $("task").textContent = p.task || (p.connection === "online" ? "No print job" : p.name);
  $("stage").textContent =
    p.connection === "offline"
      ? p.connection_error || ""
      : p.print_error
        ? `Error ${p.print_error.toString(16).toUpperCase()}`
        : active && p.stage
          ? p.stage
          : p.hms_count
            ? `${p.hms_count} printer notice${p.hms_count > 1 ? "s" : ""}`
            : "";

  const pct = p.percent ?? 0;
  const showPct = active || p.state === "FINISH" || p.state === "FAILED";
  $("percent").innerHTML = showPct ? `${Math.round(pct)}<small>%</small>` : "";
  const fill = $("bar-fill");
  fill.style.width = `${showPct ? pct : 0}%`;
  fill.className = `bar-fill${p.state === "PAUSE" ? " paused" : ""}${p.state === "FAILED" ? " failed" : ""}`;

  $("layer").textContent = p.total_layers ? `${p.layer ?? 0} / ${p.total_layers}` : "—";
  $("remaining").textContent = active ? duration(p.remaining_min) : "—";
  $("eta").textContent = active && p.state !== "PAUSE" ? finishTime(p.remaining_min) : "—";

  renderTemps(p);
  renderCamera(p);

  const online = p.connection === "online";
  const light = $("light");
  light.disabled = !online;
  light.classList.toggle("on", p.light === true);
  const pause = $("pause");
  pause.disabled = !online || !active;
  pause.textContent = p.state === "PAUSE" ? "Resume" : "Pause";
  const stop = $("stop");
  stop.disabled = !online || !active;
  stop.classList.toggle("confirm", stopArmed === selected);
  stop.textContent = stopArmed === selected ? "Confirm stop" : "Stop";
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

$("light").onclick = () => {
  const p = printers[selected];
  command(p.light ? "light_off" : "light_on");
};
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
  camera = payload;
  if (payload.id === selected && payload.state !== "live") $("frame").classList.remove("on");
  render();
});
listen("frame", ({ payload }) => {
  if (payload.id !== selected) return;
  const img = $("frame");
  img.src = `data:image/jpeg;base64,${payload.jpeg}`;
  img.classList.add("on");
});
listen("visibility", ({ payload }) => {
  visible = payload;
  if (visible) {
    render();
    syncCamera();
  } else {
    $("frame").classList.remove("on");
  }
});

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
