use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Default)]
pub struct ExcelProbeResult {
    pub excel_exists: bool,
    pub lock_file_present: bool,
    pub lock_owner_name: Option<String>,
    pub os_write_locked: bool,
    pub local_excel_window_open: bool,
    pub lock_file_mtime_ms: Option<i64>,
}

impl ExcelProbeResult {
    pub fn raw_locked(&self) -> bool {
        self.lock_file_present || self.os_write_locked
    }
}

/// Stabilizes raw file-lock checks so Excel's transient `Ctrl+S` save swaps
/// do not emit false exit/close transitions.
#[derive(Debug, Clone)]
pub struct LockDebouncer {
    stabilized_locked: bool,
    pending_unlock_since_ms: Option<i64>,
    unlock_debounce_ms: i64,
}

impl LockDebouncer {
    pub fn new(unlock_debounce_ms: i64) -> Self {
        Self {
            stabilized_locked: false,
            pending_unlock_since_ms: None,
            unlock_debounce_ms,
        }
    }

    pub fn update(&mut self, raw_locked: bool, now_ms: i64) -> bool {
        if raw_locked {
            self.stabilized_locked = true;
            self.pending_unlock_since_ms = None;
        } else if self.stabilized_locked {
            match self.pending_unlock_since_ms {
                None => {
                    self.pending_unlock_since_ms = Some(now_ms);
                }
                Some(started) if now_ms - started >= self.unlock_debounce_ms => {
                    self.stabilized_locked = false;
                    self.pending_unlock_since_ms = None;
                }
                Some(_) => {}
            }
        }
        self.stabilized_locked
    }

    pub fn is_locked(&self) -> bool {
        self.stabilized_locked
    }
}

pub fn probe_excel(excel_path: &Path) -> ExcelProbeResult {
    let excel_exists = excel_path.exists();
    if !excel_exists {
        return ExcelProbeResult::default();
    }

    let lock_file = find_excel_lock_file(excel_path);
    let (lock_file_present, lock_owner_name, lock_file_mtime_ms) = match lock_file {
        Some(path) => {
            let owner = fs::read(&path)
                .ok()
                .and_then(|bytes| parse_excel_lock_owner(&bytes));
            let mtime = fs::metadata(&path)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64);
            (true, owner, mtime)
        }
        None => (false, None, None),
    };

    let os_write_locked = check_os_file_locked(excel_path);
    let local_excel_window_open = check_local_excel_window_open(excel_path);

    ExcelProbeResult {
        excel_exists,
        lock_file_present,
        lock_owner_name,
        os_write_locked,
        local_excel_window_open,
        lock_file_mtime_ms,
    }
}

pub fn find_excel_lock_file(excel_path: &Path) -> Option<PathBuf> {
    let parent = excel_path.parent()?;
    let filename = excel_path.file_name()?.to_str()?;
    let direct = parent.join(format!("~${filename}"));
    if direct.exists() {
        return Some(direct);
    }

    // Legacy .xls sometimes strips up to 2 leading chars after `~$`.
    let ext = excel_path.extension().and_then(|e| e.to_str()).unwrap_or("");
    let stem = excel_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if stem.len() >= 4 && !ext.is_empty() {
        let ext_suffix = format!(".{ext}");
        if let Ok(entries) = fs::read_dir(parent) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if let Some(rest) = name.strip_prefix("~$") {
                    if let Some(rest_stem) = rest.strip_suffix(&ext_suffix) {
                        let diff = stem.len().saturating_sub(rest_stem.len());
                        if rest_stem.len() >= 2
                            && stem.len() >= rest_stem.len()
                            && diff <= 2
                            && stem.ends_with(rest_stem)
                        {
                            return Some(entry.path());
                        }
                    }
                }
            }
        }
    }
    None
}

/// Parses Microsoft Excel's `~$<name>.xlsx` owner lock file.
/// Byte 0 stores the ANSI length `n`, followed by `n` ANSI bytes, then optional UTF-16LE data.
pub fn parse_excel_lock_owner(bytes: &[u8]) -> Option<String> {
    if bytes.len() < 2 {
        return None;
    }

    // Try UTF-16LE block if present (Excel modern formats store length at byte 54 or 0x36).
    if bytes.len() >= 56 {
        let len_u16 = bytes[54] as usize;
        let start = 55;
        let end = start + len_u16 * 2;
        if len_u16 > 0 && len_u16 <= 52 && end <= bytes.len() {
            let units: Vec<u16> = bytes[start..end]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            if let Ok(s) = String::from_utf16(&units) {
                let cleaned = s.trim_matches('\0').trim().to_string();
                if !cleaned.is_empty() && cleaned.chars().all(|c| !c.is_control()) {
                    return Some(cleaned);
                }
            }
        }
    }

    let ansi_len = bytes[0] as usize;
    if ansi_len > 0 && ansi_len <= 52 && ansi_len < bytes.len() {
        let slice = &bytes[1..1 + ansi_len];
        let s: String = slice
            .iter()
            .copied()
            .take_while(|&b| b != 0)
            .map(|b| b as char)
            .collect();
        let cleaned = s.trim().to_string();
        if !cleaned.is_empty() && cleaned.chars().all(|c| !c.is_control()) {
            return Some(cleaned);
        }
    }

    None
}

