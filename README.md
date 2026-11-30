# LOG Assistant

Ortak bir ağ klasöründe veya uzak masaüstü sisteminde bulunan tek bir Excel dosyası (`LOG.xlsx` vb.) üzerinde iki kişinin çakışmadan, sırayla ve minimum uğraşla çalışması için geliştirilmiş sistem tepsisi (tray) koordinasyon uygulaması.

- **Excel dosyasına kesinlikle dokunmaz / değiştirmez.**
- **Sunucu, veritabanı, SharePoint veya abonelik gerektirmez.**
- Koordinasyon verileri yalnızca ikinizin yazma izni olan klasördeki gizli `.log-assistant` alt klasöründe tutulur.

## Öne Çıkan Özellikler
- **Otomatik Excel Kilidi Algılama (`~$` + İşletim Sistemi Kilit Kontrolü):** Excel'i açtığınızda otomatik olarak `LOG'da` durumuna geçer; `Ctrl+S` kaydetme sırasındaki anlık dalgalanmaları 2,8 saniyelik debounce ile filtreler ve Excel'i kapattığınızda kilidi otomatik bırakır.
- **Atomik Kilit ve Öncelikli Sıra Devri:** Aynı saniyede iki kişi giriş yapmaya çalışsa bile dosya sistemi düzeyinde atomik kilit (`CREATE_NEW`) çakışmayı önler. Sıradaki kişi beklerken içerideki kişi çıktığında, sıra **45 saniye** boyunca bekleyen kişi için rezerve edilir.
- **Gölge Kilit (Ghost Lock) Koruması:** Asistan kapalıyken biri doğrudan Excel'i açtıysa `~$` kilit dosyasından kullanıcı adını okuyarak sizi uyarır.
- **Sağ Alt Köşe Aksiyonlu Bildirim Kartı:** Giriş isteği geldiğinde tek tıkla **"Çıkıyorum"** veya **"5 dakika bekle"** yanıtı vermenizi sağlayan etkileşimli bildirim kartı açılır.
- **Tek Bilgisayarda Simülasyon Modu:** Ayarlar bölümündeki **Simülasyon Modu (Demo Arkadaş: Zeynep)** ile iki kişilik tüm senaryoları tek bilgisayarda anında test edebilirsiniz.

## Geliştirme ve Derleme

### Mac / Linux / Windows üzerinde çalıştırma ve test
```bash
npm test
npm run dev
```

### Windows için Taşınabilir `.exe` Derleme
Windows üzerinde (Rust + MSVC veya WebView2 yüklü sistemde):
```bash
npm run build
```
Çıktı `src-tauri/target/release/LOG Assistant.exe` (ve NSIS/MSI yükleyici) olarak oluşturulur.
