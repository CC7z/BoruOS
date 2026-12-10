# Börü OS Tasarım Anayasası (Phase 2+)

Bu belge Börü OS'un tüm görsel katmanları (sistem kabuğu, paneller, BörüKontrols, Sistem Nabız, ArtCraft kapsayıcıları ve yardımcı araçlar) için bağlayıcı merkezi tasarım anayasasıdır.

- **Token kaynağı:** `/etc/boru-os/theme/design-tokens.json`
- **Stil kaynağı:** `/etc/boru-os/theme/boru-theme.css`
- **GTK3 / WebKitGTK çerçeve stili:** `/etc/boru-os/theme/boru-gtk3.css`

---

## 1. Renk Paleti

| Rol | Aydınlık Tema (Kum Beji) | Karanlık Tema (RAL 7016) | Kullanım Alanı |
| :--- | :--- | :--- | :--- |
| **Ana Zemin (Canvas)** | `#F2E6D8` (`rgb(242, 230, 216)`) | `#2B3033` (`rgb(43, 48, 51)`) | Deney sahnesi, ızgara arka planı |
| **Kart & Panel Yüzeyi** | `#FAF4EC` (`rgb(250, 244, 236)`) | `#383E42` (`rgb(56, 62, 66)`) | Üst bar, bilgi kartları, alt çekmeceler |
| **İkincil Yüzey / İnce Çizgi** | `#E5D5C3` (`rgb(229, 213, 195)`) | `#4A5156` (`rgb(74, 81, 86)`) | Buton çerçeveleri, ayırıcı çizgiler, inputlar |
| **Ana Metin & İkonlar** | `#2B3033` (`rgb(43, 48, 51)`) | `#F2E6D8` (`rgb(242, 230, 216)`) | Başlıklar, ölçüm değerleri, ana logo |
| **İkincil Metin** | `#636B70` (`rgb(99, 107, 112)`) | `#BDB3A7` (`rgb(189, 179, 167)`) | Açıklamalar, pasif sekme yazıları |

### Mat Durum Vurguları
- **Aydınlık:** `ok #2E5E4E`, `warn #8C5A2B`, `danger #8F342E`, `info #35536B`
- **Karanlık:** `ok #7FB39E`, `warn #D9A76A`, `danger #D97A73`, `info #88AEC7`

---

## 2. Tipografi, Gestalt ve Hareket Tokenları

- **Sans-Serif (Yerel Sistem):** `'IBM Plex Sans', 'Liberation Sans', 'DejaVu Sans', sans-serif` (`ttf-ibm-plex` paketi ile ISO'ya gömülüdür).
- **Monospace (Ölçüm & Komut):** `'JetBrains Mono', 'IBM Plex Mono', 'DejaVu Sans Mono', monospace` (`ttf-jetbrains-mono` ile gömülüdür, sayısal değerlerde `font-variant-numeric: tabular-nums` zorunludur).
- **Gestalt Boşluk Ölçeği:** `tight: 4px`, `related: 10px`, `group: 20px`, `section: 36px`, `viewport: 28px`.
- **Fiziksel Hareket Eğrileri:**
  - `--boru-ease-spring: cubic-bezier(0.22, 1.0, 0.36, 1.0)`
  - `--boru-ease-snap: cubic-bezier(0.34, 1.32, 0.64, 1.0)`
  - `--boru-ease-settle: cubic-bezier(0.16, 1.0, 0.3, 1.0)`

---

## 3. Kesin Kaçınılacak 12 Anti-Kalıp

1. **Gölge Yok:** `box-shadow` / `drop-shadow` yasaktır; ayrım yüzey rengi farkı ve 1px ince çizgilerle (`#E5D5C3` / `#4A5156`) kurulur.
2. **Varsayılan Web Fontları Yok:** Inter, Roboto, Open Sans, Plus Jakarta Sans kullanılmaz.
3. **Gradyan Geçişler Yok:** Arka planlarda ve butonlarda linear/radial gradyan kullanılmaz; tüm yüzeyler düz ve mattır.
4. **Bağlamsız Glassmorphism Yok:** Gerçek derinlik yoksa `backdrop-blur` ve yarı saydam kenarlık kullanılmaz.
5. **Tekdüze Font Ağırlıkları Yok:** Başlık (700), ölçüm (`tabular-nums` monospace 700), gövde (400) ve bölüm etiketi (700 uppercase tracked) arasında belirgin kontrast kurulur.
6. **Ezbere Matematiksel Boşluklar Yok:** Her bileşene sabit 16px/24px verilmez; Gestalt yakınlık ilkesi uygulanır.
7. **Klişe Bento Grid Yok:** İçerik akışına aykırı asimetrik kutucuk ızgaraları kurulmaz.
8. **Orantısız İkon Kullanımı Yok:** İkon yalnızca işlevsel yönlendirme gerektiğinde kullanılır.
9. **Kutu İçinde İkon (Icon-in-a-box) Yok:** Sol üst köşede yuvarlatılmış renkli kare içi ikon kalıbı kullanılmaz.
10. **Tutarsız İllüstrasyon Yok:** Çizgi kalınlığı ve paletle uyumsuz vektörler veya 3D soyut şekiller eklenmez.
11. **Sadece Happy Path Tasarımı Yok:** Uzun metin taşmaları, Empty State ve Error State tüm arayüzlerde ve CLI çıktılarında tasarlanır.
12. **Mekanik Mikro Etkileşimler Yok:** Yalnızca opaklık değişimi yerine yay/ivme karakterli `cubic-bezier` hareket tepkileri uygulanır.

---

## 4. Faz 3A Pencere Dekorasyon Kilidi (Ultra İnce Başlık Çubuğu & Yuvarlak Tuşlar)

- **Başlık Çubuğu Yüksekliği (`titlebarHeight`):** `20px` (Windows kalınlığının yarısı), tamamen düz, gölgesiz ve katman ayrımı yalnızca yüzey rengi + `1px` alt çizgi (`#E5D5C3` / `#4A5156`) ile sağlanır.
- **Pencere Kontrol Tuşları (`controlPosition: top-right`):** Sağ üst köşede soldan sağa **`14px × 14px` tam yuvarlak daireler** halinde yer alır:
  - **Küçült (`minimize`):** `#5E8B7E`
  - **Büyüt / Tam Ekran (`maximize`):** `#D49B35`
  - **Kapat (`close`):** `#C84B31`
- **Mikro Etkileşim:** Varsayılan durumda temiz mat daireler görünür; imleç üzerine geldiğinde fiziksel yay ivmesiyle (`cubic-bezier(0.34, 1.32, 0.64, 1.0)`) içlerinde ince geometrik simgeler (`−`, `□`, `×`) belirir.

