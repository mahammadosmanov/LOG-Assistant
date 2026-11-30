const getTauri = () => window.__TAURI__ || {};
const invoke = (cmd, args) => {
  const fn = getTauri()?.core?.invoke;
  if (!fn) return Promise.reject(new Error("Tauri core.invoke API kullanılamıyor."));
  return fn(cmd, args);
};
const listen = (event, cb) => {
  const fn = getTauri()?.event?.listen;
  if (!fn) return Promise.resolve(() => {});
  return fn(event, cb);
};

let autoHideTimer = null;
let progressTimer = null;
let lastRenderedToastKey = "";

function playTone(kind) {
  try {
    const AudioCtx = window.AudioContext || window.webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const now = ctx.currentTime;
    const notes = kind === "your_turn" ? [587.33, 783.99, 1046.5] : [523.25, 659.25];
    notes.forEach((f, idx) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = "sine";
      osc.frequency.setValueAtTime(f, now + idx * 0.1);
      gain.gain.setValueAtTime(0.001, now + idx * 0.1);
      gain.gain.exponentialRampToValueAtTime(0.09, now + idx * 0.1 + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.001, now + idx * 0.1 + 0.25);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now + idx * 0.1);
      osc.stop(now + idx * 0.1 + 0.27);
    });
  } catch {
    // Ignore autoplay restrictions
  }
}

function clearTimers() {
  clearTimeout(autoHideTimer);
  clearInterval(progressTimer);
}

function renderToast(payload) {
  if (!payload) return;
  const dedupeKey = `${payload.kind}:${payload.signal_id || ""}:${payload.title}:${payload.body}:${payload.expires_ms || ""}`;
  if (dedupeKey === lastRenderedToastKey) return;
  lastRenderedToastKey = dedupeKey;
  clearTimers();

  if (payload.theme) {
    document.documentElement.setAttribute("data-theme", payload.theme === "light" ? "light" : "dark");
  }

  const dot = document.getElementById("toastDot");
  dot.className = "toast-dot";
  if (payload.kind === "your_turn") dot.classList.add("green");
  else if (payload.kind === "peer_reply") dot.classList.add("amber");

  document.getElementById("toastTitle").textContent = payload.title || "LOG Assistant";
  document.getElementById("toastDesc").textContent = payload.body || "";

  const noteEl = document.getElementById("toastNote");
  if (payload.note) {
    noteEl.textContent = `"${payload.note}"`;
    noteEl.classList.remove("hidden");
  } else {
    noteEl.classList.add("hidden");
  }

  const actionsEl = document.getElementById("toastActions");
  actionsEl.innerHTML = "";

  const addButton = (label, cls, action) => {
    const btn = document.createElement("button");
    btn.className = `btn btn-sm ${cls}`;
    btn.style.flex = "1";
    btn.textContent = label;
    btn.addEventListener("click", () => {
      lastRenderedToastKey = "";
      clearTimers();
      invoke("toast_action", { action, signalId: payload.signal_id || null }).catch(() => {});
    });
    actionsEl.appendChild(btn);
  };

  if (payload.kind === "incoming_request") {
    addButton("Çıkıyorum", "btn-primary", "leaving_now");
    addButton("5 dakika bekle", "btn-secondary", "wait_5");
  } else if (payload.kind === "your_turn") {
    addButton("Excel'i Aç & Gir", "btn-primary", "enter_now");
    addButton("Kapat", "btn-ghost", "dismiss");
  } else {
    addButton("Tamam", "btn-secondary", "dismiss");
  }

  const progress = document.getElementById("toastProgress");
  const bar = document.getElementById("toastProgressBar");
  if (payload.kind === "peer_reply") {
    const totalMs = 7000;
    const start = Date.now();
    progress.classList.remove("hidden");
    bar.style.width = "100%";
    progressTimer = setInterval(() => {
      const pct = Math.max(0, 100 - ((Date.now() - start) / totalMs) * 100);
      bar.style.width = `${pct}%`;
    }, 150);
    autoHideTimer = setTimeout(() => {
      lastRenderedToastKey = "";
      clearTimers();
      invoke("dismiss_toast").catch(() => {});
    }, totalMs);
  } else {
    progress.classList.add("hidden");
  }

  if (payload.play_sound) {
    playTone(payload.kind);
  }
}

document.getElementById("toastCloseBtn").addEventListener("click", () => {
  lastRenderedToastKey = "";
  clearTimers();
  invoke("dismiss_toast").catch(() => {});
});

listen("toast:show", (event) => {
  lastRenderedToastKey = "";
  renderToast(event.payload);
});

listen("theme:changed", (event) => {
  document.documentElement.setAttribute("data-theme", event.payload === "light" ? "light" : "dark");
});

Promise.all([invoke("get_config"), invoke("get_latest_toast")])
  .then(([cfg, latest]) => {
    document.documentElement.setAttribute("data-theme", cfg?.theme === "light" ? "light" : "dark");
    if (latest) renderToast(latest);
  })
  .catch(() => {});
