import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import vm from "node:vm";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const rootDir = path.resolve(__dirname, "..");

class MockClassList {
  constructor(el) {
    this.el = el;
    this.set = new Set();
  }
  add(...tokens) {
    tokens.forEach((t) => t && this.set.add(t));
  }
  remove(...tokens) {
    tokens.forEach((t) => this.set.delete(t));
  }
  toggle(token, force) {
    if (force === undefined) {
      if (this.set.has(token)) {
        this.set.delete(token);
        return false;
      }
      this.set.add(token);
      return true;
    }
    if (force) {
      this.set.add(token);
      return true;
    }
    this.set.delete(token);
    return false;
  }
  contains(token) {
    return this.set.has(token);
  }
  setFromString(str) {
    this.set = new Set(String(str || "").split(/\s+/).filter(Boolean));
  }
  toString() {
    return [...this.set].join(" ");
  }
}

class MockElement {
  constructor(tagName, id = "") {
    this.tagName = tagName.toUpperCase();
    this.id = id;
    this.children = [];
    this.parentNode = null;
    this.attributes = {};
    this.dataset = {};
    this.style = {};
    this.listeners = new Map();
    this.classList = new MockClassList(this);
    this._innerHTML = "";
    this.textContent = "";
    this.value = "";
    this.checked = false;
  }

  get className() {
    return this.classList.toString();
  }
  set className(val) {
    this.classList.setFromString(val);
  }

  get innerHTML() {
    return this._innerHTML;
  }
  set innerHTML(html) {
    this._innerHTML = String(html);
    this.children = [];
    // Parse simple elements with id or data-action or data-sim so closest() and getElementById() work
    const tagRegex = /<([a-zA-Z0-9-]+)([^>]*)>/g;
    let m;
    while ((m = tagRegex.exec(this._innerHTML)) !== null) {
      const child = new MockElement(m[1]);
      const attrs = m[2];
      const idMatch = attrs.match(/\bid="([^"]+)"/);
      if (idMatch) child.id = idMatch[1];
      const clsMatch = attrs.match(/\bclass="([^"]+)"/);
      if (clsMatch) child.className = clsMatch[1];
      const dataRegex = /\bdata-([a-zA-Z0-9-]+)="([^"]*)"/g;
      let dm;
      while ((dm = dataRegex.exec(attrs)) !== null) {
        const camel = dm[1].replace(/-([a-z])/g, (_, c) => c.toUpperCase());
        child.dataset[camel] = dm[2];
        child.attributes[`data-${dm[1]}`] = dm[2];
      }
      child.parentNode = this;
      this.children.push(child);
    }
  }

  appendChild(child) {
    child.parentNode = this;
    this.children.push(child);
    return child;
  }

  setAttribute(k, v) {
    this.attributes[k] = String(v);
  }
  getAttribute(k) {
    return this.attributes[k] ?? null;
  }

  addEventListener(type, fn) {
    if (!this.listeners.has(type)) this.listeners.set(type, []);
    this.listeners.get(type).push(fn);
  }

  async dispatchEvent(event) {
    event.target = event.target || this;
    event.preventDefault = event.preventDefault || (() => {});
    let cur = this;
    while (cur) {
      const list = cur.listeners.get(event.type) || [];
      for (const fn of list) {
        await fn(event);
      }
      cur = cur.parentNode;
    }
  }

  closest(selector) {
    const attrMatch = selector.match(/^\[([^\]]+)\]$/);
    let cur = this;
    while (cur) {
      if (attrMatch && cur.attributes[attrMatch[1]] !== undefined) {
        return cur;
      }
      cur = cur.parentNode;
    }
    return null;
  }

  findById(id) {
    if (this.id === id) return this;
    for (const c of this.children) {
      const found = c.findById(id);
      if (found) return found;
    }
    return null;
  }

  findByDataAttr(attr, val) {
    if (this.attributes[attr] === val) return this;
    for (const c of this.children) {
      const found = c.findByDataAttr(attr, val);
      if (found) return found;
    }
    return null;
  }
}

