window.addEventListener("error", (e) => {
  try {
    window.__TAURI__?.core?.invoke("report_ui_status", { msg: `ERR: ${e.message} @ ${e.filename}:${e.lineno}` });
  } catch {}
});
window.addEventListener("unhandledrejection", (e) => {
  try {
    window.__TAURI__?.core?.invoke("report_ui_status", { msg: `REJ: ${String(e.reason)}` });
  } catch {}
});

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
const openDialog = (opts) => {
  const fn = getTauri()?.dialog?.open;
  if (!fn) return Promise.reject(new Error("Tauri dialog.open API kullanılamıyor."));
  return fn(opts);
};

const state = {
  config: null,
  snapshot: null,
  showingSettings: false,
  activityOpen: false,
  feedbackTimer: null,
  requestNoteDraft: "",
  lastStructureKey: "",
  update: null,
  updateConfirm: false,
};

const el = (id) => document.getElementById(id);

function escapeHtml(text) {
  if (!text) return "";
  return String(text)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function initials(name) {
  const parts = String(name || "?").trim().split(/\s+/);
  if (parts.length === 1) return parts[0].slice(0, 2).toUpperCase();
  return (parts[0][0] + parts[parts.length - 1][0]).toUpperCase();
}

function formatClock(ms) {
  if (!ms) return "--:--";
  const d = new Date(ms);
  return d.toLocaleTimeString("tr-TR", { hour: "2-digit", minute: "2-digit" });
}

function formatDurationHMS(diffMs) {
  const totalSec = Math.max(0, Math.floor(diffMs / 1000));
  const h = Math.floor(totalSec / 3600);
  const m = Math.floor((totalSec % 3600) / 60);
  const s = totalSec % 60;
  const pad = (n) => String(n).padStart(2, "0");
  return `${pad(h)}:${pad(m)}:${pad(s)}`;
}

function formatDurationShort(diffMs) {
  const totalSec = Math.max(0, Math.floor(diffMs / 1000));
  const mins = Math.floor(totalSec / 60);
  if (mins < 1) return `${totalSec} sn`;
  if (mins < 60) return `${mins} dakika`;
  const h = Math.floor(mins / 60);
  const rem = mins % 60;
  return `${h} sa ${rem} dk`;
}

function showFeedback(message, isError = false) {
  const box = el("inlineFeedback");
  box.textContent = message;
  box.classList.remove("hidden", "error");
  if (isError) box.classList.add("error");
  clearTimeout(state.feedbackTimer);
  state.feedbackTimer = setTimeout(() => {
    box.classList.add("hidden");
  }, 3400);
}

function playGentleChime(kind = "soft") {
  if (!state.config?.sound_enabled) return;
  try {
    const AudioCtx = window.AudioContext || window.webkitAudioContext;
    if (!AudioCtx) return;
    const ctx = new AudioCtx();
    const now = ctx.currentTime;
    const freqs = kind === "ready" ? [587.33, 880] : [523.25, 659.25];
    freqs.forEach((f, idx) => {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = "sine";
      osc.frequency.setValueAtTime(f, now + idx * 0.11);
      gain.gain.setValueAtTime(0.001, now + idx * 0.11);
      gain.gain.exponentialRampToValueAtTime(0.08, now + idx * 0.11 + 0.02);
      gain.gain.exponentialRampToValueAtTime(0.001, now + idx * 0.11 + 0.25);
      osc.connect(gain);
      gain.connect(ctx.destination);
      osc.start(now + idx * 0.11);
      osc.stop(now + idx * 0.11 + 0.27);
    });
  } catch {
    // Ignore audio context autoplay errors
  }
}

function applyTheme(theme) {
  const resolved = theme === "light" ? "light" : "dark";
  document.documentElement.setAttribute("data-theme", resolved);
}

function renderTopBar(snap, cfg) {
  const dot = el("brandDot");
  dot.classList.remove("state-self", "state-peer", "state-alert", "state-offline");
  if (!snap || !snap.configured || !snap.folder_reachable) {
    dot.classList.add("state-offline");
  } else if (snap.tray_status === "action_needed") {
    dot.classList.add("state-alert");
  } else if (snap.tray_status === "self_in_log") {
    dot.classList.add("state-self");
  } else if (snap.tray_status === "peer_in_log") {
    dot.classList.add("state-peer");
  }

  el("headerFileChip").textContent = snap?.configured ? snap.excel_filename : "Kurulum bekleniyor";
  el("demoBadge").classList.toggle("hidden", !snap?.simulation_active);
  el("pinBtn").classList.toggle("active", Boolean(cfg?.pinned));
  el("soundBtn").classList.toggle("active", Boolean(cfg?.sound_enabled));
  el("settingsBtn").classList.toggle("active", Boolean(state.showingSettings && snap?.configured));
}

function renderBanners(snap) {
  const slot = el("bannerSlot");
  const blocks = [];

  if (state.update) {
    blocks.push(`
      <div class="banner banner-update" role="status">
        <div class="banner-head">
          <div class="banner-title">Yeni sürüm hazır: v${escapeHtml(state.update.version)}</div>
        </div>
        <div class="banner-desc">Ayarlar &rsaquo; Uygulama güncellemesi bölümünden kurabilirsiniz.</div>
        <div class="banner-actions">
          <button class="btn btn-secondary btn-sm" data-action="open-settings">Ayarlara git</button>
        </div>
      </div>
    `);
  }

  if (snap.configured && !snap.folder_reachable) {
    blocks.push(`
      <div class="banner banner-urgent">
        <div class="banner-head">
          <div class="banner-title">Ortak klasöre erişilemiyor</div>
        </div>
        <div class="banner-desc">${escapeHtml(snap.folder_error || "Ağ bağlantınızı veya klasör yolunu kontrol edin.")}</div>
        <div class="banner-actions">
          <button class="btn btn-secondary btn-sm" data-action="open-settings">Klasörü Kontrol Et</button>
        </div>
      </div>
    `);
  }

  if (snap.incoming_request) {
    const r = snap.incoming_request;
    blocks.push(`
      <div class="banner banner-urgent">
        <div class="banner-head">
          <div class="banner-title">LOG'a giriş isteği</div>
          <span class="muted">${formatClock(r.created_ms)}</span>
        </div>
        <div class="banner-desc"><strong>${escapeHtml(r.sender_name)}</strong> LOG'a girmek istiyor.</div>
        ${r.note ? `<div class="banner-note">"${escapeHtml(r.note)}"</div>` : ""}
        <div class="banner-actions">
          <button class="btn btn-primary btn-sm" data-action="leaving-now" data-signal="${escapeHtml(r.signal_id)}">Çıkıyorum</button>
          <button class="btn btn-amber btn-sm" data-action="eta-5" data-signal="${escapeHtml(r.signal_id)}">5 dk bekle</button>
          <button class="btn btn-secondary btn-sm" data-action="eta-15" data-signal="${escapeHtml(r.signal_id)}">15 dk bekle</button>
        </div>
      </div>
    `);
  }

  if (snap.priority_handoff && snap.priority_handoff.reserved_for_id === snap.self_user.user_id) {
    const remMs = Math.max(0, snap.priority_handoff.expires_ms - Date.now());
    const remSec = Math.ceil(remMs / 1000);
    const pct = Math.max(0, Math.min(100, (remMs / 45000) * 100));
    blocks.push(`
      <div class="banner banner-priority">
        <div class="banner-head">
          <div class="banner-title">Sıra Sizde · LOG Müsait</div>
          <span class="status-badge badge-emerald" id="priorityHandoffRem">${remSec} sn</span>
        </div>
        <div class="banner-desc"><strong>${escapeHtml(snap.priority_handoff.released_by_name)}</strong> LOG'dan çıktı. Sıra kısa süreliğine sizin için ayrıldı.</div>
        <div class="progress-track"><div class="progress-fill emerald" id="priorityHandoffBar" style="width:${pct}%"></div></div>
        <div class="banner-actions">
          <button class="btn btn-primary btn-sm" data-action="enter-auto">Hemen Gir & Excel'i Aç</button>
        </div>
      </div>
    `);
  }

  if (snap.ghost_lock_warning) {
    blocks.push(`
      <div class="banner banner-warn">
        <div class="banner-title">Excel Kilit Uyarısı</div>
        <div class="banner-desc">${escapeHtml(snap.ghost_lock_warning)}</div>
      </div>
    `);
  }

  slot.innerHTML = blocks.join("");
}

function setUpdateStatus(message, tone = "") {
  const box = el("updateStatus");
  box.textContent = message;
  box.className = `update-status ${tone}`.trim();
  box.classList.toggle("hidden", !message);
}

function showUpdate(info) {
  state.update = info;
  state.updateConfirm = false;
  const notes = el("updateNotes");
  notes.textContent = info.notes || "";
  notes.classList.toggle("hidden", !info.notes);
  const btn = el("installUpdateBtn");
  btn.textContent = "Güncelle ve yeniden başlat";
  btn.disabled = false;
  btn.classList.remove("hidden");
  setUpdateStatus(`Yeni sürüm hazır: v${info.version} (mevcut v${info.current_version}).`, "ok");
  if (state.snapshot) renderBanners(state.snapshot);
}

async function checkForUpdates() {
  const btn = el("checkUpdateBtn");
  btn.disabled = true;
  setUpdateStatus("Güncellemeler denetleniyor…");
  try {
    const info = await invoke("check_update");
    if (info) {
      showUpdate(info);
    } else {
      state.update = null;
      el("installUpdateBtn").classList.add("hidden");
      el("updateNotes").classList.add("hidden");
      setUpdateStatus("Uygulama güncel.", "ok");
      if (state.snapshot) renderBanners(state.snapshot);
    }
  } catch (err) {
    setUpdateStatus(String(err), "error");
  } finally {
    btn.disabled = false;
  }
}

// Two clicks: the first arms the install, the second confirms it. Nothing installs
// without an explicit click, and the signature is verified by the updater plugin.
async function installUpdate() {
  const btn = el("installUpdateBtn");
  if (!state.updateConfirm) {
    state.updateConfirm = true;
    btn.textContent = "Onaylamak için tekrar tıklayın";
    setUpdateStatus("Güncelleme indirilip imzası doğrulanacak; uygulama yeniden başlayacak.");
    return;
  }
  btn.disabled = true;
  setUpdateStatus("İndiriliyor ve doğrulanıyor…");
  try {
    await invoke("install_update");
  } catch (err) {
    btn.disabled = false;
    state.updateConfirm = false;
    btn.textContent = "Güncelle ve yeniden başlat";
    setUpdateStatus(String(err), "error");
  }
}

function renderHero(snap, cfg) {
  const card = el("heroCard");
  card.className = "hero-card";

  if (!snap.folder_reachable) {
    card.classList.add("tone-offline");
    card.innerHTML = `
      <div class="hero-top">
        <span class="status-badge badge-rose"><span class="dot"></span> Bağlantı Yok</span>
      </div>
      <div class="hero-headline">Ortak klasör bekleniyor</div>
      <div class="hero-sub">VPN veya uzak ağ klasörü bağlandığında durum otomatik olarak güncellenecektir.</div>
    `;
    return;
  }

  const now = Date.now();
  const isSelfIn = snap.self_user.status !== "idle";
  const peerHolding = snap.lock_holder_id && snap.lock_holder_id !== snap.self_user.user_id;

  // Case 1: Self is inside LOG
  if (isSelfIn) {
    card.classList.add("tone-self");
    const elapsed = snap.self_user.entered_at_ms ? now - snap.self_user.entered_at_ms : 0;
    const since = formatClock(snap.self_user.entered_at_ms);
    const autoBadge = snap.self_user.auto_detected
      ? `<span class="status-badge badge-muted">Otomatik algılandı</span>`
      : "";
    const leavingBadge = snap.self_user.status === "leaving"
      ? `<span class="status-badge badge-emerald">Çıkış bildirildi</span>`
      : "";

    let etaHint = "";
    if (snap.self_user.eta_until_ms && snap.self_user.eta_until_ms > now) {
      const rem = formatDurationHMS(snap.self_user.eta_until_ms - now);
      etaHint = `
        <div class="eta-box">
          <div class="eta-row">
            <span>Verdiğiniz bekleme süresi</span>
            <span id="selfEtaCountdown">${rem}</span>
          </div>
        </div>
      `;
    }

    card.innerHTML = `
      <div class="hero-top">
        <span class="status-badge badge-blue"><span class="dot"></span> LOG'dasınız</span>
        <div style="display:flex;gap:5px">${autoBadge}${leavingBadge}</div>
      </div>
      <div class="hero-timer" id="liveTimer">${formatDurationHMS(elapsed)}</div>
      <div class="hero-sub">${since}'den beri LOG'dasınız · Excel'i kapattığınızda otomatik çıkış yapılır.</div>
      ${etaHint}
      <div class="hero-actions">
        <button class="btn btn-blue btn-block" data-action="leave-log">LOG'dan Çıktım</button>
        <button class="btn btn-ghost btn-sm btn-block" data-action="open-excel-only">Excel Penceresini Aç / Odakla</button>
      </div>
    `;
    return;
  }

  // Case 2: Colleague holds LOG
  if (peerHolding) {
    card.classList.add("tone-peer");
    const holder = snap.lock_holder_name || "İş arkadaşınız";
    const elapsed = snap.lock_acquired_ms ? now - snap.lock_acquired_ms : 0;
    const since = formatClock(snap.lock_acquired_ms);
    const out = snap.outgoing_request;

    let etaSection = "";
    if (out?.eta_until_ms && out.eta_until_ms > now) {
      const rem = out.eta_until_ms - now;
      const totalApprox = out.eta_note?.includes("15") ? 15 * 60_000 : 5 * 60_000;
      const pct = Math.max(5, Math.min(100, (rem / totalApprox) * 100));
      etaSection = `
        <div class="eta-box">
          <div class="eta-row">
            <span>${escapeHtml(out.eta_note || "Kısa süre içinde çıkacak")}</span>
            <span id="peerEtaCountdown">${formatDurationHMS(rem)}</span>
          </div>
          <div class="progress-track"><div class="progress-fill" id="peerEtaBar" style="width:${pct}%"></div></div>
        </div>
      `;
    } else if (out?.peer_reply_kind === "leaving_now") {
      etaSection = `
        <div class="eta-box">
          <div class="eta-row">
            <span>${escapeHtml(holder)} şimdi çıkıyor...</span>
            <span>Hazırlanıyor</span>
          </div>
        </div>
      `;
    }

    let actionArea = "";
    if (out) {
      actionArea = `
        <div class="hero-actions">
          <button class="btn btn-secondary btn-block" data-action="cancel-request">Sıradasınız · İsteği İptal Et</button>
        </div>
      `;
    } else {
      actionArea = `
        <div class="hero-actions">
          <input type="text" class="input" id="requestNoteInput" placeholder="İsteğe bağlı kısa not (örn: Acil kontrol)" maxlength="80" value="${escapeHtml(state.requestNoteDraft)}" />
          <button class="btn btn-amber btn-block" data-action="send-request">LOG'a Girmek İstiyorum</button>
        </div>
      `;
    }

    // A stale lock belongs to someone who is offline: entering is not possible until it is reset.
    const stale = Boolean(snap.lock_holder_stale);
    const staleBtn = stale
      ? `<button class="btn btn-danger btn-block" data-action="force-release">Kilidi Sıfırla</button>`
      : "";
    const staleHint = stale
      ? `<div class="hero-sub">${escapeHtml(holder)} çevrimdışı görünüyor. Kilidi yalnızca bağlantının koptuğundan emin olduğunuzda sıfırlayın.</div>`
      : "";

    card.innerHTML = `
      <div class="hero-top">
        <span class="status-badge ${stale ? "badge-rose" : "badge-amber"}"><span class="dot"></span> ${stale ? "Bağlantı koptu" : `${escapeHtml(holder)} LOG'da`}</span>
      </div>
      <div class="hero-timer" id="liveTimer">${formatDurationHMS(elapsed)}</div>
      <div class="hero-sub" id="heroSub">${since}'den beri LOG'da (${formatDurationShort(elapsed)})</div>
      ${stale ? staleHint : etaSection}
      ${stale ? "" : actionArea}
      ${staleBtn}
    `;
    return;
  }

  // Case 3: LOG is Free!
  card.classList.add("tone-available");
  const primaryLabel = cfg?.auto_open_excel ? "LOG'a Gir & Excel'i Aç" : "LOG'a Giriyorum";
  card.innerHTML = `
    <div class="hero-top">
      <span class="status-badge badge-emerald"><span class="dot"></span> LOG Müsait</span>
      ${snap.excel_exists ? `<span class="status-badge badge-muted">Dosya hazır</span>` : `<span class="status-badge badge-rose">Dosya bulunamadı</span>`}
    </div>
    <div class="hero-headline">Dosya şu an kullanıma açık</div>
    <div class="hero-sub">LOG'a girdiğinizde iş arkadaşınız anında bilgilendirilir ve çakışma önlenir.</div>
    <div class="hero-actions">
      <button class="btn btn-primary btn-block" data-action="enter-auto">${primaryLabel}</button>
      ${cfg?.auto_open_excel ? `<button class="btn btn-ghost btn-sm btn-block" data-action="enter-only">Sadece LOG'u Kilitle (Excel'i açma)</button>` : ""}
    </div>
  `;
}

function renderPeers(snap) {
  const grid = el("peerGrid");
  const health = el("syncHealthPill");
  health.textContent = snap.folder_reachable ? "Canlı Senkron" : "Bağlantı Yok";
  health.classList.toggle("offline", !snap.folder_reachable);

  const now = Date.now();
  const self = snap.self_user;
  const selfStateText =
    self.status === "idle"
      ? "LOG dışında"
      : self.status === "leaving"
      ? "Çıkış yapıyor..."
      : `LOG'da · ${formatDurationShort(now - (self.entered_at_ms || now))}`;

  let peerHtml = "";
  if (snap.colleague) {
    const c = snap.colleague;
    let cText = "LOG dışında";
    if (!c.online) {
      cText = `Çevrimdışı (${formatDurationShort(now - c.heartbeat_ms)} önce)`;
    } else if (c.status !== "idle") {
      cText = `LOG'da · ${formatDurationShort(now - (c.entered_at_ms || now))}`;
    }
    peerHtml = `
      <div class="peer-card">
        <div class="peer-head">
          <div class="avatar peer">${escapeHtml(initials(c.display_name))}</div>
          <div class="peer-name-wrap">
            <span class="peer-role">İş arkadaşınız</span>
            <span class="peer-name">${escapeHtml(c.display_name)}</span>
          </div>
        </div>
        <div class="peer-state">${escapeHtml(cText)}</div>
      </div>
    `;
  } else {
    peerHtml = `
      <div class="peer-card">
        <div class="peer-head">
          <div class="avatar">?</div>
          <div class="peer-name-wrap">
            <span class="peer-role">İş arkadaşınız</span>
            <span class="peer-name">Henüz bağlanmadı</span>
          </div>
        </div>
        <div class="peer-state">Aynı dosyayı seçmesi bekleniyor</div>
      </div>
    `;
  }

  grid.innerHTML = `
    <div class="peer-card">
      <div class="peer-head">
        <div class="avatar self">${escapeHtml(initials(self.display_name))}</div>
        <div class="peer-name-wrap">
          <span class="peer-role">Siz</span>
          <span class="peer-name">${escapeHtml(self.display_name)}</span>
        </div>
      </div>
      <div class="peer-state">${escapeHtml(selfStateText)}</div>
    </div>
    ${peerHtml}
  `;
}

function formatActivityText(ev) {
  const who = escapeHtml(ev.actor_name);
  switch (ev.kind) {
    case "entered":
      return `<strong>${who}</strong> LOG'a girdi`;
    case "auto_entered":
      return `<strong>${who}</strong> Excel'i açtı (otomatik)`;
    case "exited":
      return `<strong>${who}</strong> LOG'dan çıktı`;
    case "auto_exited":
      return `<strong>${who}</strong> Excel'i kapattı (otomatik)`;
    case "requested":
      return `<strong>${who}</strong> giriş isteği gönderdi${ev.detail ? `: "${escapeHtml(ev.detail)}"` : ""}`;
    case "eta_set":
      return `<strong>${who}</strong> ${escapeHtml(ev.detail || "bekleme süresi verdi")}`;
    case "leaving":
      return `<strong>${who}</strong> birazdan çıkacağını bildirdi`;
    case "force_released":
      return `<strong>${who}</strong> kopan kilidi temizledi`;
    default:
      return `<strong>${who}</strong> ${escapeHtml(ev.kind)}`;
  }
}

function renderActivity(snap) {
  const feed = snap.activity_feed || [];
  el("activityCount").textContent = `${feed.length} kayıt`;
  const list = el("activityList");
  if (feed.length === 0) {
    list.innerHTML = `<div class="muted">Henüz hareket kaydı yok.</div>`;
    return;
  }
  list.innerHTML = feed
    .map(
      (ev) => `
      <div class="activity-item">
        <span>${formatActivityText(ev)}</span>
        <span class="activity-time">${formatClock(ev.timestamp_ms)}</span>
      </div>
    `
    )
    .join("");
}

function computeStructureKey(snap, cfg) {
  return JSON.stringify({
    c: snap.configured,
    r: snap.folder_reachable,
    e: snap.excel_exists,
    ss: snap.self_user.status,
    sa: snap.self_user.auto_detected,
    se: snap.self_user.eta_until_ms,
    lh: snap.lock_holder_id,
    ls: snap.lock_holder_stale,
    ir: snap.incoming_request?.signal_id || null,
    or: snap.outgoing_request?.signal_id || null,
    ork: snap.outgoing_request?.peer_reply_kind || null,
    ore: snap.outgoing_request?.eta_until_ms || null,
    ph: snap.priority_handoff?.expires_ms || null,
    gw: snap.ghost_lock_warning || null,
    co: snap.colleague?.online ?? null,
    cs: snap.colleague?.status ?? null,
    ao: cfg?.auto_open_excel,
    ac: snap.activity_feed?.[0]?.id || null,
    sim: snap.simulation_active,
  });
}

function updateLiveClocksOnly(snap) {
  const now = Date.now();
  const timerEl = el("liveTimer");
  if (timerEl) {
    const startMs =
      snap.self_user.status !== "idle"
        ? snap.self_user.entered_at_ms
        : snap.lock_acquired_ms;
    if (startMs) {
      timerEl.textContent = formatDurationHMS(now - startMs);
      const subEl = el("heroSub");
      if (subEl && snap.lock_holder_id && snap.lock_holder_id !== snap.self_user.user_id) {
        subEl.textContent = `${formatClock(startMs)}'den beri LOG'da (${formatDurationShort(now - startMs)})`;
      }
    }
  }
  renderPeers(snap);
  const selfEta = el("selfEtaCountdown");
  if (selfEta && snap.self_user.eta_until_ms) {
    selfEta.textContent = formatDurationHMS(snap.self_user.eta_until_ms - now);
  }
  const peerEta = el("peerEtaCountdown");
  const peerBar = el("peerEtaBar");
  if (peerEta && snap.outgoing_request?.eta_until_ms) {
    const rem = Math.max(0, snap.outgoing_request.eta_until_ms - now);
    peerEta.textContent = formatDurationHMS(rem);
    if (peerBar) {
      const totalApprox = snap.outgoing_request.eta_note?.includes("15") ? 15 * 60_000 : 5 * 60_000;
      peerBar.style.width = `${Math.max(5, Math.min(100, (rem / totalApprox) * 100))}%`;
    }
  }
  if (snap.priority_handoff && snap.priority_handoff.reserved_for_id === snap.self_user.user_id) {
    const remMs = Math.max(0, snap.priority_handoff.expires_ms - now);
    const remEl = el("priorityHandoffRem");
    const barEl = el("priorityHandoffBar");
    if (remEl) remEl.textContent = `${Math.ceil(remMs / 1000)} sn`;
    if (barEl) barEl.style.width = `${Math.max(0, Math.min(100, (remMs / 45000) * 100))}%`;
  }
}

function render(snap, forceRebuild = false) {
  state.snapshot = snap;
  const cfg = state.config;
  renderTopBar(snap, cfg);

  const mustConfigure = !snap.configured;
  const showSettings = mustConfigure || state.showingSettings;

  el("dashboardView").classList.toggle("hidden", showSettings);
  el("settingsView").classList.toggle("hidden", !showSettings);
  el("backToDashBtn").classList.toggle("hidden", mustConfigure);
  el("settingsTitle").textContent = mustConfigure ? "Hızlı Kurulum" : "Ayarlar";
  el("settingsSub").textContent = mustConfigure
    ? "Başlamak için adınızı yazın ve ortak Excel dosyasını seçin."
    : "Ortak Excel dosyanızı ve çalışma tercihlerinizi yönetin.";

  if (!showSettings) {
    const key = computeStructureKey(snap, cfg);
    if (forceRebuild || key !== state.lastStructureKey) {
      state.lastStructureKey = key;
      renderBanners(snap);
      renderHero(snap, cfg);
      renderPeers(snap);
      renderActivity(snap);
    } else {
      updateLiveClocksOnly(snap);
    }
  }
}

function populateSettingsForm(cfg, autostart) {
  el("inputName").value = cfg.display_name || "";
  el("inputExcelPath").value = cfg.excel_path || "";
  el("inputCustomSyncDir").value = cfg.custom_sync_dir || "";
  el("chkAutoDetect").checked = Boolean(cfg.auto_detect_excel);
  el("chkAutoOpen").checked = Boolean(cfg.auto_open_excel);
  el("chkToast").checked = Boolean(cfg.toast_enabled);
  el("chkSound").checked = Boolean(cfg.sound_enabled);
  el("chkAutostart").checked = Boolean(autostart);
  el("chkSimMode").checked = Boolean(state.snapshot?.simulation_active);
  el("simActionGrid").classList.toggle("hidden", !state.snapshot?.simulation_active);
  updateSyncDirPreview();
}

function updateSyncDirPreview() {
  const custom = el("inputCustomSyncDir").value.trim();
  const excel = el("inputExcelPath").value.trim();
  if (custom) {
    el("syncDirPreview").textContent = `Koordinasyon klasörü: ${custom}`;
  } else if (excel) {
    const sep = excel.includes("\\") ? "\\" : "/";
    const idx = excel.lastIndexOf(sep);
    const parent = idx > 0 ? excel.slice(0, idx) : ".";
    el("syncDirPreview").textContent = `Koordinasyon klasörü: ${parent}${sep}.log-assistant`;
  } else {
    el("syncDirPreview").textContent =
      "Koordinasyon verileri Excel ile aynı klasörde gizli .log-assistant içinde tutulur.";
  }
}

async function handleAction(action, dataset = {}) {
  try {
    let snap = null;
    switch (action) {
      case "enter-auto":
        snap = await invoke("enter_log", { openExcel: Boolean(state.config?.auto_open_excel) });
        playGentleChime("ready");
        break;
      case "enter-only":
        snap = await invoke("enter_log", { openExcel: false });
        break;
      case "open-excel-only":
        await invoke("open_excel_only");
        return;
      case "leave-log":
        snap = await invoke("leave_log");
        break;
      case "force-release":
        snap = await invoke("force_release_stale_lock");
        showFeedback("Kopan kilit temizlendi.");
        break;
      case "send-request": {
        const note = (el("requestNoteInput")?.value || state.requestNoteDraft || "").trim() || null;
        state.requestNoteDraft = "";
        snap = await invoke("send_entry_request", { note });
        showFeedback("Giriş isteği iş arkadaşınıza iletildi.");
        break;
      }
      case "cancel-request":
        snap = await invoke("cancel_entry_request");
        showFeedback("Giriş isteği iptal edildi.");
        break;
      case "leaving-now":
        snap = await invoke("mark_leaving_now", { signalId: dataset.signal || null });
        showFeedback("Çıkış bilginiz iletildi. Excel'i kapatabilirsiniz.");
        break;
      case "eta-5":
        snap = await invoke("respond_eta", { minutes: 5, signalId: dataset.signal || null });
        showFeedback("5 dakika bekleme süresi bildirildi.");
        break;
      case "eta-15":
        snap = await invoke("respond_eta", { minutes: 15, signalId: dataset.signal || null });
        showFeedback("15 dakika bekleme süresi bildirildi.");
        break;
      case "open-settings":
        state.showingSettings = true;
        populateSettingsForm(state.config, await invoke("get_autostart_enabled"));
        render(state.snapshot);
        return;
    }
    if (snap) render(snap);
  } catch (err) {
    showFeedback(String(err), true);
  }
}

function bindEvents() {
  // Event delegation for dynamic hero & banner buttons
  el("dashboardView").addEventListener("input", (e) => {
    if (e.target.id === "requestNoteInput") {
      state.requestNoteDraft = e.target.value;
    }
  });

  el("dashboardView").addEventListener("keydown", (e) => {
    if (e.target.id === "requestNoteInput" && e.key === "Enter") {
      e.preventDefault();
      handleAction("send-request");
    }
  });

  el("dashboardView").addEventListener("click", (e) => {
    const btn = e.target.closest("[data-action]");
    if (!btn) return;
    handleAction(btn.dataset.action, btn.dataset);
  });

  // Topbar controls
  el("pinBtn").addEventListener("click", async () => {
    if (!state.config) return;
    const prev = state.config.pinned;
    state.config.pinned = !prev;
    try {
      const snap = await invoke("save_config", { newConfig: state.config });
      render(snap);
      showFeedback(state.config.pinned ? "Pencere ekrana sabitlendi." : "Pencere serbest bırakıldı.");
    } catch (err) {
      state.config.pinned = prev;
      showFeedback(String(err), true);
    }
  });

  el("soundBtn").addEventListener("click", async () => {
    if (!state.config) return;
    const prev = state.config.sound_enabled;
    state.config.sound_enabled = !prev;
    try {
      const snap = await invoke("save_config", { newConfig: state.config });
      render(snap);
      if (state.config.sound_enabled) playGentleChime("soft");
    } catch (err) {
      state.config.sound_enabled = prev;
      showFeedback(String(err), true);
    }
  });

  el("themeBtn").addEventListener("click", async () => {
    if (!state.config) return;
    const prev = state.config.theme;
    state.config.theme = prev === "dark" ? "light" : "dark";
    applyTheme(state.config.theme);
    try {
      const snap = await invoke("save_config", { newConfig: state.config });
      render(snap);
    } catch (err) {
      state.config.theme = prev;
      applyTheme(prev);
      showFeedback(String(err), true);
    }
  });

  el("settingsBtn").addEventListener("click", async () => {
    if (!state.snapshot?.configured) return;
    state.showingSettings = !state.showingSettings;
    if (state.showingSettings) {
      let autostart = false;
      try {
        autostart = await invoke("get_autostart_enabled");
      } catch {}
      populateSettingsForm(state.config, autostart);
    }
    render(state.snapshot);
  });

  el("backToDashBtn").addEventListener("click", () => {
    state.showingSettings = false;
    render(state.snapshot);
  });

  el("closeBtn").addEventListener("click", () => {
    invoke("hide_main_window").catch(() => {});
  });

  el("activityToggle").addEventListener("click", () => {
    state.activityOpen = !state.activityOpen;
    el("activityList").classList.toggle("hidden", !state.activityOpen);
    el("activityToggle").setAttribute("aria-expanded", String(state.activityOpen));
  });

  // Settings form
  el("inputExcelPath").addEventListener("input", updateSyncDirPreview);
  el("inputCustomSyncDir").addEventListener("input", updateSyncDirPreview);

  el("browseExcelBtn").addEventListener("click", async () => {
    try {
      await invoke("set_dialog_guard", { open: true });
      const selected = await openDialog({
        multiple: false,
        title: "Ortak Excel Dosyasını Seçin",
        filters: [{ name: "Excel Dosyaları", extensions: ["xlsx", "xlsm", "xlsb", "xls"] }],
      });
      const path = Array.isArray(selected) ? selected[0] : selected;
      if (path) {
        el("inputExcelPath").value = path;
        updateSyncDirPreview();
      }
    } catch (err) {
      showFeedback(`Dosya seçilemedi: ${String(err)}`, true);
    } finally {
      try {
        await invoke("set_dialog_guard", { open: false });
      } catch {}
    }
  });

  el("browseSyncDirBtn").addEventListener("click", async () => {
    try {
      await invoke("set_dialog_guard", { open: true });
      const selected = await openDialog({
        directory: true,
        multiple: false,
        title: "Koordinasyon Klasörünü Seçin",
      });
      const path = Array.isArray(selected) ? selected[0] : selected;
      if (path) {
        el("inputCustomSyncDir").value = path;
        updateSyncDirPreview();
      }
    } catch (err) {
      showFeedback(`Klasör seçilemedi: ${String(err)}`, true);
    } finally {
      try {
        await invoke("set_dialog_guard", { open: false });
      } catch {}
    }
  });

  el("chkAutostart").addEventListener("change", async (e) => {
    try {
      await invoke("set_autostart_enabled", { enabled: e.target.checked });
    } catch (err) {
      e.target.checked = !e.target.checked;
      showFeedback(String(err), true);
    }
  });

  el("settingsForm").addEventListener("submit", async (e) => {
    e.preventDefault();
    const updated = {
      ...(state.config || {}),
      display_name: el("inputName").value.trim(),
      excel_path: el("inputExcelPath").value.trim(),
      custom_sync_dir: el("inputCustomSyncDir").value.trim(),
      auto_detect_excel: el("chkAutoDetect").checked,
      auto_open_excel: el("chkAutoOpen").checked,
      toast_enabled: el("chkToast").checked,
      sound_enabled: el("chkSound").checked,
    };
    if (!updated.display_name || !updated.excel_path) {
      showFeedback("Lütfen adınızı ve Excel dosya yolunu girin.", true);
      return;
    }
    try {
      const snap = await invoke("save_config", { newConfig: updated });
      state.config = updated;
      state.showingSettings = false;
      render(snap, true);
      showFeedback("Ayarlar kaydedildi.");
    } catch (err) {
      showFeedback(String(err), true);
    }
  });

  // Test & simulation buttons
  el("testToastBtn").addEventListener("click", async () => {
    try {
      await invoke("show_test_toast");
    } catch (err) {
      showFeedback(String(err), true);
    }
  });

  el("chkSimMode").addEventListener("change", async (e) => {
    try {
      const snap = await invoke("sim_toggle", { enable: e.target.checked });
      el("simActionGrid").classList.toggle("hidden", !e.target.checked);
      render(snap, true);
    } catch (err) {
      e.target.checked = !e.target.checked;
      showFeedback(String(err), true);
    }
  });

  el("simActionGrid").addEventListener("click", async (e) => {
    const btn = e.target.closest("[data-sim]");
    if (!btn) return;
    try {
      const snap = await invoke("sim_action", { action: btn.dataset.sim });
      state.showingSettings = false;
      render(snap, true);
    } catch (err) {
      showFeedback(String(err), true);
    }
  });
}

async function init() {
  bindEvents();
  el("checkUpdateBtn").addEventListener("click", checkForUpdates);
  el("installUpdateBtn").addEventListener("click", installUpdate);

  try {
    invoke("get_app_version")
      .then((v) => { el("appVersionText").textContent = `Sürüm ${v}`; })
      .catch(() => { el("appVersionText").textContent = "Sürüm bilgisi alınamadı"; });
    listen("update:available", (event) => showUpdate(event.payload)).catch(() => {});

    state.config = await invoke("get_config");
    applyTheme(state.config.theme);

    const initialSnap = await invoke("get_snapshot");
    render(initialSnap);

    if (!initialSnap.configured) {
      let autostart = false;
      try {
        autostart = await invoke("get_autostart_enabled");
      } catch {}
      populateSettingsForm(state.config, autostart);
    }

    // Live backend snapshots
    await listen("snapshot:update", (event) => {
      render(event.payload);
    });

    // Smooth 1-second local clock tick so timers count cleanly every second
    setInterval(() => {
      if (!state.snapshot || state.showingSettings || !state.snapshot.configured) return;
      updateLiveClocksOnly(state.snapshot);
    }, 1000);
  } catch (err) {
    el("dashboardView").classList.add("hidden");
    el("settingsView").classList.remove("hidden");
    showFeedback(`Başlatma hatası: ${String(err)}`, true);
  }
}

init();
