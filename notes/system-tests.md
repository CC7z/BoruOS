# BörüOS sistem testleri · 28 Aralık 2026

`main` dalındaki `a55f11e` birleştirmesi ile `01a40ce` aynı dosya ağacına sahip. Birleştirmeden sonra 153 test yeniden çalıştırıldı ve tamamı geçti. Altı yeni testle son koşuda **159 test geçti**. Başarısız veya atlanan test yok. Clippy projenin katı seçenekleriyle geçti. C derleyicisi eski VTE API’leri için uyarı verdi.

## Doğrulanan davranışlar

- **BörüStore.** Bilinen ve bilinmeyen dosya boyutlarıyla üç parçalık veri akışı denendi. İlerleme olayları yazılan baytları bildirdi. Eksik veri, fazla veri veya bağlantı kesintisinde geçici dosya kaldırıldı. Önceki dosya başarılı aktarım tamamlanana kadar yerinde kaldı. Canlı bir Proton-GE indirmesi yapılmadı.
- **BörüApps.** Waydroid komutunu taklit eden test programı iki Android uygulaması listeledi. Başlatma önizlemesi seçilen paket kimliğini korudu. Örnek Windows kaydının boşluk içeren uygulama ve prefix yolları, BörüApps’ten BörüWin’e ve umu komut önizlemesine doğru aktarıldı. Gerçek Android veya Windows uygulaması başlatılmadı.
- **ISO hazırlığı.** Derlenen 12 programla geçici bir dizin kuruldu. 38 sembolik bağlantı üzerinden yardım komutları çalıştırıldı ve 29 masaüstü başlatma girdisinin hedefleri bulundu. ISO hazırlama betiği ile GitHub Actions içindeki her bağlantının hedef programı ayrı ayrı doğrulandı.
- **GTK 4.** 25 uygulama açık ve koyu temada 50 pencere açtı. Xvfb ile boş görüntü, kritik hata, negatif genişlik ve iki tema arasındaki parlaklık farkı kontrol edildi. Bu test uygulamaların tüm işlevlerini kapsamıyor.
- **Firefox ESR 153.5.1.** Yerel bağlantı aynı pencerede yeni sekmede açıldı. Sekmeler arasında iki yönde geçiş yapıldı. İkinci pencere kapatılınca ilk pencere, ikinci sekme kapatılınca ilk sayfa açık kaldı. İki tema da geçti.
- **Paneller.** Yerel test soketi, gerçek IPC istemcisi ve QML’deki JavaScript ifadeleri ile dört durum denendi. Üst panelin ayırdığı alan ile sol panelin üst boşluğu normal görünümde, tam ekranda, çalışma alanı değişince ve pencere küçültülünce eşleşti.
- **Güç ve bağlantı.** Boş ve yanlış parolanın reddedilmesi, BörüKöprü’nün yerel HTTPS/WSS iletişimi ve sertifika sabitleme testleri geçti. Gerçek kapatma komutu çalıştırılmadı.

## Komut süreleri

Debian 13, Rust 1.101.0, GTK 4.18.6, 4 işlemci çekirdeği kotası ve 16 GiB bellek sınırı. Her hücre, var olan debug derlemesinden art arda başlatılan beş ayrı sürecin milisaniye cinsinden ortanca duvar saati süresidir. Disk önbelleği boşaltılmadı. Bu ölçümler masaüstünün önyükleme süresini veya pencerenin çizilme süresini kapsamıyor.

| Program | --help (ms) | --check (ms) |
| --- | ---: | ---: |
| `boru-archive` | 22,70 | 709,20 |
| `boru-ayar` | 32,20 | 28,02 |
| `boru-core` | 3,55 | 134,28 |
| `boru-desktop` | 26,21 | 125,96 |
| `boru-files` | 25,22 | 25,68 |
| `boru-hesap` | 19,69 | 58,40 |
| `boru-kesit` | 22,52 | 61,32 |
| `boru-kopru-suite` | 21,67 | 67,18 |
| `boru-kurtgozu` | 25,81 | 31,55 |
| `boru-pad` | 27,47 | 31,07 |
| `boru-store-suite` | 20,42 | 31,73 |
| `boru-terminal` | 28,70 | 35,63 |

## Açık kalan doğrulamalar

Xvfb üzerindeki testler gerçek Wayfire oturumunu, sürücüleri ve her uygulamadaki tüm işlevleri kapsamıyor. Ortamda Binder, KVM ve loop aygıtları yoktu. Android cihazı, Windows sanal makinesi ve canlı mağaza indirmesiyle uçtan uca test yapılamadı. Depoda Windows için Wine ve umu desteği bulunuyor. Ayrı bir Windows VM tanımı bulunamadı.

ISO profili, paket listeleri, dosya izinleri ve bağlantı kontrolleri geçti. Bu ortamda `mkarchiso` bulunmadığı ve Docker yetkisiz kullanıcı modunda çalıştığı için ISO üretilmedi ve önyükleme sınanmadı. [Derleme iş akışı](../.github/workflows/build-iso.yml) ana dala gönderimde veya manuel başlatıldığında çalışır.

Testleri tekrarlamak için [yerel doğrulama adımlarını](../README.md#yerel-doğrulama--bulut-iso-derleme) izleyin.
