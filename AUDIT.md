# LOG Assistant — Denetim ve Durum Raporu (2026-11-30)

Kapsam: tüm kaynak dosyalar okundu (`src-tauri/src/*.rs`, `ui/*`, `scripts/test_ui.mjs`, `.github/workflows/release.yml`).

## Doğrulama (bu sürüm)
- `cargo test`: 26/26 geçti.
- `node scripts/test_ui.mjs`: geçti.
- `cargo clippy --all-targets`: uyarı yok.
- Arayüz: Chrome DevTools ile 412×620 ölçüm ve ekran görüntüsü (ana ekran, istek, bayat kilit, bağlantı yok, ayarlar, güncelleme, bildirim penceresi; açık ve koyu tema).
- Windows derleme (`cargo check --target x86_64-pc-windows-msvc`, llvm-rc PATH'te): geçti. Güncelleyici `native-tls` (schannel) ile derleniyor; `ring` Windows grafiğinde yok. Gerçek çalışma zamanı ve CI henüz çalıştırılmadı.
- `impeccable detect` (ui/*): 0 bulgu. Kontrast, renkli gölge ve küçük metin bulguları düzeltildi.

## Düzeltilenler
| Kod | Sorun | Çözüm | Test |
|---|---|---|---|
| A | Saat kayması: canlı kullanıcı "çevrimdışı" veya kilit "bayat" görünebiliyordu; yanlış zorla sıfırlama iki kişinin aynı Excel'de olmasına yol açabiliyordu | Bayatlık, kalp atışı değerinin yerel saatte değişmemesiyle ölçülüyor (`observe`, `sync_engine.rs`) | `skewed_clock_holder_is_not_reported_stale_while_alive`, `stale_lock_is_detected_by_unchanged_heartbeat_not_clock_difference` |
| B | Kilit dosyası boş oluşturulup sonra yazılıyordu; çökmede kilit kalıcı olarak kilitleniyordu | Tam kayıt geçici dosyaya yazılıp `hard_link` ile yayımlanıyor; hard link desteklenmeyen paylaşımlarda eski yöntem yedek | mevcut `atomic_lock_prevents_concurrent_entry` |
| B2 | Bozuk kilit dosyası hiçbir zaman temizlenmiyordu | İçeriği 22 sn değişmeyen bozuk kilit "bayat" sayılır ve sıfırlanabilir | `corrupt_lock_file_is_removed_only_after_it_stays_unchanged` |
| C | Sahiplik kontrolü ile yazma arasında kilit devralınabiliyordu | Kalp atışı yazılmadan önce sahiplik yeniden okunuyor | dolaylı |
| D | Excel sahibi eşleşmesi alt dize ile yapılıyordu ("Su" herkesle eşleşirdi) | Tam kelime eşleşmesi (`name_matches`) | `name_match_uses_whole_words` |
| E | Pencere başlığı "log" + "excel" alt dizesiyle eşleşiyordu ("Blog", "Catalog") | Dosya adı tam eşleşmesi (`window_title_matches_workbook`) | `excel_window_title_must_match_workbook_name` |
| F | Excel/dosya sistemi yoklaması motor kilidi altında yapılıyordu; yavaş paylaşım tüm komutları dondururdu | Yoklama kilitten önce yapılıyor (`tick_with_probe`) | mevcut testler |
| G | Uygulama çıkışında (Cmd+Q, oturum kapatma) kilit bırakılmıyordu | `RunEvent::Exit` içinde `shutdown_cleanup` | `shutdown_removes_presence_so_peer_sees_no_colleague` |
| H | Etkinlik günlüğü tüm dosyayı yeniden yazıyordu; eşzamanlı yazımda kayıp olabilirdi | Yalnızca ekleme; 500 satırı geçince son 200'e kırpma | `activity_log_stays_bounded_and_newest_first` |
| I | Ayar dosyası bozuksa sessizce sıfırlanıyordu | `config.json.corrupt.bak` yedeği | `corrupt_config_is_backed_up_before_reset` |
| K | Clippy uyarıları (2) | Düzeltildi | clippy temiz |
| L | Sürüm sabit kodluydu | `CARGO_PKG_VERSION` | — |
| M | Güncelleme yoktu | Tauri güncelleyici (imza zorunlu), başlangıç ve 6 saatte bir denetim, kullanıcı onaylı kurulum, LOG içindeyken kurulum engeli | derleme + elle test gerekli |
| N | Arayüz: odak göstergesi yoktu, hareket azaltma desteği yoktu, bölüm başlıkları büyük harfli ve kicker gibiydi, buton metni kırılıyordu | Odak halkası, `prefers-reduced-motion`, cümle durumu başlıklar, `nowrap` | UI testi + ekran görüntüsü |
| O | Güncelleme bildirimi ve ayarlar paneli | Ana ekran bandı, Ayarlar > Uygulama güncellemesi | UI testi + ekran görüntüsü |
| P | Sürüm yayını elle yapılıyordu | `.github/workflows/release.yml`: yalnızca `v*` etiketi veya elle başlatma; imzalı, taslak sürüm | Henüz çalıştırılmadı |

## Hâlâ açık (bilerek yapılmadı)
1. **Paylaşımlı ağ I/O'su hâlâ motor kilidi altında:** `enter_log`, `leave_log`, `send_entry_request` gibi komutlar kilidi tutarak kilit dosyası yazar. Kilit dışına taşımak için ayrı bir tasarım gerekir.
2. **Yapısal yarış penceresi:** Kilit ve kalp atışı hâlâ dosya tabanlı; iki yazar aynı milisaniyede yazarsa son yazan kazanır (C ile daraltıldı, tamamen kapatılmadı).
3. **Excel ofis adı eşleşmesi:** Excel'deki kullanıcı adı OS adından farklıysa otomatik algılama çalışmaz (`excel_belongs_to_us`). Ayarlarda "Excel adı" alanı eklenebilir.
4. **Herkese açık depo kararı:** Güncelleme adresi özel depoya işaret ederse kurulu uygulamalar indiremez.
5. **Windows çalışma zamanı:** Kayıt defteri, pencere sayımı ve gerçek Excel ile el testi yapılmadı.
6. **Windows derleme doğrulaması:** Yukarıda; CI ile doğrulanmalı.
7. **Oturum kapatma:** Windows logoff ve görev sonlandırma durumunda kilit bırakılmaz; 22 sn sonra bayat olur ve diğer kullanıcı sıfırlayabilir. Doğrulanmadı.
8. **Test kapsamı:** Arayüz testi sahte DOM kullanır; Tauri IPC ve gerçek Excel test edilmez.
8. **`dist/LOG-Assistant.exe`:** Eski sürüm. Yeni paket için Windows'ta `npm run build` veya CI.

## Tahmini emek (kaynak değil, tahmin)
| İş | Solo | Claude Code | Codex |
|---|---|---|---|
| Lock I/O'sunu motor kilidi dışına taşıma | 1–2 gün | 3–5 saat | 3–5 saat |
| Ofis adı ayarı + test | 2 saat | 1 saat | 1 saat |
| Windows el testi (Excel, iki PC) | 0,5 gün | 0,5 gün | 0,5 gün |
| CI doğrulaması ve ilk sürüm | 2 saat | 1 saat | 1 saat |