#[cfg(windows)]
fn check_os_file_locked(excel_path: &Path) -> bool {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_NONE: u32 = 0;

    // Non-destructive read-only probe with exclusive share mode:
    // never modifies file bytes or timestamps, returns SharingViolation if Excel holds it open.
    match OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_NONE)
        .open(excel_path)
    {
        Ok(_) => false,
        Err(e) => matches!(
            e.raw_os_error(),
            Some(32) | Some(33) // ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION
        ),
    }
}

#[cfg(not(windows))]
fn check_os_file_locked(_excel_path: &Path) -> bool {
    // Non-Windows hosts rely on the ~$ lock file + debouncer.
    false
}

/// True when a window title belongs to this workbook. Excel titles look like
/// "LOG.xlsx - Excel" or "LOG.xlsx [Read-Only] - Excel". Exact file name only, so
/// "Blog.xlsx" does not match "LOG.xlsx".
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn window_title_matches_workbook(title: &str, filename: &str) -> bool {
    let t = title.trim().to_lowercase();
    let f = filename.trim().to_lowercase();
    if f.is_empty() || !t.ends_with("excel") {
        return false;
    }
    let head = t.trim_end_matches("excel").trim_end_matches(['-', ' ']).trim();
    let base = match head.find(" [") {
        Some(i) => head[..i].trim(),
        None => head,
    };
    base == f
}

#[cfg(windows)]
fn check_local_excel_window_open(excel_path: &Path) -> bool {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextLengthW, GetWindowTextW, IsWindowVisible,
    };

    let Some(filename) = excel_path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if filename.trim().is_empty() {
        return false;
    }

    struct SearchState {
        needle: String,
        found: bool,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam as *mut SearchState);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 || len > 512 {
            return 1;
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if copied > 0 {
            let title = OsString::from_wide(&buf[..copied as usize]).to_string_lossy().to_string();
            if window_title_matches_workbook(&title, &state.needle) {
                state.found = true;
                return 0;
            }
        }
        1
    }

    let mut state = SearchState {
        needle: filename.to_string(),
        found: false,
    };
    unsafe {
        EnumWindows(Some(enum_cb), &mut state as *mut SearchState as LPARAM);
    }
    state.found
}

#[cfg(not(windows))]
fn check_local_excel_window_open(_excel_path: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ansi_lock_owner() {
        let mut bytes = vec![0u8; 165];
        let name = b"Ahmet Yilmaz";
        bytes[0] = name.len() as u8;
        bytes[1..1 + name.len()].copy_from_slice(name);
        assert_eq!(
            parse_excel_lock_owner(&bytes).as_deref(),
            Some("Ahmet Yilmaz")
        );
    }

    #[test]
    fn parses_utf16_lock_owner_when_present() {
        let mut bytes = vec![0u8; 165];
        bytes[0] = 3;
        bytes[1..4].copy_from_slice(b"Ali");
        let u16_name: Vec<u16> = "Çağrı".encode_utf16().collect();
        bytes[54] = u16_name.len() as u8;
        for (i, unit) in u16_name.iter().enumerate() {
            let le = unit.to_le_bytes();
            bytes[55 + i * 2] = le[0];
            bytes[56 + i * 2] = le[1];
        }
        assert_eq!(parse_excel_lock_owner(&bytes).as_deref(), Some("Çağrı"));
    }

    #[test]
    fn debouncer_ignores_brief_ctrl_s_flicker() {
        let mut d = LockDebouncer::new(2800);
        assert!(d.update(true, 1000));
        // Simulates Ctrl+S temporary lock release for 1.5s
        assert!(d.update(false, 1500));
        assert!(d.update(false, 3000));
        // Lock returns before 2.8s passes
        assert!(d.update(true, 3500));
        // Now genuinely closes for >= 2.8s
        assert!(d.update(false, 4000));
        assert!(d.update(false, 6799));
        assert!(!d.update(false, 6800));
    }

    #[test]
    fn finds_tilde_lock_file() {
        let dir = std::env::temp_dir().join(format!("log_probe_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let xlsx = dir.join("Gunluk_LOG.xlsx");
        let lock = dir.join("~$Gunluk_LOG.xlsx");
        fs::write(&xlsx, b"dummy").unwrap();
        let mut bytes = vec![0u8; 165];
        bytes[0] = 5;
        bytes[1..6].copy_from_slice(b"Demir");
        fs::write(&lock, &bytes).unwrap();

        let result = probe_excel(&xlsx);
        assert!(result.excel_exists);
        assert!(result.lock_file_present);
        assert_eq!(result.lock_owner_name.as_deref(), Some("Demir"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ignores_unrelated_short_lock_file_and_matches_two_char_stripped_legacy_lock() {
        let dir = std::env::temp_dir().join(format!("log_probe_legacy_{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let data_xlsx = dir.join("data.xlsx");
        let unrelated_lock = dir.join("~$a.xlsx");
        fs::write(&data_xlsx, b"dummy").unwrap();
        fs::write(&unrelated_lock, b"\x04User").unwrap();

        assert_eq!(find_excel_lock_file(&data_xlsx), None);

        let long_xlsx = dir.join("Gunluk_LOG.xlsx");
        let legacy_lock = dir.join("~$nluk_LOG.xlsx");
        fs::write(&long_xlsx, b"dummy").unwrap();
        fs::write(&legacy_lock, b"\x04User").unwrap();

        assert_eq!(find_excel_lock_file(&long_xlsx), Some(legacy_lock));

        let _ = fs::remove_dir_all(&dir);
    }
}
