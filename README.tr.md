# Goofcam

**Kamera kullanan her program için yüz efektleri.** Goofcam kameranı alır, üstüne efekt koyar ve Discord, Zoom, Teams, OBS veya tarayıcında ayrı bir kamera olarak görünür. Ücretsiz, açık kaynak, Rust ile yazıldı. Windows 11 (64 bit) içindir.

[English](README.md) · [İndir](https://github.com/R14LP/goofcam/releases/latest)

![Goofcam penceresi](docs/interface.png)

## Neler yapar

- **67 efekt.** Ekranı yalayan köpek, ağzını açan kedi, yüzün patateste, turşuda veya muzda, kalp gözler, koca ağız, yüz değiştirme, makyaj, neon, arka planlar, datamosh ve fazlası.
- **Kafanı izleyen nesneler.** Şapka, kulak ve gözlük seninle döner, bazı efektler ağzını açınca tepki verir.
- **Efekt editörü.** Kendi canlı görüntünün üstünde, kod yazmadan efekt yaparsın.
- **Birçok kamerayla çalışır.** Web kameraları, ağ kameraları (RTSP) ve OBS Virtual Camera gibi başka sanal kameralar.
- **Küçük ve hızlı.** Efektler ekran kartında çizilir. Kimse kullanmıyorken kamera kapalıdır.
- **Gizli.** Her şey kendi bilgisayarında çalışır. Hesap veya izleme yok, program yalnızca senin eklediğin ağ kameralarına bağlanır.

![Efektlerden bazıları](docs/effects.png)

## Kurulum

1. [Sürümler sayfasından](https://github.com/R14LP/goofcam/releases/latest) `GoofcamSetup-0.6.2.exe` dosyasını indirip çalıştır. Sanal kamera için bir kez yönetici izni ister.
2. Goofcam'i aç, kameranı ve bir efekt seç.
3. Görüntülü görüşme programında kamera olarak **Goofcam**'i seç.

Kurulum dosyası imzalı olmadığı için Windows uyarı gösterebilir: *Ek bilgi → Yine de çalıştır*. Güvenmek istemezsen [kendin derleyebilirsin](#geliştirme).

## Kullanım

- Efektin üstündeki yıldız onu favorilere ekler. `Ctrl+Alt+1…9` her yerden favoriler arasında geçer, `Ctrl+Alt+0` efekti kapatır.
- Görüntünün altındaki çubuktan her efekte kendi tuşlarını verebilirsin.
- Pencereyi kapatınca Goofcam saatin yanında çalışmaya devam eder. Tamamen kapatmak için simgesine sağ tıkla, **Çık**.

Sorun olursa: `%APPDATA%\Goofcam\goofcam.log`

### Ağ kamerası (RTSP)

Ayarları aç, kameranın adresini yaz ve **Ekle**'ye bas, örneğin:

```
rtsp://kullanici:parola@192.168.1.20:554/stream
```

Adres kameranın kılavuzunda veya uygulamasında yazar. H.264, H.265 ve MJPEG çalışır. H.265 için Microsoft Store'daki *HEVC Video Uzantıları* gerekir.

Adres, parolasıyla birlikte ve şifrelenmeden `%APPDATA%\Goofcam\settings.json` içinde durur. Bu dosyayı birine vermeden önce parolayı sil.

### Datamosh

Bu efektler görüntünün bir anını sonrakine bulaştırır. Bir Datamosh kartı seç ve hareket et.

| Düğme | Tuş | Ne yapar |
|---|---|---|
| Uzat | `S` | Her hareketi dört kez uygular |
| Kaydır | `G` | Son hareketi sürekli tekrarlar |
| Dondur | `B` | Görüntüyü tutar, üstüne canlı kamerayı yarı saydam bindirir |
| Temizle | `C` | Yeni bir kareyle baştan başlar |

Düğmeye tıklayarak açıp kapat veya Goofcam penceresi öndeyken tuşunu basılı tut. Fikir [Supermosh](https://supermosh.github.io/live)'tan geliyor, buradaki kod bize ait.

## Efekt yapmak

![Efekt editörü](docs/editor.png)

Başlat menüsünden **Goofcam Efekt Editörü**'nü veya Goofcam'de *Kendi Efektlerin* bölümünü aç. Bir şablondan ya da hazır bir efektten başla, sonra doğrudan kamera görüntünde çalış: nesneleri sürükle, büyüt, yüzü bük, fırçayla boya. Rahat çalışmak için görüntüyü dondurabilir veya fotoğraf kullanabilirsin.

**Kaydet** efekti Goofcam'e ekler. **Başkasına ver** tek bir `.zip` dosyası yazar, herkesin editöründe açılır.

Efekt, içinde `effect.json` ve resimler olan bir klasördür. Biçimi [EFEKT-YAPIMI.md](EFEKT-YAPIMI.md) anlatır.

## Geliştirme

Gerekenler: Rust, Visual Studio Build Tools (C++ ve Windows SDK), Git Bash. Kurulum paketi için ayrıca Python ve Inno Setup 6.

| İş | Komut |
|---|---|
| Çalıştır | `cargo run --profile fast` |
| Editörü çalıştır | `cargo run --profile fast -p goofcam-editor` |
| Testler | `cargo test --profile fast --workspace` |
| Bir efekte bak | `cargo run --profile fast --example icons -- dog` (`target/look/dog.png` yazar) |
| Kurulum paketi | `sh installer/build.sh` |

Diğer programlar kamerayı ancak kurulumdan sonra görür.

| Klasör | İçerik |
|---|---|
| `app` | Program: kameralar, yüz takibi, efektler, sanal kamera, arayüz |
| `editor` | Efekt editörü, ayrı program |
| `assets` | Hazır efektler ve yüz modelleri |
| `vendor/virtualcam` | Sanal kamera kütüphanesi, değişikliklerimiz `GOOFCAM-CHANGES.md` içinde |
| `installer`, `tools` | Kurulum paketi, çizim ve model betikleri |

## Nasıl çalışır

Media Foundation kamerayı bir Direct3D 11 dokusuna okur. Küçük yapay sinir ağları yüzü bulur ve üzerindeki 478 noktayı izler. Efekt ekran kartında katman katman çizilir ve Windows'a sanal kamera olarak verilir. Yüz takibi yalnızca ona ihtiyaç duyan efektlerde çalışır.

## Görseller ve lisans

Kod [MIT lisanslıdır](LICENSE).

Kartlardaki kişiler gerçek değildir: onlar ve nesnelerin çoğu görsel üreticiyle hazırlandı, kalanını `tools` içindeki betikler çizer. Sanal kamera [virtualcam](https://github.com/User0x0100/virtualcam) (MIT) üzerine kuruludur. Yüz modelleri [Google MediaPipe](https://ai.google.dev/edge/mediapipe)'tan gelir (Apache 2.0). Diğer kütüphanelerin lisansları kurulum klasöründeki `THIRD-PARTY.txt` içindedir.

Goofcam'in Snap Inc. ile bağlantısı yoktur.
