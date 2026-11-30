# LOG Assistant

Ortak bir ağ klasöründeki tek bir Excel dosyasını (`LOG.xlsx` vb.) iki kişinin çakışmadan, sırayla kullanması için geliştirilmiş Windows sistem tepsisi uygulaması.

- **Excel dosyasına dokunmaz.** Yalnızca Excel'in kilit dosyasını (`~$`) ve kendi koordinasyon verilerini okur.
- **Sunucu, veritabanı veya abonelik gerektirmez.** Koordinasyon verileri Excel ile aynı klasördeki gizli `.log-assistant` klasöründe tutulur.
- **Güncellemeler imzalıdır.** Uygulama yalnızca dijital imzası doğrulanan sürümleri kurar.

## Özellikler

- **Excel kilidi algılama:** Excel açılınca durum otomatik olarak "LOG'da" olur; kapanınca kilit bırakılır. Kayıt sırasındaki kısa kilit dalgalanmaları 2,8 sn süzülür.
- **Atomik kilit:** Kilit dosyası tam kayıt olarak yayımlanır; aynı anda iki kişi giremez.
- **Sıra devri:** Biri çıktığında sıra bekleyene 45 sn ayrılır.
- **Saat kayması toleransı:** Bir bilgisayarın saati diğerinden farklı olsa da canlı bir kullanıcı "çevrimdışı" veya kilit "bayat" görünmez. Bayatlık, kalp atışının yerel saatte değişmemesiyle ölçülür.
- **Ghost lock uyarısı:** Uygulama kapalıyken biri Excel'i açtıysa `~$` dosyasındaki kullanıcı adı gösterilir.
- **Güncelleme:** Başlangıçta ve 6 saatte bir denetlenir. Yeni sürüm bulununca bildirilir; kurulum yalnızca siz onayladığınızda başlar ve LOG içindeyken yapılmaz.
- **Simülasyon modu:** Tek bilgisayarda iki kişilik senaryoları test etmek için Ayarlar > Önizleme bölümü.

## Geliştirme

Gereksinimler: Node.js 22+, Rust (MSVC toolchain), Windows için WebView2.

```bash
npm install
npm test          # Rust testleri + arayüz testi
npm run dev       # geliştirme çalıştırma
```

Windows'ta kurulum paketi:

```bash
npm run build     # src-tauri/target/release/bundle/ altında NSIS ve MSI üretir
```

Güncelleme imzalı paket ürettiği için `npm run build` öncesinde özel anahtar gerekir:

```powershell
$env:TAURI_SIGNING_PRIVATE_KEY_PATH = "$HOME\.tauri\log-assistant.key"
```

## Güncelleme nasıl çalışır

1. Uygulama `https://github.com/mahammadosmanov/LOG-Assistant/releases/latest/download/latest.json` adresine bakar.
2. Daha yeni bir sürüm varsa Ayarlar'da ve ana ekranda bildirilir, sürüm notları gösterilir.
3. Kurulum yalnızca iki kez tıklayarak başlar. Paket, `src-tauri/tauri.conf.json` içindeki `plugins.updater.pubkey` ile imzası doğrulanmadan kurulmaz; imzasız veya değiştirilmiş paketler reddedilir.
4. Kurulum sonrası uygulama yeniden başlar.

Güncelleme yalnızca NSIS kurulum paketiyle yapılabilir. Kurulu olmayan (taşınabilir) çalıştırılabilir dosyalar kendini güncelleyemez.

## Sürüm yayınlama

1. `package.json`, `src-tauri/Cargo.toml` ve `src-tauri/tauri.conf.json` içindeki sürüm numarasını aynı yapın.
2. Değişiklikleri ana dala gönderin ve `vX.Y.Z` etiketi ekleyin.
3. GitHub Actions `Release` iş akışı paketi imzalar ve **taslak** sürüm oluşturur.
4. Taslağı kontrol edip **Publish** yapın. Uygulamalar yalnızca yayımlanmış en son sürümü görür.

Gerekli GitHub gizli anahtarı (bir kez, sizin tarafınızdan):

```bash
gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.tauri/log-assistant.key
```

Özel anahtarı kaybederseniz mevcut kurulumlar yeni sürümü kabul etmez. Anahtarı depoya koymayın; `.gitignore` `*.key` dosyalarını dışlar.

## Bilinen sınırlar

- Güncelleme adresi özel depoya işaret ediyorsa kurulu uygulamalar anonim olarak indiremez. Depo herkese açık olmalı veya güncellemeler ayrı bir herkese açık depoda yayımlanmalıdır.
- Windows dışında derleme ve çalıştırma test edilmedi; kayıt defteri ve pencere denetimi yalnızca Windows'ta çalışır.
- Kilit ve kalp atışı mantığı paylaşımlı ağ sürücüsüne bağlıdır. Ayrıntılar ve kalan riskler için [AUDIT.md](AUDIT.md) dosyasına bakın.