function createDomFromHtml(htmlPath) {
  const html = fs.readFileSync(htmlPath, "utf8");
  const root = new MockElement("html");
  const byId = new Map();

  const tagRegex = /<([a-zA-Z0-9-]+)([^>]*)>/g;
  let m;
  while ((m = tagRegex.exec(html)) !== null) {
    const attrs = m[2];
    const idMatch = attrs.match(/\bid="([^"]+)"/);
    if (idMatch) {
      const el = new MockElement(m[1], idMatch[1]);
      const clsMatch = attrs.match(/\bclass="([^"]+)"/);
      if (clsMatch) el.className = clsMatch[1];
      const dataRegex = /\bdata-([a-zA-Z0-9-]+)="([^"]*)"/g;
      let dm;
      while ((dm = dataRegex.exec(attrs)) !== null) {
        const camel = dm[1].replace(/-([a-z])/g, (_, c) => c.toUpperCase());
        el.dataset[camel] = dm[2];
        el.attributes[`data-${dm[1]}`] = dm[2];
      }
      byId.set(el.id, el);
    }
  }

  // Wire key parent-child relationships for event delegation
  const dashboardView = byId.get("dashboardView");
  if (dashboardView) {
    for (const id of ["bannerSlot", "heroCard", "peerGrid", "activityToggle", "activityList"]) {
      const child = byId.get(id);
      if (child) dashboardView.appendChild(child);
    }
  }
  const simActionGrid = byId.get("simActionGrid");
  if (simActionGrid) {
    for (const sim of ["peer_enter", "peer_request", "peer_eta5", "peer_leave"]) {
      const btn = new MockElement("button");
      btn.dataset.sim = sim;
      btn.attributes["data-sim"] = sim;
      simActionGrid.appendChild(btn);
    }
  }

  const document = {
    documentElement: root,
    getElementById(id) {
      if (byId.has(id)) return byId.get(id);
      for (const el of byId.values()) {
        const found = el.findById(id);
        if (found) return found;
      }
      return null;
    },
    createElement(tag) {
      return new MockElement(tag);
    },
  };

  return { document, byId };
}

function makeSnapshot(overrides = {}) {
  const now = Date.now();
  return {
    configured: true,
    folder_reachable: true,
    folder_error: null,
    excel_exists: true,
    excel_filename: "Gunluk_LOG.xlsx",
    tray_status: "available",
    simulation_active: false,
    lock_holder_id: null,
    lock_holder_name: null,
    lock_acquired_ms: null,
    lock_holder_stale: false,
    incoming_request: null,
    outgoing_request: null,
    priority_handoff: null,
    ghost_lock_warning: null,
    self_user: {
      user_id: "u-self",
      display_name: "Emre",
      status: "idle",
      auto_detected: false,
      entered_at_ms: null,
      eta_until_ms: null,
      eta_note: null,
      heartbeat_ms: now,
    },
    colleague: {
      user_id: "u-peer",
      display_name: "Zeynep",
      status: "idle",
      online: true,
      auto_detected: false,
      entered_at_ms: null,
      eta_until_ms: null,
      eta_note: null,
      heartbeat_ms: now,
    },
    activity_feed: [
      {
        id: "ev-1",
        timestamp_ms: now - 60_000,
        actor_name: "Zeynep",
        kind: "exited",
        detail: null,
      },
    ],
    ...overrides,
  };
}

async function flush() {
  await new Promise((r) => setTimeout(r, 0));
}

