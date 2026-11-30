use crate::config::AppConfig;
use crate::excel_probe::{probe_excel, ExcelProbeResult, LockDebouncer};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::hash::{Hash, Hasher};
use std::io::Write;
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const HEARTBEAT_STALE_MS: i64 = 22_000;
pub const PRIORITY_HOLD_MS: i64 = 45_000;
pub const SIGNAL_TTL_MS: i64 = 30 * 60 * 1000;
pub const SIM_PEER_ID: &str = "sim-peer-zeynep";
/// Activity log is pruned to ACTIVITY_KEEP lines once it grows past ACTIVITY_PRUNE_AT.
pub const ACTIVITY_PRUNE_AT: usize = 500;
pub const ACTIVITY_KEEP: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresenceStatus {
    Idle,
    InLog,
    Leaving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    EntryRequest,
    CancelRequest,
    EtaReply,
    LeavingNow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayStatus {
    Available,
    SelfInLog,
    PeerInLog,
    ActionNeeded,
    Disconnected,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserPresence {
    pub user_id: String,
    pub display_name: String,
    pub office_name: Option<String>,
    pub status: PresenceStatus,
    pub auto_detected: bool,
    pub entered_at_ms: Option<i64>,
    pub eta_until_ms: Option<i64>,
    pub eta_note: Option<String>,
    pub heartbeat_ms: i64,
    pub app_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserSignal {
    pub signal_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub kind: SignalKind,
    pub note: Option<String>,
    pub eta_minutes: Option<u32>,
    pub created_ms: i64,
    pub ack_signal_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockRecord {
    pub holder_id: String,
    pub holder_name: String,
    pub acquired_ms: i64,
    pub heartbeat_ms: i64,
    pub auto_detected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriorityHandoff {
    pub reserved_for_id: String,
    pub reserved_for_name: String,
    pub released_by_name: String,
    pub expires_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityEvent {
    pub id: String,
    pub timestamp_ms: i64,
    pub actor_name: String,
    pub kind: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerView {
    pub user_id: String,
    pub display_name: String,
    pub status: PresenceStatus,
    pub online: bool,
    pub auto_detected: bool,
    pub entered_at_ms: Option<i64>,
    pub eta_until_ms: Option<i64>,
    pub eta_note: Option<String>,
    pub heartbeat_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncomingRequestView {
    pub signal_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub note: Option<String>,
    pub created_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutgoingRequestView {
    pub signal_id: String,
    pub created_ms: i64,
    pub note: Option<String>,
    pub peer_reply_kind: Option<SignalKind>,
    pub eta_until_ms: Option<i64>,
    pub eta_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardSnapshot {
    pub configured: bool,
    pub folder_reachable: bool,
    pub folder_error: Option<String>,
    pub sync_dir: Option<String>,
    pub excel_filename: String,
    pub excel_path: String,
    pub excel_exists: bool,
    pub excel_raw_locked: bool,
    pub excel_lock_owner: Option<String>,
    pub now_ms: i64,
    pub self_user: PeerView,
    pub colleague: Option<PeerView>,
    pub lock_holder_id: Option<String>,
    pub lock_holder_name: Option<String>,
    pub lock_acquired_ms: Option<i64>,
    pub lock_holder_stale: bool,
    pub incoming_request: Option<IncomingRequestView>,
    pub outgoing_request: Option<OutgoingRequestView>,
    pub priority_handoff: Option<PriorityHandoff>,
    pub ghost_lock_warning: Option<String>,
    pub activity_feed: Vec<ActivityEvent>,
    pub simulation_active: bool,
    pub tray_status: TrayStatus,
}

pub struct SyncEngine {
    pub debouncer: LockDebouncer,
    pub self_entered_at_ms: Option<i64>,
    pub self_auto_detected: bool,
    pub self_status: PresenceStatus,
    pub saw_excel_open_this_session: bool,
    pub eta_until_ms: Option<i64>,
    pub eta_note: Option<String>,
    pub active_outgoing_signal: Option<UserSignal>,
    pub last_excel_probe: ExcelProbeResult,
    pub simulation_active: bool,
    office_name: Option<String>,
    /// key -> (last seen value, local time when that value was first seen).
    observed: HashMap<String, (i64, i64)>,
}

impl Default for SyncEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncEngine {
    pub fn new() -> Self {
        let office_name = std::env::var("USERNAME")
            .or_else(|_| std::env::var("USER"))
            .ok();
        Self {
            debouncer: LockDebouncer::new(2800),
            self_entered_at_ms: None,
            self_auto_detected: false,
            self_status: PresenceStatus::Idle,
            saw_excel_open_this_session: false,
            eta_until_ms: None,
            eta_note: None,
            active_outgoing_signal: None,
            last_excel_probe: ExcelProbeResult::default(),
            simulation_active: false,
            office_name,
            observed: HashMap::new(),
        }
    }

    /// Local time (ms) since `value` last changed for `key`. Only our own clock is
    /// used, so a peer whose clock is skewed cannot make a live peer look stale.
    fn observe(&mut self, key: &str, value: i64, now_ms: i64) -> i64 {
        let entry = self.observed.entry(key.to_string()).or_insert((value, now_ms));
        if entry.0 != value {
            *entry = (value, now_ms);
        }
        now_ms - entry.1
    }

    /// True while this user holds the LOG (or is leaving it).
    pub fn is_in_log(&self) -> bool {
        self.self_status != PresenceStatus::Idle
    }

    pub fn now_ms() -> i64 {
        Utc::now().timestamp_millis()
    }

    fn presence_path(sync_dir: &Path, user_id: &str) -> PathBuf {
        sync_dir.join(format!("presence_{}.json", sanitize_id(user_id)))
    }

    fn signal_path(sync_dir: &Path, user_id: &str) -> PathBuf {
        sync_dir.join(format!("signal_{}.json", sanitize_id(user_id)))
    }

    fn lock_path(sync_dir: &Path) -> PathBuf {
        sync_dir.join("lock.json")
    }

    fn handoff_path(sync_dir: &Path) -> PathBuf {
        sync_dir.join("handoff.json")
    }

    fn activity_path(sync_dir: &Path) -> PathBuf {
        sync_dir.join("activity.jsonl")
    }

    pub fn ensure_sync_dir(config: &AppConfig) -> Result<PathBuf, String> {
        let dir = config
            .resolve_sync_dir()
            .ok_or_else(|| "Henüz Excel dosyası seçilmedi.".to_string())?;
        if !dir.exists() {
            fs::create_dir_all(&dir)
                .map_err(|e| format!("Ortak klasöre erişilemedi ({}): {e}", dir.display()))?;
            #[cfg(windows)]
            hide_dir_windows(&dir);
        }
        Ok(dir)
    }

    pub fn tick(&mut self, config: &AppConfig) -> DashboardSnapshot {
        self.tick_at(config, Self::now_ms())
    }

    pub fn tick_at(&mut self, config: &AppConfig, now_ms: i64) -> DashboardSnapshot {
        let probe = if config.is_configured() {
            probe_excel(Path::new(config.excel_path.trim()))
        } else {
            ExcelProbeResult::default()
        };
        self.tick_with_probe(config, now_ms, probe)
    }

    /// One sync cycle with a probe taken earlier, so Excel/file-system probing
    /// can run before the engine lock is taken.
    pub fn tick_with_probe(&mut self, config: &AppConfig, now_ms: i64, probe: ExcelProbeResult) -> DashboardSnapshot {
        if !config.is_configured() {
            return self.unconfigured_snapshot(config, now_ms);
        }

        let sync_dir = match Self::ensure_sync_dir(config) {
            Ok(d) => d,
            Err(err) => {
                return DashboardSnapshot {
                    configured: true,
                    folder_reachable: false,
                    folder_error: Some(err),
                    sync_dir: config
                        .resolve_sync_dir()
                        .map(|p| p.to_string_lossy().to_string()),
                    excel_filename: config.excel_filename(),
                    excel_path: config.excel_path.clone(),
                    excel_exists: false,
                    excel_raw_locked: false,
                    excel_lock_owner: None,
                    now_ms,
                    self_user: self.self_peer_view(config, now_ms),
                    colleague: None,
                    lock_holder_id: None,
                    lock_holder_name: None,
                    lock_acquired_ms: None,
                    lock_holder_stale: false,
                    incoming_request: None,
                    outgoing_request: None,
                    priority_handoff: None,
                    ghost_lock_warning: None,
                    activity_feed: vec![],
                    simulation_active: self.simulation_active,
                    tray_status: TrayStatus::Disconnected,
                };
            }
        };

        // 1. Debounce lock state from the probe
        let stabilized_locked = self.debouncer.update(probe.raw_locked(), now_ms);
        self.last_excel_probe = probe.clone();

        // 2. Keep simulated peer alive if simulation mode is enabled
        if self.simulation_active {
            let _ = self.refresh_sim_peer_heartbeat(&sync_dir, now_ms);
        }

        // 3. Read current lock & handoff
        let mut lock = read_json::<LockRecord>(&Self::lock_path(&sync_dir));
        // A lock file that exists but does not parse (e.g. a crash mid-write) is stale
        // once its bytes have stayed unchanged for the stale threshold.
        let corrupt_lock_stale = match lock {
            None => match fs::read_to_string(Self::lock_path(&sync_dir)) {
                Ok(raw) => self.observe("lock_raw", content_hash(&raw), now_ms) > HEARTBEAT_STALE_MS,
                Err(_) => false,
            },
            Some(_) => false,
        };
        let mut handoff = read_json::<PriorityHandoff>(&Self::handoff_path(&sync_dir));
        if let Some(ref h) = handoff {
            if now_ms >= h.expires_ms {
                let _ = fs::remove_file(Self::handoff_path(&sync_dir));
                handoff = None;
            }
        }

        // 4. Sync self state with lock.json ownership
        match lock {
            Some(ref mut l) if l.holder_id == config.user_id => {
                self.self_entered_at_ms.get_or_insert(l.acquired_ms);
                if self.self_status == PresenceStatus::Idle {
                    self.self_status = PresenceStatus::InLog;
                }
                if probe.raw_locked() {
                    self.saw_excel_open_this_session = true;
                }
                // Auto-exit only if we saw Excel open during this session and it cleanly closed.
                if config.auto_detect_excel
                    && self.saw_excel_open_this_session
                    && !stabilized_locked
                    && !probe.local_excel_window_open
                {
                    let _ = self.release_lock_internal(&sync_dir, config, now_ms, "auto_exited", Some("Excel kapatıldı".to_string()));
                    lock = None;
                } else {
                    l.heartbeat_ms = now_ms;
                    l.holder_name = config.display_name.clone();
                    // Never resurrect our lock if a peer took over or removed it meanwhile.
                    if read_json::<LockRecord>(&Self::lock_path(&sync_dir))
                        .map(|cur| cur.holder_id == config.user_id)
                        .unwrap_or(false)
                    {
                        let _ = write_json_atomic(&Self::lock_path(&sync_dir), l);
                    }
                }
            }
            None => {
                // We are not lock holder; check if Excel was opened directly without clicking button.
                if self.self_status != PresenceStatus::Idle {
                    self.reset_self_session();
                }
                if config.auto_detect_excel && stabilized_locked {
                    let colleague_blocking = handoff
                        .as_ref()
                        .map(|h| h.reserved_for_id != config.user_id && now_ms < h.expires_ms)
                        .unwrap_or(false);
                    let looks_like_us = self.excel_belongs_to_us(config, &probe);
                    if !colleague_blocking && looks_like_us {
                        if let Ok(acquired) = self.acquire_lock_internal(&sync_dir, config, now_ms, true) {
                            lock = Some(acquired);
                            self.saw_excel_open_this_session = true;
                        }
                    }
                }
            }
            Some(_) => {
                if self.self_status != PresenceStatus::Idle {
                    self.reset_self_session();
                }
            }
        }

        // Clear expired ETA on self
        if let Some(until) = self.eta_until_ms {
            if now_ms >= until {
                self.eta_until_ms = None;
                self.eta_note = None;
                if self.self_status == PresenceStatus::Leaving {
                    self.self_status = PresenceStatus::InLog;
                }
            }
        }

        // 5. Write our presence heartbeat
        let self_presence = UserPresence {
            user_id: config.user_id.clone(),
            display_name: config.display_name.clone(),
            office_name: self.office_name.clone(),
            status: self.self_status,
            auto_detected: self.self_auto_detected,
            entered_at_ms: self.self_entered_at_ms,
            eta_until_ms: self.eta_until_ms,
            eta_note: self.eta_note.clone(),
            heartbeat_ms: now_ms,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
        };
        let _ = write_json_atomic(&Self::presence_path(&sync_dir, &config.user_id), &self_presence);

        // 6. Read peer presences and signals
        let peers = read_all_presences(&sync_dir, &config.user_id);
        let colleague_presence = pick_primary_colleague(&peers);
        let peer_signals = read_all_signals(&sync_dir, &config.user_id, now_ms);

        // 7. Re-evaluate lock staleness
        let lock_holder_stale = match lock {
            Some(ref l) if l.holder_id != config.user_id => {
                self.observe(&format!("lock:{}", l.holder_id), l.heartbeat_ms, now_ms) > HEARTBEAT_STALE_MS
            }
            _ => false,
        } || corrupt_lock_stale;

        // 8. Build incoming / outgoing request views
        let incoming_request = if self.self_status != PresenceStatus::Idle {
            peer_signals.iter().find_map(|sig| {
                if sig.kind == SignalKind::EntryRequest {
                    Some(IncomingRequestView {
                        signal_id: sig.signal_id.clone(),
                        sender_id: sig.sender_id.clone(),
                        sender_name: sig.sender_name.clone(),
                        note: sig.note.clone(),
                        created_ms: sig.created_ms,
                    })
                } else {
                    None
                }
            })
        } else {
            None
        };

        let outgoing_request = self
            .active_outgoing_signal
            .as_ref()
            .filter(|s| s.kind == SignalKind::EntryRequest && now_ms - s.created_ms < SIGNAL_TTL_MS)
            .map(|out| {
                let peer_reply = peer_signals.iter().find(|sig| {
                    sig.ack_signal_id.as_deref() == Some(&out.signal_id)
                        || (sig.created_ms >= out.created_ms
                            && matches!(sig.kind, SignalKind::EtaReply | SignalKind::LeavingNow))
                });
                let colleague_eta = colleague_presence.as_ref().and_then(|p| p.eta_until_ms);
                let colleague_note = colleague_presence.as_ref().and_then(|p| p.eta_note.clone());
                OutgoingRequestView {
                    signal_id: out.signal_id.clone(),
                    created_ms: out.created_ms,
                    note: out.note.clone(),
                    peer_reply_kind: peer_reply.map(|s| s.kind),
                    eta_until_ms: colleague_eta,
                    eta_note: colleague_note,
                }
            });

        // Clear stale outgoing request if LOG is now free for us
        if lock.is_none() && self.active_outgoing_signal.is_some() {
            if let Some(ref sig) = self.active_outgoing_signal {
                if sig.kind == SignalKind::EntryRequest {
                    self.clear_outgoing_signal(&sync_dir, config, now_ms);
                }
            }
        }

        // 9. Ghost lock warning: Excel open on disk without an active LOG Assistant lock
        let ghost_lock_warning = if lock.is_none() && stabilized_locked {
            let owner = probe
                .lock_owner_name
                .as_deref()
                .unwrap_or("Bilinmeyen kullanıcı");
            Some(format!(
                "Dikkat: Asistan kilidi görünmüyor ancak Excel dosyası sistemde açık görünüyor (Kilit: {owner})."
            ))
        } else {
            None
        };

        let colleague_online = colleague_presence
            .as_ref()
            .map(|p| self.observe(&format!("presence:{}", p.user_id), p.heartbeat_ms, now_ms) <= HEARTBEAT_STALE_MS)
            .unwrap_or(false);
        let colleague_view = colleague_presence.map(|p| PeerView {
            user_id: p.user_id,
            display_name: p.display_name,
            status: p.status,
            online: colleague_online,
            auto_detected: p.auto_detected,
            entered_at_ms: p.entered_at_ms,
            eta_until_ms: p.eta_until_ms,
            eta_note: p.eta_note,
            heartbeat_ms: p.heartbeat_ms,
        });

        let tray_status = compute_tray_status(
            &self.self_status,
            lock.as_ref(),
            &config.user_id,
            incoming_request.is_some(),
            handoff.as_ref(),
            now_ms,
        );

        let activity_feed = read_activity_feed(&sync_dir, 15);

        DashboardSnapshot {
            configured: true,
            folder_reachable: true,
            folder_error: None,
            sync_dir: Some(sync_dir.to_string_lossy().to_string()),
            excel_filename: config.excel_filename(),
            excel_path: config.excel_path.clone(),
            excel_exists: probe.excel_exists,
            excel_raw_locked: probe.raw_locked(),
            excel_lock_owner: probe.lock_owner_name,
            now_ms,
            self_user: self.self_peer_view(config, now_ms),
            colleague: colleague_view,
            lock_holder_id: lock.as_ref().map(|l| l.holder_id.clone()),
            lock_holder_name: lock.as_ref().map(|l| l.holder_name.clone()),
            lock_acquired_ms: lock.as_ref().map(|l| l.acquired_ms),
            lock_holder_stale,
            incoming_request,
            outgoing_request,
            priority_handoff: handoff,
            ghost_lock_warning,
            activity_feed,
            simulation_active: self.simulation_active,
            tray_status,
        }
    }

    pub fn enter_log(&mut self, config: &AppConfig) -> Result<DashboardSnapshot, String> {
        let now_ms = Self::now_ms();
        let sync_dir = Self::ensure_sync_dir(config)?;

        if let Some(handoff) = read_json::<PriorityHandoff>(&Self::handoff_path(&sync_dir)) {
            if now_ms < handoff.expires_ms && handoff.reserved_for_id != config.user_id {
                let secs = ((handoff.expires_ms - now_ms) / 1000).max(1);
                return Err(format!(
                    "Sıra şu an {} için {secs} saniye rezerve edildi.",
                    handoff.reserved_for_name
                ));
            }
        }

        let _ = self.acquire_lock_internal(&sync_dir, config, now_ms, false)?;
        let _ = fs::remove_file(Self::handoff_path(&sync_dir));
        self.clear_outgoing_signal(&sync_dir, config, now_ms);
        Ok(self.tick_at(config, now_ms))
    }

    pub fn leave_log(&mut self, config: &AppConfig) -> Result<DashboardSnapshot, String> {
        let now_ms = Self::now_ms();
        let sync_dir = Self::ensure_sync_dir(config)?;
        self.release_lock_internal(&sync_dir, config, now_ms, "exited", None)?;
        Ok(self.tick_at(config, now_ms))
    }

    pub fn force_release_stale_lock(&mut self, config: &AppConfig) -> Result<DashboardSnapshot, String> {
        self.force_release_stale_lock_at(config, Self::now_ms())
    }

    pub fn force_release_stale_lock_at(&mut self, config: &AppConfig, now_ms: i64) -> Result<DashboardSnapshot, String> {
        let sync_dir = Self::ensure_sync_dir(config)?;
        let lock_file = Self::lock_path(&sync_dir);
        let Some(lock) = read_json::<LockRecord>(&lock_file) else {
            if let Ok(raw) = fs::read_to_string(&lock_file) {
                if self.observe("lock_raw", content_hash(&raw), now_ms) > HEARTBEAT_STALE_MS {
                    let _ = fs::remove_file(&lock_file);
                    append_activity(&sync_dir, &config.display_name, "force_released", Some("Bozuk kilit dosyası temizlendi".to_string()), now_ms);
                }
            }
            return Ok(self.tick_at(config, now_ms));
        };
        if lock.holder_id != config.user_id
            && self.observe(&format!("lock:{}", lock.holder_id), lock.heartbeat_ms, now_ms) <= HEARTBEAT_STALE_MS
        {
            return Err(format!(
                "{} hâlâ çevrimiçi; kilidi yalnızca çevrimdışı kaldığında sıfırlayabilirsiniz.",
                lock.holder_name
            ));
        }
        let _ = fs::remove_file(&lock_file);
        append_activity(
            &sync_dir,
            &config.display_name,
            "force_released",
            Some(format!("{} kullanıcısının kopan kilidi temizlendi", lock.holder_name)),
            now_ms,
        );
        Ok(self.tick_at(config, now_ms))
    }

    pub fn send_entry_request(
        &mut self,
        config: &AppConfig,
        note: Option<String>,
    ) -> Result<DashboardSnapshot, String> {
        let now_ms = Self::now_ms();
        let sync_dir = Self::ensure_sync_dir(config)?;
        let clean_note = note
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty());

        let signal = UserSignal {
            signal_id: Uuid::new_v4().to_string(),
            sender_id: config.user_id.clone(),
            sender_name: config.display_name.clone(),
            kind: SignalKind::EntryRequest,
            note: clean_note.clone(),
            eta_minutes: None,
            created_ms: now_ms,
            ack_signal_id: None,
        };
        write_json_atomic(&Self::signal_path(&sync_dir, &config.user_id), &signal)?;
        self.active_outgoing_signal = Some(signal);
        append_activity(&sync_dir, &config.display_name, "requested", clean_note, now_ms);
        Ok(self.tick_at(config, now_ms))
    }

    pub fn cancel_entry_request(&mut self, config: &AppConfig) -> Result<DashboardSnapshot, String> {
        let now_ms = Self::now_ms();
        let sync_dir = Self::ensure_sync_dir(config)?;
        self.clear_outgoing_signal(&sync_dir, config, now_ms);
        Ok(self.tick_at(config, now_ms))
    }

    pub fn respond_eta(
        &mut self,
        config: &AppConfig,
        minutes: u32,
        ack_signal_id: Option<String>,
    ) -> Result<DashboardSnapshot, String> {
        let now_ms = Self::now_ms();
        let sync_dir = Self::ensure_sync_dir(config)?;
        let until_ms = now_ms + (minutes as i64) * 60_000;
        self.eta_until_ms = Some(until_ms);
        self.eta_note = Some(format!("{minutes} dakika içinde çıkacak"));

        let signal = UserSignal {
            signal_id: Uuid::new_v4().to_string(),
            sender_id: config.user_id.clone(),
            sender_name: config.display_name.clone(),
            kind: SignalKind::EtaReply,
            note: self.eta_note.clone(),
            eta_minutes: Some(minutes),
            created_ms: now_ms,
            ack_signal_id,
        };
        write_json_atomic(&Self::signal_path(&sync_dir, &config.user_id), &signal)?;
        append_activity(
            &sync_dir,
            &config.display_name,
            "eta_set",
            Some(format!("{minutes} dk bekleme süresi verdi")),
            now_ms,
        );
        Ok(self.tick_at(config, now_ms))
    }

    pub fn mark_leaving_now(
        &mut self,
        config: &AppConfig,
        ack_signal_id: Option<String>,
    ) -> Result<DashboardSnapshot, String> {
        let now_ms = Self::now_ms();
        let sync_dir = Self::ensure_sync_dir(config)?;
        self.self_status = PresenceStatus::Leaving;
        self.eta_until_ms = Some(now_ms + 60_000);
        self.eta_note = Some("Şimdi çıkıyor...".to_string());

        let signal = UserSignal {
            signal_id: Uuid::new_v4().to_string(),
            sender_id: config.user_id.clone(),
            sender_name: config.display_name.clone(),
            kind: SignalKind::LeavingNow,
            note: Some("Şimdi çıkıyorum".to_string()),
            eta_minutes: None,
            created_ms: now_ms,
            ack_signal_id,
        };
        write_json_atomic(&Self::signal_path(&sync_dir, &config.user_id), &signal)?;
        append_activity(&sync_dir, &config.display_name, "leaving", None, now_ms);
        Ok(self.tick_at(config, now_ms))
    }

    pub fn sim_toggle(&mut self, config: &AppConfig, enable: bool) -> Result<DashboardSnapshot, String> {
        let now_ms = Self::now_ms();
        let sync_dir = Self::ensure_sync_dir(config)?;
        self.simulation_active = enable;
        if enable {
            let sim_presence = UserPresence {
                user_id: SIM_PEER_ID.to_string(),
                display_name: "Zeynep (Demo)".to_string(),
                office_name: Some("Zeynep".to_string()),
                status: PresenceStatus::Idle,
                auto_detected: false,
                entered_at_ms: None,
                eta_until_ms: None,
                eta_note: None,
                heartbeat_ms: now_ms,
                app_version: env!("CARGO_PKG_VERSION").to_string(),
            };
            write_json_atomic(&Self::presence_path(&sync_dir, SIM_PEER_ID), &sim_presence)?;
        } else {
            let _ = fs::remove_file(Self::presence_path(&sync_dir, SIM_PEER_ID));
            let _ = fs::remove_file(Self::signal_path(&sync_dir, SIM_PEER_ID));
            if let Some(lock) = read_json::<LockRecord>(&Self::lock_path(&sync_dir)) {
                if lock.holder_id == SIM_PEER_ID {
                    let _ = fs::remove_file(Self::lock_path(&sync_dir));
                }
            }
        }
        Ok(self.tick_at(config, now_ms))
    }

    pub fn sim_action(&mut self, config: &AppConfig, action: &str) -> Result<DashboardSnapshot, String> {
        let now_ms = Self::now_ms();
        let sync_dir = Self::ensure_sync_dir(config)?;
        if !self.simulation_active {
            self.sim_toggle(config, true)?;
        }
        let sim_name = "Zeynep (Demo)".to_string();

        match action {
            "peer_enter" => {
                let lock = LockRecord {
                    holder_id: SIM_PEER_ID.to_string(),
                    holder_name: sim_name.clone(),
                    acquired_ms: now_ms - 13 * 60_000,
                    heartbeat_ms: now_ms,
                    auto_detected: false,
                };
                if let Err(e) = acquire_lock_file(&Self::lock_path(&sync_dir), &lock) {
                    return Err(format!("Demo arkadaş giremedi: {e}"));
                }
                let p = UserPresence {
                    user_id: SIM_PEER_ID.to_string(),
                    display_name: sim_name.clone(),
                    office_name: Some("Zeynep".to_string()),
                    status: PresenceStatus::InLog,
                    auto_detected: false,
                    entered_at_ms: Some(now_ms - 13 * 60_000),
                    eta_until_ms: None,
                    eta_note: None,
                    heartbeat_ms: now_ms,
                    app_version: env!("CARGO_PKG_VERSION").to_string(),
                };
                write_json_atomic(&Self::presence_path(&sync_dir, SIM_PEER_ID), &p)?;
                append_activity(&sync_dir, &sim_name, "entered", None, now_ms);
            }
            "peer_leave" => {
                if let Some(lock) = read_json::<LockRecord>(&Self::lock_path(&sync_dir)) {
                    if lock.holder_id == SIM_PEER_ID {
                        if self.active_outgoing_signal.as_ref().map(|s| s.kind == SignalKind::EntryRequest).unwrap_or(false) {
                            let handoff = PriorityHandoff {
                                reserved_for_id: config.user_id.clone(),
                                reserved_for_name: config.display_name.clone(),
                                released_by_name: sim_name.clone(),
                                expires_ms: now_ms + PRIORITY_HOLD_MS,
                            };
                            let _ = write_json_atomic(&Self::handoff_path(&sync_dir), &handoff);
                        }
                        let _ = fs::remove_file(Self::lock_path(&sync_dir));
                    }
                }
                let p = UserPresence {
                    user_id: SIM_PEER_ID.to_string(),
                    display_name: sim_name.clone(),
                    office_name: Some("Zeynep".to_string()),
                    status: PresenceStatus::Idle,
                    auto_detected: false,
                    entered_at_ms: None,
                    eta_until_ms: None,
                    eta_note: None,
                    heartbeat_ms: now_ms,
                    app_version: env!("CARGO_PKG_VERSION").to_string(),
                };
                write_json_atomic(&Self::presence_path(&sync_dir, SIM_PEER_ID), &p)?;
                let _ = fs::remove_file(Self::signal_path(&sync_dir, SIM_PEER_ID));
                append_activity(&sync_dir, &sim_name, "exited", None, now_ms);
            }
            "peer_request" => {
                let sig = UserSignal {
                    signal_id: Uuid::new_v4().to_string(),
                    sender_id: SIM_PEER_ID.to_string(),
                    sender_name: sim_name.clone(),
                    kind: SignalKind::EntryRequest,
                    note: Some("Acil günlük kontrol yapacağım".to_string()),
                    eta_minutes: None,
                    created_ms: now_ms,
                    ack_signal_id: None,
                };
                write_json_atomic(&Self::signal_path(&sync_dir, SIM_PEER_ID), &sig)?;
                append_activity(&sync_dir, &sim_name, "requested", sig.note.clone(), now_ms);
            }
            "peer_eta5" => {
                let mut p = read_json::<UserPresence>(&Self::presence_path(&sync_dir, SIM_PEER_ID))
                    .unwrap_or(UserPresence {
                        user_id: SIM_PEER_ID.to_string(),
                        display_name: sim_name.clone(),
                        office_name: Some("Zeynep".to_string()),
                        status: PresenceStatus::InLog,
                        auto_detected: false,
                        entered_at_ms: Some(now_ms - 10 * 60_000),
                        eta_until_ms: None,
                        eta_note: None,
                        heartbeat_ms: now_ms,
                        app_version: env!("CARGO_PKG_VERSION").to_string(),
                    });
                p.eta_until_ms = Some(now_ms + 5 * 60_000);
                p.eta_note = Some("5 dakika içinde çıkacak".to_string());
                p.heartbeat_ms = now_ms;
                write_json_atomic(&Self::presence_path(&sync_dir, SIM_PEER_ID), &p)?;
                let sig = UserSignal {
                    signal_id: Uuid::new_v4().to_string(),
                    sender_id: SIM_PEER_ID.to_string(),
                    sender_name: sim_name.clone(),
                    kind: SignalKind::EtaReply,
                    note: p.eta_note.clone(),
                    eta_minutes: Some(5),
                    created_ms: now_ms,
                    ack_signal_id: self.active_outgoing_signal.as_ref().map(|s| s.signal_id.clone()),
                };
                write_json_atomic(&Self::signal_path(&sync_dir, SIM_PEER_ID), &sig)?;
            }
            _ => return Err("Bilinmeyen simülasyon komutu".to_string()),
        }

        Ok(self.tick_at(config, now_ms))
    }

    pub fn shutdown_cleanup(&mut self, config: &AppConfig) {
        let Some(sync_dir) = config.resolve_sync_dir() else {
            return;
        };
        let now_ms = Self::now_ms();
        if self.self_status != PresenceStatus::Idle {
            let _ = self.release_lock_internal(&sync_dir, config, now_ms, "exited", Some("Uygulama kapatıldı".to_string()));
        }
        // Remove our presence so peers see us as gone right away.
        let _ = fs::remove_file(Self::presence_path(&sync_dir, &config.user_id));
    }

    fn acquire_lock_internal(
        &mut self,
        sync_dir: &Path,
        config: &AppConfig,
        now_ms: i64,
        auto_detected: bool,
    ) -> Result<LockRecord, String> {
        let lock_path = Self::lock_path(sync_dir);
        if let Some(existing) = read_json::<LockRecord>(&lock_path) {
            if existing.holder_id == config.user_id {
                self.self_status = PresenceStatus::InLog;
                self.self_entered_at_ms = Some(existing.acquired_ms);
                self.self_auto_detected = existing.auto_detected;
                return Ok(existing);
            }
            return Err(format!(
                "LOG şu an {} tarafından kullanılıyor.",
                existing.holder_name
            ));
        }

        let record = LockRecord {
            holder_id: config.user_id.clone(),
            holder_name: config.display_name.clone(),
            acquired_ms: now_ms,
            heartbeat_ms: now_ms,
            auto_detected,
        };
        acquire_lock_file(&lock_path, &record)?;

        self.self_status = PresenceStatus::InLog;
        self.self_entered_at_ms = Some(now_ms);
        self.self_auto_detected = auto_detected;
        self.saw_excel_open_this_session = self.last_excel_probe.raw_locked();
        self.eta_until_ms = None;
        self.eta_note = None;

        let kind = if auto_detected { "auto_entered" } else { "entered" };
        append_activity(sync_dir, &config.display_name, kind, None, now_ms);
        Ok(record)
    }

    fn release_lock_internal(
        &mut self,
        sync_dir: &Path,
        config: &AppConfig,
        now_ms: i64,
        activity_kind: &str,
        detail: Option<String>,
    ) -> Result<(), String> {
        let lock_path = Self::lock_path(sync_dir);
        if let Some(existing) = read_json::<LockRecord>(&lock_path) {
            if existing.holder_id != config.user_id {
                return Err(format!(
                    "Kilit başka bir kullanıcıda ({}).",
                    existing.holder_name
                ));
            }
            // If colleague has an active EntryRequest, grant 45s priority handoff before releasing lock.
            let peer_signals = read_all_signals(sync_dir, &config.user_id, now_ms);
            if let Some(req) = peer_signals.into_iter().find(|s| s.kind == SignalKind::EntryRequest) {
                let handoff = PriorityHandoff {
                    reserved_for_id: req.sender_id,
                    reserved_for_name: req.sender_name,
                    released_by_name: config.display_name.clone(),
                    expires_ms: now_ms + PRIORITY_HOLD_MS,
                };
                let _ = write_json_atomic(&Self::handoff_path(sync_dir), &handoff);
            }
            fs::remove_file(&lock_path).map_err(|e| format!("Kilit kaldırılamadı: {e}"))?;
        }

        // Clear any reply signal we left behind
        let _ = fs::remove_file(Self::signal_path(sync_dir, &config.user_id));
        self.reset_self_session();
        append_activity(sync_dir, &config.display_name, activity_kind, detail, now_ms);
        Ok(())
    }

    fn clear_outgoing_signal(&mut self, sync_dir: &Path, config: &AppConfig, now_ms: i64) {
        if self.active_outgoing_signal.take().is_some() {
            let cancel = UserSignal {
                signal_id: Uuid::new_v4().to_string(),
                sender_id: config.user_id.clone(),
                sender_name: config.display_name.clone(),
                kind: SignalKind::CancelRequest,
                note: None,
                eta_minutes: None,
                created_ms: now_ms,
                ack_signal_id: None,
            };
            let _ = write_json_atomic(&Self::signal_path(sync_dir, &config.user_id), &cancel);
        }
    }

    fn reset_self_session(&mut self) {
        self.self_status = PresenceStatus::Idle;
        self.self_entered_at_ms = None;
        self.self_auto_detected = false;
        self.saw_excel_open_this_session = false;
        self.eta_until_ms = None;
        self.eta_note = None;
    }

    fn excel_belongs_to_us(&self, config: &AppConfig, probe: &ExcelProbeResult) -> bool {
        if probe.local_excel_window_open {
            return true;
        }
        if let Some(ref owner) = probe.lock_owner_name {
            if name_matches(owner, &config.display_name) {
                return true;
            }
            if let Some(ref office) = self.office_name {
                if name_matches(owner, office) {
                    return true;
                }
            }
        }
        false
    }

    fn refresh_sim_peer_heartbeat(&self, sync_dir: &Path, now_ms: i64) -> Result<(), String> {
        let p_path = Self::presence_path(sync_dir, SIM_PEER_ID);
        if let Some(mut p) = read_json::<UserPresence>(&p_path) {
            p.heartbeat_ms = now_ms;
            if let Some(until) = p.eta_until_ms {
                if now_ms >= until {
                    p.eta_until_ms = None;
                    p.eta_note = None;
                }
            }
            write_json_atomic(&p_path, &p)?;
        }
        let l_path = Self::lock_path(sync_dir);
        if let Some(mut l) = read_json::<LockRecord>(&l_path) {
            if l.holder_id == SIM_PEER_ID {
                l.heartbeat_ms = now_ms;
                write_json_atomic(&l_path, &l)?;
            }
        }
        Ok(())
    }

    fn self_peer_view(&self, config: &AppConfig, now_ms: i64) -> PeerView {
        PeerView {
            user_id: config.user_id.clone(),
            display_name: config.display_name.clone(),
            status: self.self_status,
            online: true,
            auto_detected: self.self_auto_detected,
            entered_at_ms: self.self_entered_at_ms,
            eta_until_ms: self.eta_until_ms,
            eta_note: self.eta_note.clone(),
            heartbeat_ms: now_ms,
        }
    }

    fn unconfigured_snapshot(&self, config: &AppConfig, now_ms: i64) -> DashboardSnapshot {
        DashboardSnapshot {
            configured: false,
            folder_reachable: false,
            folder_error: None,
            sync_dir: None,
            excel_filename: config.excel_filename(),
            excel_path: config.excel_path.clone(),
            excel_exists: false,
            excel_raw_locked: false,
            excel_lock_owner: None,
            now_ms,
            self_user: self.self_peer_view(config, now_ms),
            colleague: None,
            lock_holder_id: None,
            lock_holder_name: None,
            lock_acquired_ms: None,
            lock_holder_stale: false,
            incoming_request: None,
            outgoing_request: None,
            priority_handoff: None,
            ghost_lock_warning: None,
            activity_feed: vec![],
            simulation_active: self.simulation_active,
            tray_status: TrayStatus::Disconnected,
        }
    }
}

fn compute_tray_status(
    self_status: &PresenceStatus,
    lock: Option<&LockRecord>,
    self_id: &str,
    has_incoming_request: bool,
    handoff: Option<&PriorityHandoff>,
    now_ms: i64,
) -> TrayStatus {
    if has_incoming_request {
        return TrayStatus::ActionNeeded;
    }
    if let Some(h) = handoff {
        if h.reserved_for_id == self_id && now_ms < h.expires_ms {
            return TrayStatus::ActionNeeded;
        }
    }
    if *self_status != PresenceStatus::Idle {
        return TrayStatus::SelfInLog;
    }
    match lock {
        Some(l) if l.holder_id == self_id => TrayStatus::SelfInLog,
        Some(_) => TrayStatus::PeerInLog,
        None => TrayStatus::Available,
    }
}

fn content_hash(raw: &str) -> i64 {
    let mut hasher = DefaultHasher::new();
    raw.hash(&mut hasher);
    hasher.finish() as i64
}

/// True when an owner/display name refers to this person. Whole words only, so
/// "Emre" does not match "Emrehan". An exact match always counts; a name shorter
/// than three characters only matches exactly.
fn name_matches(owner: &str, name: &str) -> bool {
    let o = owner.trim().to_lowercase();
    let n = name.trim().to_lowercase();
    if o.is_empty() || n.is_empty() {
        return false;
    }
    if o == n {
        return true;
    }
    if n.chars().count() < 3 {
        return false;
    }
    let o_words: Vec<&str> = o.split_whitespace().collect();
    let n_words: Vec<&str> = n.split_whitespace().collect();
    !n_words.is_empty() && o_words.windows(n_words.len()).any(|w| w == n_words.as_slice())
}

fn sanitize_id(id: &str) -> String {
    id.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect()
}

fn acquire_lock_file(path: &Path, record: &LockRecord) -> Result<(), String> {
    let json = serde_json::to_string_pretty(record)
        .map_err(|e| format!("Kilit verisi oluşturulamadı: {e}"))?;
    // Write the full record to a temp file, then publish it with hard_link: the lock
    // appears complete or not at all, and hard_link fails if the lock already exists.
    let tmp = path.with_extension(format!("tmp.{}.{}", std::process::id(), Uuid::new_v4().simple()));
    fs::write(&tmp, &json).map_err(|e| format!("Kilit dosyası oluşturulamadı: {e}"))?;
    let linked = fs::hard_link(&tmp, path);
    let _ = fs::remove_file(&tmp);
    match linked {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            Err("LOG az önce başka biri tarafından kilitlendi.".to_string())
        }
        // Some network shares do not support hard links: fall back to exclusive create.
        Err(_) => {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(|e| {
                    if e.kind() == std::io::ErrorKind::AlreadyExists {
                        "LOG az önce başka biri tarafından kilitlendi.".to_string()
                    } else {
                        format!("Kilit dosyası oluşturulamadı: {e}")
                    }
                })?;
            file.write_all(json.as_bytes())
                .map_err(|e| format!("Kilit dosyasına yazılamadı: {e}"))
        }
    }
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| format!("JSON oluşturulamadı: {e}"))?;
    let tmp = path.with_extension(format!("tmp.{}.{}", std::process::id(), Uuid::new_v4().simple()));
    fs::write(&tmp, json).map_err(|e| format!("Dosyaya yazılamadı: {e}"))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Dosya güncellenemedi: {e}")
    })
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str::<T>(&text).ok()
}

fn read_all_presences(sync_dir: &Path, self_id: &str) -> Vec<UserPresence> {
    let mut items = Vec::new();
    let self_file = format!("presence_{}.json", sanitize_id(self_id));
    if let Ok(entries) = fs::read_dir(sync_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("presence_") && name.ends_with(".json") && name != self_file {
                if let Some(p) = read_json::<UserPresence>(&entry.path()) {
                    items.push(p);
                }
            }
        }
    }
    items
}

fn pick_primary_colleague(peers: &[UserPresence]) -> Option<UserPresence> {
    peers
        .iter()
        .max_by_key(|p| {
            let active_bonus = if p.status != PresenceStatus::Idle { 1_000_000_000_000i64 } else { 0 };
            active_bonus + p.heartbeat_ms
        })
        .cloned()
}

fn read_all_signals(sync_dir: &Path, self_id: &str, now_ms: i64) -> Vec<UserSignal> {
    let mut items = Vec::new();
    let self_file = format!("signal_{}.json", sanitize_id(self_id));
    if let Ok(entries) = fs::read_dir(sync_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("signal_") && name.ends_with(".json") && name != self_file {
                if let Some(s) = read_json::<UserSignal>(&entry.path()) {
                    if now_ms - s.created_ms <= SIGNAL_TTL_MS {
                        items.push(s);
                    }
                }
            }
        }
    }
    items.sort_by_key(|s| std::cmp::Reverse(s.created_ms));
    items
}

fn append_activity(
    sync_dir: &Path,
    actor_name: &str,
    kind: &str,
    detail: Option<String>,
    now_ms: i64,
) {
    let path = SyncEngine::activity_path(sync_dir);
    let event = ActivityEvent {
        id: Uuid::new_v4().to_string(),
        timestamp_ms: now_ms,
        actor_name: actor_name.to_string(),
        kind: kind.to_string(),
        detail,
    };
    let Ok(line) = serde_json::to_string(&event) else {
        return;
    };
    // Append only, so a concurrent writer's line is not overwritten by ours.
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{line}");
    }
    prune_activity(&path);
}

fn prune_activity(path: &Path) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let lines: Vec<&str> = text.lines().collect();
    if lines.len() <= ACTIVITY_PRUNE_AT {
        return;
    }
    let kept = lines[lines.len() - ACTIVITY_KEEP..].join("\n") + "\n";
    let tmp = path.with_extension(format!("tmp.{}.{}", std::process::id(), Uuid::new_v4().simple()));
    if fs::write(&tmp, kept).is_ok() && fs::rename(&tmp, path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

fn read_activity_feed(sync_dir: &Path, limit: usize) -> Vec<ActivityEvent> {
    let path = SyncEngine::activity_path(sync_dir);
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut items: Vec<ActivityEvent> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<ActivityEvent>(line).ok())
        .collect();
    items.reverse();
    items.truncate(limit);
    items
}

#[cfg(windows)]
fn hide_dir_windows(dir: &Path) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
    let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
    wide.push(0);
    unsafe {
        SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_HIDDEN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_setup() -> (PathBuf, AppConfig, AppConfig) {
        let dir = std::env::temp_dir().join(format!("log_sync_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let xlsx = dir.join("LOG.xlsx");
        fs::write(&xlsx, b"excel-bytes").unwrap();

        let cfg_a = AppConfig {
            user_id: "user-a".to_string(),
            display_name: "Emre".to_string(),
            excel_path: xlsx.to_string_lossy().to_string(),
            auto_detect_excel: false,
            ..Default::default()
        };
        let cfg_b = AppConfig {
            user_id: "user-b".to_string(),
            display_name: "Ahmet".to_string(),
            excel_path: xlsx.to_string_lossy().to_string(),
            auto_detect_excel: false,
            ..Default::default()
        };
        (dir, cfg_a, cfg_b)
    }

    #[test]
    fn atomic_lock_prevents_concurrent_entry() {
        let (dir, cfg_a, cfg_b) = test_setup();
        let mut eng_a = SyncEngine::new();
        let mut eng_b = SyncEngine::new();

        let snap_a = eng_a.enter_log(&cfg_a).unwrap();
        assert_eq!(snap_a.lock_holder_id.as_deref(), Some("user-a"));
        assert_eq!(snap_a.tray_status, TrayStatus::SelfInLog);

        let err_b = eng_b.enter_log(&cfg_b).unwrap_err();
        assert!(err_b.contains("Emre"));

        let snap_b = eng_b.tick(&cfg_b);
        assert_eq!(snap_b.tray_status, TrayStatus::PeerInLog);
        assert_eq!(snap_b.colleague.unwrap().display_name, "Emre");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn request_eta_and_priority_handoff_flow() {
        let (dir, cfg_a, cfg_b) = test_setup();
        let mut eng_a = SyncEngine::new();
        let mut eng_b = SyncEngine::new();

        eng_a.enter_log(&cfg_a).unwrap();
        let snap_b = eng_b
            .send_entry_request(&cfg_b, Some("Acil kontrol".to_string()))
            .unwrap();
        assert!(snap_b.outgoing_request.is_some());

        let snap_a = eng_a.tick(&cfg_a);
        assert_eq!(snap_a.tray_status, TrayStatus::ActionNeeded);
        let req = snap_a.incoming_request.unwrap();
        assert_eq!(req.sender_name, "Ahmet");
        assert_eq!(req.note.as_deref(), Some("Acil kontrol"));

        eng_a
            .respond_eta(&cfg_a, 5, Some(req.signal_id.clone()))
            .unwrap();
        let snap_b_after_eta = eng_b.tick(&cfg_b);
        let out = snap_b_after_eta.outgoing_request.unwrap();
        assert_eq!(out.peer_reply_kind, Some(SignalKind::EtaReply));
        assert!(out.eta_until_ms.is_some());

        // When Emre leaves while Ahmet is waiting, Ahmet gets a 45s priority handoff.
        eng_a.leave_log(&cfg_a).unwrap();
        let snap_b_ready = eng_b.tick(&cfg_b);
        assert!(snap_b_ready.priority_handoff.is_some());
        assert_eq!(snap_b_ready.tray_status, TrayStatus::ActionNeeded);

        // Emre cannot steal the turn during Ahmet's priority window.
        let steal_err = eng_a.enter_log(&cfg_a).unwrap_err();
        assert!(steal_err.contains("rezerve"));

        // Ahmet enters cleanly and clears the handoff.
        let final_b = eng_b.enter_log(&cfg_b).unwrap();
        assert_eq!(final_b.lock_holder_id.as_deref(), Some("user-b"));
        assert!(final_b.priority_handoff.is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ghost_lock_detected_when_excel_open_without_assistant_lock() {
        let (dir, cfg_a, _cfg_b) = test_setup();
        let lock_file = dir.join("~$LOG.xlsx");
        let mut bytes = vec![0u8; 165];
        bytes[0] = 5;
        bytes[1..6].copy_from_slice(b"Ahmet");
        fs::write(&lock_file, &bytes).unwrap();

        let mut eng_a = SyncEngine::new();
        // Even with auto_detect off, ghost lock warning surfaces after debounce!
        let _ = eng_a.tick_at(&cfg_a, 1_000);
        let snap = eng_a.tick_at(&cfg_a, 1_500);
        assert!(snap.ghost_lock_warning.is_some());
        assert!(snap.ghost_lock_warning.unwrap().contains("Ahmet"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn auto_detect_enters_and_releases_after_debounce() {
        let (dir, mut cfg_a, _) = test_setup();
        cfg_a.auto_detect_excel = true;
        cfg_a.display_name = "Emre".to_string();

        let lock_file = dir.join("~$LOG.xlsx");
        let mut bytes = vec![0u8; 165];
        bytes[0] = 4;
        bytes[1..5].copy_from_slice(b"Emre");
        fs::write(&lock_file, &bytes).unwrap();

        let mut eng_a = SyncEngine::new();
        let snap1 = eng_a.tick_at(&cfg_a, 1_000);
        assert_eq!(snap1.self_user.status, PresenceStatus::InLog);
        assert!(snap1.self_user.auto_detected);

        // Simulate Ctrl+S lock removal for 1.2s -> should NOT release yet!
        fs::remove_file(&lock_file).unwrap();
        let snap2 = eng_a.tick_at(&cfg_a, 2_200);
        assert_eq!(snap2.self_user.status, PresenceStatus::InLog);

        // Still within 2.8s debounce window at 4_000ms -> stays InLog
        let snap3 = eng_a.tick_at(&cfg_a, 4_000);
        assert_eq!(snap3.self_user.status, PresenceStatus::InLog);

        // After >= 2.8s without lock file (2_200 + 2_800 = 5_000) -> cleanly releases!
        let snap4 = eng_a.tick_at(&cfg_a, 5_000);
        assert_eq!(snap4.self_user.status, PresenceStatus::Idle);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn simulation_lifecycle_covers_enter_request_eta_leave_and_cleanup() {
        let (dir, cfg_a, _) = test_setup();
        let mut eng_a = SyncEngine::new();

        let snap = eng_a.sim_toggle(&cfg_a, true).unwrap();
        assert!(snap.simulation_active);
        assert_eq!(snap.colleague.as_ref().unwrap().user_id, SIM_PEER_ID);

        let snap = eng_a.sim_action(&cfg_a, "peer_enter").unwrap();
        assert_eq!(snap.lock_holder_id.as_deref(), Some(SIM_PEER_ID));
        assert_eq!(snap.tray_status, TrayStatus::PeerInLog);

        let snap = eng_a.send_entry_request(&cfg_a, Some("Kontrol".to_string())).unwrap();
        assert!(snap.outgoing_request.is_some());

        let snap = eng_a.sim_action(&cfg_a, "peer_eta5").unwrap();
        let out = snap.outgoing_request.unwrap();
        assert_eq!(out.peer_reply_kind, Some(SignalKind::EtaReply));
        assert!(out.eta_until_ms.is_some());

        let snap = eng_a.sim_action(&cfg_a, "peer_leave").unwrap();
        assert!(snap.lock_holder_id.is_none());
        assert!(snap.priority_handoff.is_some());
        assert_eq!(snap.tray_status, TrayStatus::ActionNeeded);

        let snap = eng_a.enter_log(&cfg_a).unwrap();
        assert_eq!(snap.lock_holder_id.as_deref(), Some("user-a"));

        let snap = eng_a.sim_action(&cfg_a, "peer_request").unwrap();
        assert!(snap.incoming_request.is_some());
        assert_eq!(snap.tray_status, TrayStatus::ActionNeeded);

        let snap = eng_a.sim_toggle(&cfg_a, false).unwrap();
        assert!(!snap.simulation_active);
        assert!(snap.colleague.is_none());
        assert!(snap.incoming_request.is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn force_release_rejects_online_holder_and_releases_stale_holder() {
        let (dir, cfg_a, cfg_b) = test_setup();
        let mut eng_a = SyncEngine::new();
        let mut eng_b = SyncEngine::new();

        eng_a.enter_log(&cfg_a).unwrap();
        let err = eng_b.force_release_stale_lock(&cfg_b).unwrap_err();
        assert!(err.contains("çevrimiçi"));

        // Peer observes the holder's heartbeat, then the heartbeat stays unchanged
        // for longer than HEARTBEAT_STALE_MS on our own clock.
        let t0 = SyncEngine::now_ms();
        eng_b.tick_at(&cfg_b, t0);
        let snap_b = eng_b
            .force_release_stale_lock_at(&cfg_b, t0 + HEARTBEAT_STALE_MS + 5_000)
            .unwrap();
        assert!(snap_b.lock_holder_id.is_none());
        assert_eq!(snap_b.tray_status, TrayStatus::Available);
        assert!(snap_b.activity_feed.iter().any(|e| e.kind == "force_released"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancel_entry_request_clears_outgoing_and_peer_incoming() {
        let (dir, cfg_a, cfg_b) = test_setup();
        let mut eng_a = SyncEngine::new();
        let mut eng_b = SyncEngine::new();

        eng_a.enter_log(&cfg_a).unwrap();
        let snap_b = eng_b
            .send_entry_request(&cfg_b, Some("Acil".to_string()))
            .unwrap();
        assert!(snap_b.outgoing_request.is_some());

        let snap_a = eng_a.tick(&cfg_a);
        assert!(snap_a.incoming_request.is_some());

        let snap_b_cancelled = eng_b.cancel_entry_request(&cfg_b).unwrap();
        assert!(snap_b_cancelled.outgoing_request.is_none());

        let snap_a_after = eng_a.tick(&cfg_a);
        assert!(snap_a_after.incoming_request.is_none());
        assert_eq!(snap_a_after.tray_status, TrayStatus::SelfInLog);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mark_leaving_now_notifies_peer_and_reverts_if_eta_expires_while_locked() {
        let (dir, cfg_a, cfg_b) = test_setup();
        let mut eng_a = SyncEngine::new();
        let mut eng_b = SyncEngine::new();

        eng_a.enter_log(&cfg_a).unwrap();
        let req = eng_b.send_entry_request(&cfg_b, None).unwrap();
        let sig_id = req.outgoing_request.unwrap().signal_id;

        let snap_a = eng_a.mark_leaving_now(&cfg_a, Some(sig_id)).unwrap();
        assert_eq!(snap_a.self_user.status, PresenceStatus::Leaving);
        assert!(snap_a.self_user.eta_until_ms.is_some());

        let snap_b = eng_b.tick(&cfg_b);
        let out = snap_b.outgoing_request.unwrap();
        assert_eq!(out.peer_reply_kind, Some(SignalKind::LeavingNow));

        // If ETA expires while user A still holds lock.json, status reverts to InLog
        let expired_ms = snap_a.self_user.eta_until_ms.unwrap() + 1_000;
        let snap_a_later = eng_a.tick_at(&cfg_a, expired_ms);
        assert_eq!(snap_a_later.self_user.status, PresenceStatus::InLog);
        assert!(snap_a_later.self_user.eta_until_ms.is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    fn setup() -> (PathBuf, AppConfig, AppConfig) {
        let dir = std::env::temp_dir().join(format!("log_audit_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let xlsx = dir.join("LOG.xlsx");
        fs::write(&xlsx, b"excel-bytes").unwrap();
        let mk = |id: &str, name: &str| AppConfig {
            user_id: id.to_string(),
            display_name: name.to_string(),
            excel_path: xlsx.to_string_lossy().to_string(),
            auto_detect_excel: false,
            ..Default::default()
        };
        (dir.clone(), mk("user-a", "Emre"), mk("user-b", "Ahmet"))
    }

    #[test]
    fn skewed_clock_holder_is_not_reported_stale_while_alive() {
        let (dir, cfg_a, cfg_b) = setup();
        let mut eng_a = SyncEngine::new();
        let mut eng_b = SyncEngine::new();
        eng_a.enter_log(&cfg_a).unwrap();
        let real = SyncEngine::now_ms();
        // Holder's clock is 60 s behind ours; it is alive and ticking every second.
        for k in 0..40i64 {
            let _ = eng_a.tick_at(&cfg_a, real - 60_000 + k * 1000);
            let snap = eng_b.tick_at(&cfg_b, real + k * 1000);
            assert!(!snap.lock_holder_stale, "live holder marked stale at k={k}");
            assert!(snap.colleague.as_ref().unwrap().online, "live colleague offline at k={k}");
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_lock_is_detected_by_unchanged_heartbeat_not_clock_difference() {
        let (dir, cfg_a, cfg_b) = setup();
        let mut eng_a = SyncEngine::new();
        let mut eng_b = SyncEngine::new();
        eng_a.enter_log(&cfg_a).unwrap();
        let t0 = SyncEngine::now_ms();
        eng_b.tick_at(&cfg_b, t0);
        assert!(eng_b.force_release_stale_lock_at(&cfg_b, t0 + 10_000).is_err());
        let snap = eng_b.force_release_stale_lock_at(&cfg_b, t0 + 23_000).unwrap();
        assert!(snap.lock_holder_id.is_none());
        assert!(snap.activity_feed.iter().any(|e| e.kind == "force_released"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_lock_file_is_removed_only_after_it_stays_unchanged() {
        let (dir, cfg_a, cfg_b) = setup();
        let sync_dir = cfg_a.resolve_sync_dir().unwrap();
        fs::create_dir_all(&sync_dir).unwrap();
        let lock_path = SyncEngine::lock_path(&sync_dir);
        fs::write(&lock_path, "{ trunca").unwrap();
        let mut eng_b = SyncEngine::new();
        let t0 = SyncEngine::now_ms();

        let snap = eng_b.tick_at(&cfg_b, t0);
        assert!(!snap.lock_holder_stale);
        eng_b.force_release_stale_lock_at(&cfg_b, t0 + 10_000).unwrap();
        assert!(lock_path.exists(), "removed too early");

        let snap = eng_b.tick_at(&cfg_b, t0 + 23_000);
        assert!(snap.lock_holder_stale);
        eng_b.force_release_stale_lock_at(&cfg_b, t0 + 23_000).unwrap();
        assert!(!lock_path.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shutdown_removes_presence_so_peer_sees_no_colleague() {
        let (dir, cfg_a, cfg_b) = setup();
        let mut eng_a = SyncEngine::new();
        let mut eng_b = SyncEngine::new();
        eng_a.enter_log(&cfg_a).unwrap();
        eng_a.tick(&cfg_a);
        assert!(eng_b.tick(&cfg_b).colleague.is_some());
        eng_a.shutdown_cleanup(&cfg_a);
        assert!(eng_b.tick(&cfg_b).colleague.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn name_match_uses_whole_words() {
        assert!(name_matches("Emre Yılmaz", "Emre"));
        assert!(name_matches("EMRE", "emre"));
        assert!(!name_matches("Emrehan", "Emre"));
        assert!(!name_matches("Sumru Ali", "Su"));
        assert!(name_matches("Su", "Su"));
        assert!(!name_matches("", "Emre"));
        assert!(!name_matches("Emre", ""));
    }

    #[test]
    fn excel_window_title_must_match_workbook_name() {
        use crate::excel_probe::window_title_matches_workbook as m;
        assert!(m("LOG.xlsx - Excel", "LOG.xlsx"));
        assert!(m("LOG.xlsx [Read-Only] - Excel", "LOG.xlsx"));
        assert!(m("LOG.xlsx [Compatibility Mode] - Excel", "LOG.xlsx"));
        assert!(!m("Blog.xlsx - Excel", "LOG.xlsx"));
        assert!(!m("Catalog - Excel", "LOG.xlsx"));
        assert!(!m("LOG.xlsx - Notepad", "LOG.xlsx"));
        assert!(!m("Excel", "LOG.xlsx"));
    }

    #[test]
    fn activity_log_stays_bounded_and_newest_first() {
        let dir = std::env::temp_dir().join(format!("log_act_{}", Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        for i in 0..600i64 {
            append_activity(&dir, "Emre", "entered", None, i);
        }
        let text = fs::read_to_string(SyncEngine::activity_path(&dir)).unwrap();
        assert!(text.lines().count() <= ACTIVITY_PRUNE_AT);
        let feed = read_activity_feed(&dir, 15);
        assert_eq!(feed.len(), 15);
        assert_eq!(feed[0].timestamp_ms, 599);
        let _ = fs::remove_dir_all(&dir);
    }
}
