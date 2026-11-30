# LOG Assistant — Denetim Raporu (2026-11-30)

Kapsam: tüm kaynak dosyalar okundu (`src-tauri/src/*.rs`, `ui/*`, `scripts/test_ui.mjs`). Yedek: `../LOGAssistant-backup-2026-11-30`.
Doğrulama: `npm test` → 19/19 geçti. `node scripts/test_ui.mjs` → geçti. `cargo clippy` → 2 uyarı. `cargo check --target x86_64-pc-windows-msvc` (PATH'e `/opt/homebrew/opt/llvm/bin` eklenerek) → geçti.

## Hazır olanlar
- Rust testleri 19/19. UI testi (`scripts/test_ui.mjs`) DOM mock ile ayar, tema, toast, etkinlik, devir akışlarını test eder; Tauri arka ucunu ve gerçek Excel'i test etmez.
- Üretim kodunda `unwrap()` yok. 49 mutex `lock().unwrap()` var (zehirlenme dışında pratik risk düşük). Diğer tüm `unwrap()` çağrıları test kodunda (`sync_engine.rs:1168-1415`, `excel_probe.rs:313-344`). Tek `expect`: `lib.rs:1008`.
- UI'da kayıt/ağ verisi escape ediliyor: `app.js:41`, `app.js:423`.
- CSP tanımlı (`tauri.conf.json`, `security.csp`). Yetkiler dar (`src-tauri/capabilities/default.json`).
- Atomik yazma (tmp + rename): `sync_engine.rs:1047-1056`, `config.rs:99-112`.
- Windows hedefi derleniyor (`cargo check`, yukarıda).

## Bu oturumda düzeltildi
1. Bozuk `config.json` sessizce sıfırlanıyordu (`config.rs:82-97`; dosya `lib.rs:832`). Artık `config.json.corrupt.bak` olarak yedekleniyor. Test: `corrupt_config_is_backed_up_before_reset` (önce kırmızı, sonra yeşil).
2. Sürüm sabit koddu (`"1.0.0"`, 6 yer, `sync_engine.rs:364,653,698,728,760,802`). Artık `env!("CARGO_PKG_VERSION")`.

## Düzeltilmedi — sizin kararınız gerekiyor
A. **Saat kayması → iki kişi aynı Excel'de** — Yüksek. Kalp atışı zamanı karşı PC'nin yerel saatiyle yazılıyor (`sync_engine.rs:311`, `:364`). Diğer PC'de `now_ms - heartbeat_ms > 22_000` (`:377`, `:528`). Saat 22 sn'den fazla geride olan sahibinin taze kalbi "bayat" görünür; `force_release_stale_lock` (`:521-543`) canlı oturumu düşürür. Sonuç: iki kişi aynı LOG'da. Çözüm seçenekleri: dosya mtime'ı ya da tolerans.
B. **Kilit dosyası atomik değil** — Orta. `acquire_lock_file` önce boş dosya oluşturuyor (`create_new`, `sync_engine.rs:1031-1043`), sonra yazıyor. Arada çökme olursa boş `lock.json` kalır. `read_json` bunu `None` görür (`:1058-1061`); `release_lock_internal` dosyayı silmez (`:858`, `if let Some`); `force_release_stale_lock` de dönüp (`:525-527`) silmez; kimse alamaz (`:835`). Elle silinene kadar kilitli kalır. Çözüm: tmp'ye yaz, `fs::hard_link` ile oluştur; mevcut bozuk dosya için kurtarma.
C. **Kalp atışı yarış penceresi** — Düşük. `tick_at` kilidi adım 3'te okuyup adım 4'te yazıyor (`sync_engine.rs:~268`, `:313`). Ms düzeyinde pencere.
D. **Excel sahiplik eşleşmesi zayıf** — Orta. `excel_belongs_to_us` (`sync_engine.rs:911-929`) iki yönlü alt dize kıyaslıyor. Kısa ad (ör. "Su") birçok kişiyle eşleşir. Ayrıca yanlış negatif: Excel'deki ad OS adıyla hiç örtüşmezse otomatik algılama çalışmaz.
E. **Excel pencere başlığı eşleşmesi** — Orta (yalnız Windows). `excel_probe.rs` `check_local_excel_window_open`: dosya adı (uzantısız) + "excel" alt dizesi aranıyor. "Blog" içeren başka bir Excel dosyası "LOG" dosyasıyla eşleşir. Bu değer `sync_engine.rs:306` üzerinden otomatik çıkışı kontrol ediyor.
F. **Motor kilidi I/O sırasında tutuluyor** — Orta. Arka plan döngüsü `state.engine` kilidini `eng.tick` boyunca tutuyor (`lib.rs:786-787`). `tick` paylaşımlı klasöre ve Excel'e dokunuyor. Ağ yavaşsa tüm komutlar (`lib.rs:97-423`) bekler; UI donar.
G. **Çıkış temizliği yalnız "Çıkış" menüsünde** — Düşük. `shutdown_cleanup` yalnız tray "quit" (`lib.rs:930`). Oturum kapanması veya süreç öldürme kilidi bırakmaz; 22 sn sonra bayat olur, "zorla sıfırla" gerekir.
H. **Etkinlik günlüğü** — Düşük. `append_activity` tüm dosyayı yeniden yazıyor (`:1108-1135`). Eşzamanlı yazıda olay kaybolabilir. Boyut sınırlı (`:1123`, 40 satır).
I. **Test sinyali üretimde** — Düşük. `"test-signal"` dalları `lib.rs:276`, `:288`.

## İyileştirme fırsatları (kanıtlı)
- Clippy: `excel_probe.rs:159` `int_plus_one`; `excel_probe.rs:146` `chunks_exact` → `as_chunks`.
- Yeni test yok: Tauri arka ucu (`lib.rs`) test edilmiyor; `test_ui.mjs` gerçek IPC'yi çağırmıyor.
- `notify` kullanılıyor (`lib.rs:8`, `:762`); ölü bağımlılık değil.
- README (`README.md`) `LOG Assistant.exe` yazıyor; `dist/`'te `LOG-Assistant.exe` var. Kontrol edin.

## Doğrulanamadı / eksik
- Windows çalışma zamanı: yalnız derleme kontrolü. Kayıt defteri (`lib.rs`), pencere sayımı (`excel_probe.rs:176-195+`) ve gerçek Excel ile test edilmedi.
- `dist/LOG-Assistant.exe` eski. Yeni exe için Windows'ta `npm run build` gerekir.

## Tahmini emek (benim tahminim; kaynak değil)
| İş | Tek başına | Claude Code | Codex |
|---|---|---|---|
| A: saat kayması + test | 1 gün | 2-3 saat | 2-3 saat |
| B: atomik kilit + kurtarma + test | 0,5 gün | 1-2 saat | 1-2 saat |
| D+E: eşleşme sıkılaştırma + test | 0,5 gün | 1 saat | 1 saat |
| F: kilidi I/O dışında tutma | 1 gün | 2-3 saat | 3-4 saat |
| Windows el testi + derleme | 0,5 gün | 0,5 gün | 0,5 gün (donanım) |