async function testAppJs() {
  const { document } = createDomFromHtml(path.join(rootDir, "ui/index.html"));
  const calls = [];
  const listeners = new Map();
  const intervals = [];

  let currentConfig = {
    user_id: "u-self",
    display_name: "Emre",
    excel_path: "",
    custom_sync_dir: "",
    auto_detect_excel: true,
    auto_open_excel: true,
    sound_enabled: true,
    toast_enabled: true,
    theme: "dark",
    pinned: false,
  };
  let currentSnap = makeSnapshot({ configured: false, excel_filename: "Dosya seçilmedi" });
  let failNextSaveConfig = false;

  const windowObj = {
    addEventListener() {},
    __TAURI__: {
      core: {
        async invoke(cmd, args) {
          calls.push({ cmd, args });
          switch (cmd) {
            case "get_config":
              return structuredClone(currentConfig);
            case "get_snapshot":
              return structuredClone(currentSnap);
            case "get_autostart_enabled":
              return false;
            case "set_autostart_enabled":
              return Boolean(args.enabled);
            case "set_dialog_guard":
              return null;
            case "save_config":
              if (failNextSaveConfig) {
                failNextSaveConfig = false;
                throw new Error("save failed");
              }
              currentConfig = structuredClone(args.newConfig);
              currentSnap = makeSnapshot({
                configured: Boolean(currentConfig.display_name && currentConfig.excel_path),
                excel_filename: "Gunluk_LOG.xlsx",
              });
              return structuredClone(currentSnap);
            case "enter_log":
              currentSnap = makeSnapshot({
                tray_status: "self_in_log",
                lock_holder_id: "u-self",
                lock_holder_name: "Emre",
                lock_acquired_ms: Date.now() - 5000,
                self_user: {
                  ...currentSnap.self_user,
                  status: "in_log",
                  entered_at_ms: Date.now() - 5000,
                },
              });
              return structuredClone(currentSnap);
            case "leave_log":
              currentSnap = makeSnapshot();
              return structuredClone(currentSnap);
            case "open_excel_only":
            case "show_test_toast":
            case "hide_main_window":
              return null;
            case "send_entry_request":
              currentSnap = makeSnapshot({
                tray_status: "peer_in_log",
                lock_holder_id: "u-peer",
                lock_holder_name: "Zeynep",
                lock_acquired_ms: Date.now() - 10_000,
                outgoing_request: {
                  signal_id: "sig-out-1",
                  created_ms: Date.now(),
                  note: args.note,
                },
              });
              return structuredClone(currentSnap);
            case "cancel_entry_request":
              currentSnap = makeSnapshot({
                tray_status: "peer_in_log",
                lock_holder_id: "u-peer",
                lock_holder_name: "Zeynep",
                lock_acquired_ms: Date.now() - 10_000,
                outgoing_request: null,
              });
              return structuredClone(currentSnap);
            case "force_release_stale_lock":
              currentSnap = makeSnapshot();
              return structuredClone(currentSnap);
            case "mark_leaving_now":
            case "respond_eta":
              return structuredClone(currentSnap);
            case "sim_toggle":
              currentSnap = makeSnapshot({ simulation_active: Boolean(args.enable) });
              return structuredClone(currentSnap);
            case "sim_action":
              currentSnap = makeSnapshot({
                simulation_active: true,
                tray_status: "peer_in_log",
                lock_holder_id: "sim-peer-zeynep",
                lock_holder_name: "Zeynep",
                lock_acquired_ms: Date.now(),
              });
              return structuredClone(currentSnap);
            default:
              throw new Error(`Unexpected command: ${cmd}`);
          }
        },
      },
      event: {
        async listen(name, cb) {
          listeners.set(name, cb);
          return () => listeners.delete(name);
        },
      },
      dialog: {
        async open(opts) {
          return opts.directory ? "/shared/custom-sync" : "/shared/Gunluk_LOG.xlsx";
        },
      },
    },
  };

  const ctx = {
    window: windowObj,
    document,
    console,
    setTimeout,
    clearTimeout,
    setInterval(fn, ms) {
      intervals.push({ fn, ms });
      return intervals.length;
    },
    clearInterval() {},
    Date,
    Math,
    JSON,
    String,
    Boolean,
    Array,
    Promise,
    Error,
  };
  vm.createContext(ctx);
  vm.runInContext(fs.readFileSync(path.join(rootDir, "ui/app.js"), "utf8"), ctx);
  await flush();

  // 1. Unconfigured initial state shows settingsView
  assert.equal(document.getElementById("settingsView").classList.contains("hidden"), false);
  assert.equal(document.getElementById("dashboardView").classList.contains("hidden"), true);
  assert.equal(document.getElementById("backToDashBtn").classList.contains("hidden"), true);

  // 2. Browse Excel & Custom Sync Dir
  await document.getElementById("browseExcelBtn").dispatchEvent({ type: "click" });
  assert.equal(document.getElementById("inputExcelPath").value, "/shared/Gunluk_LOG.xlsx");
  assert.match(document.getElementById("syncDirPreview").textContent, /\.log-assistant/);

  await document.getElementById("browseSyncDirBtn").dispatchEvent({ type: "click" });
  assert.equal(document.getElementById("inputCustomSyncDir").value, "/shared/custom-sync");
  assert.match(document.getElementById("syncDirPreview").textContent, /\/shared\/custom-sync/);

  const guardCalls = calls.filter((c) => c.cmd === "set_dialog_guard").map((c) => c.args.open);
  assert.deepEqual(guardCalls, [true, false, true, false]);

  // 3. Submit settings form
  document.getElementById("inputName").value = "Emre";
  await document.getElementById("settingsForm").dispatchEvent({ type: "submit" });
  assert.equal(document.getElementById("dashboardView").classList.contains("hidden"), false);
  assert.equal(document.getElementById("settingsView").classList.contains("hidden"), true);

  // 4. Topbar toggles (pin, sound, theme) + rollback on error
  await document.getElementById("pinBtn").dispatchEvent({ type: "click" });
  assert.equal(document.getElementById("pinBtn").classList.contains("active"), true);

  failNextSaveConfig = true;
  await document.getElementById("themeBtn").dispatchEvent({ type: "click" });
  assert.equal(document.documentElement.getAttribute("data-theme"), "dark");
  assert.equal(document.getElementById("inlineFeedback").classList.contains("error"), true);

  await document.getElementById("themeBtn").dispatchEvent({ type: "click" });
  assert.equal(document.documentElement.getAttribute("data-theme"), "light");

  // 5. Activity accordion
  await document.getElementById("activityToggle").dispatchEvent({ type: "click" });
  assert.equal(document.getElementById("activityList").classList.contains("hidden"), false);
  assert.equal(document.getElementById("activityToggle").getAttribute("aria-expanded"), "true");

  // 6. Enter & leave LOG
  const enterBtn = document.getElementById("heroCard").findByDataAttr("data-action", "enter-auto");
  assert.ok(enterBtn);
  await enterBtn.dispatchEvent({ type: "click", target: enterBtn });
  await flush();
  assert.ok(document.getElementById("liveTimer"));

  const leaveBtn = document.getElementById("heroCard").findByDataAttr("data-action", "leave-log");
  assert.ok(leaveBtn);
  await leaveBtn.dispatchEvent({ type: "click", target: leaveBtn });
  await flush();

  // 7. Peer holding -> send request via Enter key -> cancel request
  listeners.get("snapshot:update")({
    payload: makeSnapshot({
      tray_status: "peer_in_log",
      lock_holder_id: "u-peer",
      lock_holder_name: "Zeynep",
      lock_acquired_ms: Date.now() - 10_000,
    }),
  });
  const noteInput = document.getElementById("heroCard").findById("requestNoteInput");
  assert.ok(noteInput);
  noteInput.value = "Acil kontrol";
  await document.getElementById("dashboardView").dispatchEvent({
    type: "keydown",
    key: "Enter",
    target: noteInput,
  });
  await flush();
  assert.ok(calls.some((c) => c.cmd === "send_entry_request" && c.args.note === "Acil kontrol"));

  // 8. Priority handoff 1s tick updates in-place without rebuilding bannerSlot DOM
  listeners.get("snapshot:update")({
    payload: makeSnapshot({
      priority_handoff: {
        reserved_for_id: "u-self",
        reserved_for_name: "Emre",
        released_by_name: "Zeynep",
        expires_ms: Date.now() + 30_000,
      },
    }),
  });
  const handoffBtnBefore = document.getElementById("bannerSlot").findByDataAttr("data-action", "enter-auto");
  intervals[0].fn();
  const handoffBtnAfter = document.getElementById("bannerSlot").findByDataAttr("data-action", "enter-auto");
  assert.strictEqual(handoffBtnBefore, handoffBtnAfter, "priority handoff tick must not rebuild banner DOM");

  // 9. Simulation & test toast
  await document.getElementById("settingsBtn").dispatchEvent({ type: "click" });
  assert.equal(document.getElementById("settingsView").classList.contains("hidden"), false);
  await document.getElementById("testToastBtn").dispatchEvent({ type: "click" });
  assert.ok(calls.some((c) => c.cmd === "show_test_toast"));

  const chkSim = document.getElementById("chkSimMode");
  chkSim.checked = true;
  await chkSim.dispatchEvent({ type: "change" });
  const simEnter = document.getElementById("simActionGrid").findByDataAttr("data-sim", "peer_enter");
  await simEnter.dispatchEvent({ type: "click", target: simEnter });
  await flush();
  assert.equal(document.getElementById("settingsView").classList.contains("hidden"), true);
}

