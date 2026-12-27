# BörüOS sistem testleri · 27 Aralık 2026

Başlangıç sürümü `9b06ccb` üzerinde Cargo 139 test çalıştırdı. 137 test geçti. Önceki sohbetin 153 testlik çalışmasına ait ek dosyalar bu kopyada bulunamadı. Bu dalda 14 yeni test var. Son koşuda **153 test geçti**, atlanan test yok. Clippy, projenin katı ayarlarıyla başarılı oldu. C derlemesi VTE’nin artık önerilmeyen API’leri için uyarı veriyor.

## Doğrulanan davranışlar

- **Güç yönetimi.** İlk koşuda `hardstop --dry-run` yanlış parolayı kabul etti. Börü artık PAM’den boş parolaları reddetmesini istiyor ve gizli parola istemi olmadan verilen başarı yanıtını kabul etmiyor. Özel test parolası kontrolü kaldırıldı. Test sırasında gerçek kapatma komutu çalıştırılmadı.
- **GTK 4.** 25 uygulamanın her biri açık ve koyu temada pencere açtı. 50 görüntünün içeriği ve iki modun parlaklık farkı denetlendi. Terminal sekme açılışındaki odak değişimi sırasında çöküyordu. Odak işleyicisi GTK olay döngüsüne ertelendi.
- **Firefox ESR 153.5.1.** Her temada iki yerel sayfa tek pencere kimliğini paylaştı. Üçüncü sayfa ayrı bir pencere kimliği aldı. Seçili sekme metni ve pencere düğmeleri görsel olarak kontrol edildi.
- **Paneller.** Gerçek IPC istemcisi, yerel bir test soketi ve iki panelin JavaScript ifadeleriyle dört senaryo geçti. Üst panelin ayırdığı alan, normal görünümde, tam ekranda, çalışma alanı değişince ve pencere küçültülünce sol panelin üst boşluğuyla eşleşti.
- **Mağaza.** Çevrimdışı kapaklar ve tema ayrımı, önbellek sınırı, bilinen ve bilinmeyen indirme boyutları ile doğrulama evreleri sınandı. Proton-GE indirme düğmesi artık ilerleme bilgisini gösteriyor. Gerçek bir Proton-GE paketi indirilmedi.
- **Uyumluluk.** Waydroid liste ayrıştırması ve başlatma komutları, Wine ve umu için dosya yolları, parametreler ve prefix planları sınandı. BörüKöprü’nün yerel HTTPS/WSS ve sertifika sabitleme testleri geçti.

## Komut süreleri

Debian 13, Rust 1.101.0, GTK 4.18.6, 4 işlemci çekirdeği kotası ve 16 GiB bellek sınırı. Her hücre, var olan debug derlemesinden art arda başlatılan beş ayrı sürecin milisaniye cinsinden ortanca duvar saati süresidir. Disk önbelleği boşaltılmadı. Bu ölçümler masaüstünün önyükleme süresini veya pencerenin çizilme süresini kapsamıyor.

| Program | --help (ms) | --check (ms) |
| --- | ---: | ---: |
| `boru-archive` | 14,06 | 510,10 |
| `boru-ayar` | 18,48 | 17,48 |
| `boru-core` | 3,01 | 101,03 |
| `boru-desktop` | 29,34 | 68,00 |
| `boru-files` | 14,08 | 14,20 |
| `boru-hesap` | 13,18 | 31,67 |
| `boru-kesit` | 13,74 | 32,73 |
| `boru-kopru-suite` | 12,92 | 34,57 |
| `boru-kurtgozu` | 12,48 | 17,57 |
| `boru-pad` | 12,69 | 20,24 |
| `boru-store-suite` | 13,37 | 21,27 |
| `boru-terminal` | 18,17 | 19,36 |

İlk paralel derleme ve grafik testi sırasında `boru-desktop --help` 156,5 ms sürdü. 150 ms sınırı korunarak sonraki tam test koşuları geçti. Yük altında aynı gecikmenin tekrarlanması mümkün.

## Açık kalan doğrulamalar

Xvfb üzerindeki testler gerçek Wayfire oturumunu, sürücüleri ve her uygulamadaki tüm işlevleri kapsamıyor. Ortamda Binder, KVM ve loop aygıtları yoktu. Android cihazı, Windows sanal makinesi ve canlı mağaza indirmesiyle uçtan uca test yapılamadı. Depoda Windows için Wine ve umu desteği bulunuyor. Ayrı bir Windows VM tanımı bulunamadı.

ISO profili, paket listeleri, dosya izinleri ve bağlantı kontrolleri geçti. Bu ortamda `mkarchiso` bulunmadığı ve Docker yetkisiz kullanıcı modunda çalıştığı için ISO üretilmedi ve önyükleme sınanmadı. [Derleme iş akışı](../.github/workflows/build-iso.yml) ana dala gönderimde veya manuel başlatıldığında çalışır.

Testleri tekrarlamak için [yerel doğrulama adımlarını](../README.md#yerel-doğrulama--bulut-iso-derleme) izleyin.
