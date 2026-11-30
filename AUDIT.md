# LOG Assistant — Audit and Status Report (2026-11-30)

Scope: all source files were read (`src-tauri/src/*.rs`, `ui/*`, `scripts/test_ui.mjs`, `.github/workflows/release.yml`).

## Verification (this revision)
- `cargo test`: 26/26 passed.
- `node scripts/test_ui.mjs`: passed.
- `cargo clippy --all-targets`: no warnings.
- UI: measured and screenshot in headless Chrome at 412×620 (main, request, stale, disconnected, settings, update, notification window; light and dark).
- `impeccable detect` on `ui/*`: 0 findings.
- Windows compile (`cargo check --target x86_64-pc-windows-msvc`, llvm-rc on PATH): passed. The updater uses `native-tls` (schannel), so `ring` is not in the Windows graph.
- Not yet run: Windows runtime, the release workflow in CI.

## Fixed
| ID | Problem | Fix | Test |
|---|---|---|---|
| A | Clock skew: a live user could appear offline, or a live lock could look stale, so force-release could take over an active session | Staleness = heartbeat value unchanged for 22 s on the local clock (`observe`) | `skewed_clock_holder_is_not_reported_stale_while_alive`, `stale_lock_is_detected_by_unchanged_heartbeat_not_clock_difference` |
| B | Lock file was created empty then written; a crash left a permanently locked, unreadable lock | Full record written to a temp file and published with `hard_link`; fallback to exclusive create on shares without hard links | existing `atomic_lock_prevents_concurrent_entry` |
| B2 | A corrupt lock file was never removed | Unparseable lock is stale once unchanged for 22 s; can be reset | `corrupt_lock_file_is_removed_only_after_it_stays_unchanged` |
| C | Owner check and heartbeat write were separated; a lock could be re-created after a takeover | Ownership re-read before writing the heartbeat | indirect |
| D | Owner matching by substring ("Su" matched everyone) | Whole-word matching (`name_matches`) | `name_match_uses_whole_words` |
| E | Window title matching by substring ("Blog", "Catalog" matched "LOG") | Exact workbook name in the title (`window_title_matches_workbook`) | `excel_window_title_must_match_workbook_name` |
| F | Excel and file-system probing ran while holding the engine lock; a slow share froze all commands | Probe runs before taking the lock (`tick_with_probe`) | existing tests |
| G | Leaving via the tray did not clear presence for peers on app exit | `RunEvent::Exit` calls `shutdown_cleanup`; presence file removed | `shutdown_removes_presence_so_peer_sees_no_colleague` (function level) |
| H | Activity log rewritten whole on every event; concurrent writes could lose events | Append-only; pruned to the newest 200 lines past 500 | `activity_log_stays_bounded_and_newest_first` |
| I | Unreadable config silently reset | Backed up to `config.json.corrupt.bak` | `corrupt_config_is_backed_up_before_reset` |
| K | Two clippy warnings | Fixed | clippy clean |
| L | Hard-coded version string | `CARGO_PKG_VERSION` | — |
| M | No update mechanism | Tauri updater with embedded public key (signature always verified); checks at startup and every 6 h; install only on explicit two-click confirm; refused while inside LOG | build + manual test needed |
| N | UI: no focus ring, no reduced-motion support, uppercase section labels, wrapping buttons, low contrast, glow shadows, 11.5 px text | Fixed; detector clean | UI test + screenshots |
| O | No update notice or settings panel | Main-screen banner and Settings > Application update | UI test + screenshots |
| P | Manual release process | `.github/workflows/release.yml`: runs on `v*` tags or manually; signed draft release | not yet run |

## Open
1. **Shared-folder I/O still under the engine lock.** Commands such as `enter_log`, `leave_log` and `send_entry_request` write to the share while holding the lock. Moving this out needs a separate design.
2. **Race window remains.** Lock and heartbeat are file-based; if two writers act in the same millisecond, the last write wins. C narrows this but does not close it.
3. **Office name matching.** If the name Excel records differs from the OS user name, auto-detection will not match. A setting for the Excel name is a candidate fix.
4. **Logoff and forced termination are not verified.** A lock is released only on tray quit or app exit; otherwise it goes stale after 22 s and can be reset by the other user.
5. **Windows runtime not tested.** Registry autostart, Excel window detection and real Excel behaviour need a manual test on two PCs.
6. **CI not run.** The release workflow has not been executed.
7. **Test coverage.** The UI test uses a fake DOM. Tauri IPC and real Excel are not exercised.
8. **Old binary.** `dist/LOG-Assistant.exe` is from an earlier version; it is not in the repository. Build a new one with `npm run build` or CI.

## Effort estimates (estimates, not sourced)
| Task | Solo | Claude Code | Codex |
|---|---|---|---|
| Move shared-folder I/O out of the engine lock | 1–2 days | 3–5 h | 3–5 h |
| Office-name setting + tests | 2 h | 1 h | 1 h |
| Two-PC Windows manual test | 0.5 day | 0.5 day | 0.5 day |
| First CI run and release | 2 h | 1 h | 1 h |