async function testToastJs() {
  const { document } = createDomFromHtml(path.join(rootDir, "ui/toast.html"));
  const calls = [];
  const listeners = new Map();

  const windowObj = {
    __TAURI__: {
      core: {
        async invoke(cmd, args) {
          calls.push({ cmd, args });
          if (cmd === "get_config") return { theme: "dark" };
          if (cmd === "get_latest_toast") {
            return {
              kind: "incoming_request",
              title: "LOG'a giriş isteği",
              body: "Zeynep LOG'a girmek istiyor.",
              note: "Acil",
              signal_id: "sig-1",
              play_sound: false,
            };
          }
          return null;
        },
      },
      event: {
        async listen(name, cb) {
          listeners.set(name, cb);
          return () => listeners.delete(name);
        },
      },
    },
  };

  const ctx = {
    window: windowObj,
    document,
    console,
    setTimeout,
    clearTimeout,
    setInterval() {
      return 1;
    },
    clearInterval() {},
    Date,
    Math,
    Promise,
    Error,
  };
  vm.createContext(ctx);
  vm.runInContext(fs.readFileSync(path.join(rootDir, "ui/toast.js"), "utf8"), ctx);
  await flush();

  assert.equal(document.getElementById("toastTitle").textContent, "LOG'a giriş isteği");
  assert.equal(document.getElementById("toastActions").children.length, 2);
  await document.getElementById("toastActions").children[0].dispatchEvent({ type: "click" });
  assert.ok(calls.some((c) => c.cmd === "toast_action" && c.args.action === "leaving_now" && c.args.signalId === "sig-1"));

  listeners.get("theme:changed")({ payload: "light" });
  assert.equal(document.documentElement.getAttribute("data-theme"), "light");

  listeners.get("toast:show")({
    payload: {
      kind: "peer_reply",
      title: "Yanıt geldi",
      body: "5 dakika içinde çıkıyor.",
      signal_id: "sig-2",
      play_sound: false,
    },
  });
  assert.equal(document.getElementById("toastProgress").classList.contains("hidden"), false);

  await document.getElementById("toastCloseBtn").dispatchEvent({ type: "click" });
  assert.ok(calls.some((c) => c.cmd === "dismiss_toast"));
}

await testAppJs();
await testToastJs();
console.log("ALL UI TESTS PASSED");
