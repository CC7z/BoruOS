# Börü OS Tasarım Anayasası (v2.0 — Oxygen Labs Geometri + Kum Beji / RAL 7016)

Bu belge Börü OS'un tüm görsel katmanları (sistem kabuğu, paneller, BörüKontrols, yerel Rust/GTK4 ve Python/GTK4 uygulamalar, BörüStore, BörüFiles ve yardımcı araçlar) için bağlayıcı merkezi tasarım anayasasıdır.

- **Token kaynağı:** `/etc/boru-os/theme/design-tokens.json`
- **Stil kaynağı (Web/Shell):** `/etc/boru-os/theme/boru-theme.css`
- **GTK3 / WebKitGTK çerçeve stili:** `/etc/boru-os/theme/boru-gtk3.css`
- **Ortak Python GTK4 kütüphanesi:** `/usr/lib/boru-os/boru_ui/`
- **Ortak Rust GTK4 kütüphanesi:** `apps/boru-ui-rs/`
- **Gelecek kompozitör geçiş notları (Wayfire):** `notes/wayfire-migration.md`

### Görsel Dil Referansları (Form, Köşe Yumuşatma ve Şeffaflık Oranları)
Börü OS'un kendi renkleri, `0px` çerçevesizliği, gölgesiz/gradyansız yapısı ve özel seçici/slider kuralları **aynen korunurken**, dış kabuk saydamlığı, köşe yumuşatmaları ve bağlı aktif sol sekme geometrisi şu referansları izler:
- https://www.phoronix.net/image.php?id=2026&image=oxygen_labs_2
- https://www.phoronix.net/image.php?id=2026&image=oxygen_labs_1

---

## 1. Renk Paleti ve Şeffaflık Oranları

| Rol | Aydınlık Tema (Kum Beji) | Karanlık Tema (RAL 7016) | Kullanım Alanı |
| :--- | :--- | :--- | :--- |
| **Ana Zemin (Canvas)** | `#F2E6D8` (`rgb(242, 230, 216)`) | `#2B3033` (`rgb(43, 48, 51)`) | Sayfa içi kart yüzeyi ve ana zemin |
| **Yarı Saydam Kabuk & Sol Panel (`82%`)** | `rgba(242, 230, 216, 0.82)` | `rgba(43, 48, 51, 0.82)` | Dış pencere kabuğu, 20px başlık çubuğu, sol menü |
| **Kart & Panel Yüzeyi** | `#FAF4EC` (`rgb(250, 244, 236)`) | `#383E42` (`rgb(56, 62, 66)`) | Standart kartlar, üst bar, çekmeceler |
| **Yüzen İçerik Sayfası (`96%`)** | `rgba(250, 244, 236, 0.96)` | `rgba(56, 62, 66, 0.96)` | Sağdaki `20px` yuvarlatılmış ana çalışma sayfası (`.boru-sheet`) |
| **Giriş Kutusu / Kapsül** | `#E8DAC9` (`rgb(232, 218, 201)`) | `#31373B` (`rgb(49, 55, 59)`) | Giriş kutuları, slider yolu, pasif kapsüller |
| **Ana Metin & İkonlar** | `#2B3033` (`rgb(43, 48, 51)`) | `#F2E6D8` (`rgb(242, 230, 216)`) | Başlıklar, ölçüm değerleri, ana logo |
| **İkincil Metin** | `#5C6368` (`rgb(92, 99, 104)`) | `#BDB3A7` (`rgb(189, 179, 167)`) | Açıklamalar, pasif sekme yazıları |

### Mat Durum Vurguları
- **Aydınlık:** `ok #2E5E4E`, `warn #8C5A2B`, `danger #8F342E`, `info #35536B`
- **Karanlık:** `ok #7FB39E`, `warn #D9A76A`, `danger #D97A73`, `info #88AEC7`

> **Not:** Pencere kabuğu saydamlığı saf mat alfa (`shellAlpha: 0.82`, `sheetAlpha: 0.96`) ile kurulur. Arka plan bulanıklığı kompozitör düzeyinde **Wayfire** geçişinde eklenecektir (`notes/wayfire-migration.md`); uygulama CSS dosyalarında `backdrop-filter` / `backdrop-blur` kullanılmaz.

---

## 2. Tipografi, Gestalt, Köşe Yumuşatmaları ve Hareket

- **Sans-Serif (Yerel Sistem):** `'IBM Plex Sans', 'Liberation Sans', 'DejaVu Sans', sans-serif` (`ttf-ibm-plex`).
- **Monospace (Ölçüm & Komut):** `'JetBrains Mono', 'IBM Plex Mono', 'DejaVu Sans Mono', monospace` (`ttf-jetbrains-mono`, sayısal değerlerde `font-variant-numeric: tabular-nums` zorunludur).
- **Gestalt Boşluk Ölçeği:** `tight: 4px`, `related: 10px`, `group: 20px`, `section: 36px`, `viewport: 28px`.
- **Katman Ayrımı & v2.0 Köşe Yumuşatma:** Tüm bileşenler **`0px` çerçevesiz (`border: none`)** tasarlanır:
  - Dış pencere ve yüzen içerik sayfası (`.boru-sheet`): **`20px`**
  - Sayfa içi kartlar (`.boru-card`, `.boru-store-card`, `.boru-store-hero`): **`16px`**
  - Satırlar ve giriş kutuları: **`12px`**
  - Küçük rozetler / geriye dönük uyumlu yüzeyler: **`10px`** / **`8px`**
  - Butonlar, kapsüller, sekmeler, segment seçiciler, anahtarlar ve sliderlar: **`9999px`** (tam kapsül)
- **Bağlı Aktif Sol Sekme (Oxygen Labs Referans 2):** Sol yarı saydam paneldeki aktif öğe, sağdaki `20px` içerik sayfasının yüzey rengini alır (`border-radius: 9999px 0px 0px 9999px`, `margin-right: 0px`) ve ana içerik sayfasıyla kesintisiz birleşir.
- **Fiziksel Hareket Eğrileri:**
  - `--boru-ease-spring: cubic-bezier(0.22, 1.0, 0.36, 1.0)`
  - `--boru-ease-snap: cubic-bezier(0.34, 1.32, 0.64, 1.0)`
  - `--boru-ease-settle: cubic-bezier(0.16, 1.0, 0.3, 1.0)`

---

## 3. Özel Börü OS Slider ve Seçici Kuralları

1. **`12px` Düğmesiz Kapsül Bar Slider:** İnce çizgi üzerinde büyük yuvarlak topuz (knob) **KESİNLİKLE yasaktır**. Slider `12px` yüksekliğinde, `9999px` tam kapsül, `0px` kenarlıksız düz mat dolgu çubuğudur (`input` oluk + `accent` dolgu); seçici ucunda daire bulunmaz (`scale slider` şeffaf `0px × 0px`).
2. **Düz Mat Kapsül Seçiciler ve Anahtarlar:** Segmentli seçiciler, sekmeler, filtre hapları ve `switch` anahtarları `9999px` tam kapsüldür ve durumu yalnızca **düz mat dolgu rengi değişimi** ile gösterir (kenarlık, parlama, gölge, gradyan yok).

---

## 4. Kesin Kaçınılacak 12 Anti-Kalıp

1. **Gölge ve Çerçeve Kirliliği Yok:** `box-shadow` / `drop-shadow` ve `1px` çerçeve kenarlıkları yasaktır.
2. **Varsayılan Web Fontları Yok:** Inter, Roboto, Open Sans, Plus Jakarta Sans kullanılmaz.
3. **Gradyan Geçişler Yok:** Arka planlarda ve butonlarda linear/radial gradyan kullanılmaz; tüm yüzeyler düz ve mattır.
4. **Bağlamsız Glassmorphism Yok:** Uygulama CSS'inde `backdrop-blur` ve yarı saydam kenarlık kullanılmaz.
5. **Tekdüze Font Ağırlıkları Yok:** Başlık (700), ölçüm (`tabular-nums` monospace 700), gövde (400) ve bölüm etiketi (700 uppercase tracked) arasında belirgin kontrast kurulur.
6. **Ezbere Matematiksel Boşluklar Yok:** Gestalt yakınlık ilkesi uygulanır.
7. **Klişe Bento Grid Yok:** İçerik akışına aykırı asimetrik kutucuk ızgaraları kurulmaz.
8. **Orantısız İkon Kullanımı Yok:** İkon yalnızca işlevsel yönlendirme gerektiğinde kullanılır.
9. **Kutu İçinde İkon (Icon-in-a-box) Yok:** Sol üst köşede yuvarlatılmış renkli kare içi ikon kalıbı kullanılmaz.
10. **Tutarsız İllüstrasyon Yok:** Çizgi kalınlığı ve paletle uyumsuz vektörler veya 3D soyut şekiller eklenmez.
11. **Sadece Happy Path Tasarımı Yok:** Uzun metin taşmaları, Empty State ve Error State tüm arayüzlerde tasarlanır.
12. **Mekanik Mikro Etkileşimler Yok:** Yalnızca opaklık değişimi yerine yay/ivme karakterli `cubic-bezier` hareket tepkileri uygulanır.

---

## 5. Pencere Dekorasyon Kilidi (Ultra İnce Başlık Çubuğu & Yuvarlak Tuşlar)

- **Başlık Çubuğu Yüksekliği (`titlebarHeight`):** `20px`, tamamen düz, gölgesiz, `0px` çerçevesiz ve yarı saydam kabuğa bitişiktir.
- **Pencere Kontrol Tuşları (`controlPosition: top-right`):** Sağ üst köşede soldan sağa **`14px × 14px` tam yuvarlak daireler**:
  - **Küçült (`minimize`):** `#5E8B7E`
  - **Büyüt / Tam Ekran (`maximize`):** `#D49B35`
  - **Kapat (`close`):** `#C84B31`
- **Mikro Etkileşim:** Varsayılan durumda temiz mat daireler görünür; imleç üzerine geldiğinde fiziksel yay ivmesiyle (`cubic-bezier(0.34, 1.32, 0.64, 1.0)`) içlerinde ince geometrik simgeler (`−`, `□`, `×`) belirir.
