# Efekt yapımı

Kolay yol **Goofcam Efekt Editörü**: kod yazmadan, canlı önizlemeyle aynı dosyaları üretir (bkz. [README.tr.md](README.tr.md)). Bu sayfa dosya biçimini anlatır.

Her efekt bir klasördür. Programda **Ayarlar → Kendi efektlerin → Klasörü aç** doğru yeri açar (`%APPDATA%\Goofcam\effects`). Programı yeniden başlatınca yeni efekt **Kendi Efektlerin** kategorisinde çıkar, dosyada hata varsa orada yazar.

```
effects/
  sapkam/
    effect.json
    sapka.png      (saydam PNG veya WebP, en fazla 4096 piksel)
    icon.png       (yuvarlak simge için kare resim, isteğe bağlı)
    card.jpg       (listedeki dik resim, örneğin 216x362, isteğe bağlı)
```

```json
{
  "name": { "en": "My hat", "tr": "Şapkam" },
  "category": "funny",
  "author": "Adın",
  "layers": [
    { "type": "retouch", "amount": 0.5 },
    { "type": "sprite", "texture": "sapka.png", "at": 10, "width": 1.2, "offset": [0, -0.3, -0.05] }
  ]
}
```

Katmanlar yukarıdan aşağıya uygulanır. Kategoriler: `funny`, `characters`, `cute`, `beauty`, `dark`, `color`, `background` (yalnızca programla gelen efektlerde önemli). `"featured": true` efekti öne çıkanlara koyar. `author` kartın altında yazar.
Uzunluk birimi **yüz genişliğidir**: `width: 1.2` yüzden biraz geniş demek. Renkler 0 ile 1 arasında `[kırmızı, yeşil, mavi]`.

## Katman türleri

| `type` | Ne yapar | Ayarlar |
|---|---|---|
| `sprite` | Kafaya bağlı resim | `texture`, `at`, `width`, `offset` [sağ, aşağı, öne], `blend`, `opacity`, `sway` (derece), `flip`, `billboard`, `trigger`, animasyon ayarları (`once`, `pinAt`, `alternate`, `curve`, `flex` dahil) |
| `faceTexture` | Yüze sarılan resim (makyaj, boya) | `texture`, `blend`, `opacity`, `tint`, `trigger` |
| `warp` | Yüzü büker | `points`: her biri `at`, `radius`, `bulge` (+ büyütür, - küçültür), `shift` [sağ, aşağı]. İki yüz için toplam 19 nokta |
| `faceParts` | Yüz parçalarını siler, büyütür, taşır | `erase`, `parts` (hedef olarak `to` veya `screen`), `feather` (kenar yumuşaklığı), `melt` (ten karışımı) |
| `faceSwap` | İki kişinin yüzünü değiştirir | yok |
| `mosh` | Hareketi tekrarlar veya kareyi tutar | `mode` zorunlu (`stretch`, `glide`, `break`), `repeats` 1–4 tam sayı (varsayılan 4), `opacity` 0–1 (varsayılan 0.5) |
| `style` | Bütün görüntünün havası | `look`: `cartoon`, `neon` veya `glitch` |
| `retouch` | Cildi yumuşatır | `amount`, `brighten` |
| `iris` | Göz rengi | `color`, `opacity` |
| `background` | Kişinin arkası | Biri: `blur`, `image`, `color` |
| `color` | Renk havası | `saturation`, `contrast`, `brightness`, `vignette`, `tint`+`tintAmount`, `shadows`+`shadowsAmount`, `highlights`+`highlightsAmount`, `grain`, `posterize`, `hue` (derece) |
| `overlay` | Tüm ekranı kaplayan resim | `texture`, `blend`, `opacity` |

`blend`: `normal`, `multiply` (makyaj için), `add` (ışık için).

### Datamosh

Efekt başına tek `mosh` katmanı kullan. Örneğin `{"type":"mosh","mode":"break","opacity":0.5}`. İlk kare temiz görünür. `break` bu kareyi tutup canlı görüntüyü `opacity` oranında üzerine bindirir. `stretch` her karedeki hareket ve renk farkını `repeats` kez işler. `glide` ilk iki kareden aldığı değişimi tekrarlar. Hareketi denemek için editörde canlı kamera kullan. Goofcam’de düğmeler başlangıç modunu değiştirir. Temizle ile bir sonraki kareyi yeniden yakalayabilirsin.

## Yüz noktaları (`at`)

Tek numara ya da ortası alınacak numaralar: `"at": 4` veya `"at": [13, 14]`.

| Yer | Numara |
|---|---|
| Alın üstü | 10 |
| Kaşların arası | 168 |
| Burun ucu | 4 |
| Bıyık yeri | 164 |
| Ağız ortası | [13, 14] |
| Çene ucu | 152 |
| Resimde soldaki / sağdaki göz | [33, 133] / [263, 362] |
| Resimde soldaki / sağdaki yanak | 50 / 280 |

Bütün 478 nokta: MediaPipe Face Landmarker haritası.

## İfadeyle açılan katman

```json
"trigger": { "expression": "jawOpen", "above": 0.3 }
```

Sık kullanılanlar: `jawOpen` (ağız açık), `mouthSmileLeft` (gülümseme), `browInnerUp` (kaş kaldırma), `eyeBlinkLeft`, `mouthPucker` (öpücük), `cheekPuff`.

Yüze sarılan resimler için yerleşim örneği: `assets/effects/tiger/paint.webp`.

## Animasyon

Kareleri tek resme, soldan sağa ve satır satır diz (en fazla 256 kare, resim en fazla 4096 piksel):

```json
{ "type": "sprite", "texture": "dil.png", "at": [13, 14], "width": 0.95,
  "frames": 24, "columns": 6, "fps": 20,
  "trigger": { "expression": "jawOpen", "above": 0.22 } }
```

`trigger` varsa animasyon her tetiklenişte baştan başlar. Varsayılan olarak ifade sürdükçe döner. Köpeğin dili gibi tek seferde tamamlanan bir hareket için aynı katmana `"once": true` ekle. İfade eşikten geçince hareket başlar, ağız kapansa da sonuna kadar oynar. Tekrarı için önce hareket bitmeli ve ifade eşiğin %60’ının altına inmelidir. Bu ayar `trigger` gerektirir (`above` 0,01–1, `fps` 0,1–120) ve `follow` ile kullanılmaz.

Köpeğin camda bıraktığı iz gibi bir ayrıntı için `"pinAt": 14` ekleyebilirsin. İlk kare 0'dır. Seçilen kareden itibaren konum, ölçek ve baş açısı ekran üzerinde sabit kalır. Bu ayar yalnızca `once` açıkken, `flex` sıfırken ve kare numarası `frames` değerinden küçükken kullanılabilir.

Kareyi zaman yerine mimik seçsin istersen `follow` kullan.

```json
"follow": { "expression": "jawOpen", "from": 0.08, "to": 0.42 }
```

### Kafayla dönen 3B nesne

Nesneyi soldan sağa farklı açılardan çiz ve kareyi kafanın dönüşü seçsin:

```json
{ "type": "sprite", "texture": "gozluk.webp", "at": 168, "width": 1.2, "billboard": true,
  "frames": 19, "columns": 3, "follow": { "expression": "headYaw", "from": -45, "to": 45 } }
```

`headYaw` derecedir, artı değer resmin sağına bakar. `billboard` resmi kafayla birlikte ezmez, çünkü dönüş zaten resimde var. Hazır nesneler `tools/render3d.py` ile çizildi.

Pop Cat gibi hem dönen hem de mimikle poz değiştiren bir nesne için aynı açılardan iki dizi hazırla. Önce kapalı ağzın bütün açılarını, sonra açık ağzın açılarını sırayla diz.

```json
{ "type": "sprite", "texture": "kedi.webp", "at": [234,454], "width": 2.3,
  "frames": 18, "columns": 5, "billboard": true, "flex": 0.34,
  "follow": {"expression": "headYaw", "from": -32, "to": 32},
  "alternate": {"expression": "jawOpen", "above": 0.145} }
```

`alternate` isteğe bağlıdır. Toplam kare sayısı çift ve en az 4 olmalı. `headYaw` için −180 ile 180 arasında iki farklı açı ver. `trigger` ekleme. Mimik `above` eşiğine (0,01–1) ulaşınca ikinci dizi seçilir. Titremeyi önlemek için ilk diziye ancak eşik değerinin %60'ının altına düşünce dönülür.

`curve` (0–0,25) kenarları resmin genişliğine oranla geriye alır. Örneğin gözlükte 0,12 kullanınca baş döndükçe saplar şakaklara doğru kıvrılır. 0 düz yüzeydir. `billboard` açıkken derinlik görünmez.

`flex` bütün `sprite` katmanlarında kullanılabilir. 0 (varsayılan) gövdeyi sabit tutar. 1'e yaklaştıkça alt uç başın ani hareketlerini daha geriden izler.

## Yüz parçaları

```json
{ "type": "faceParts",
  "erase": [ { "at": [4, 2], "size": [0.46, 0.36] } ],
  "parts": [ { "at": [0, 17], "size": [0.53, 0.16], "stretch": [0, 17], "to": 4, "shift": [0, 0.05], "scale": 1.5 } ] }
```

- `size`: ovalin genişliği ve yüksekliği. `stretch`: iki nokta arasındaki uzaklığı yüksekliğe ekler, ağız açılınca kesilmez.
- `to`: parçanın gideceği nokta, `shift`: oradan kayma, `scale`: büyütme, `turn`: derece olarak döndürme.
- `depth`: parçanın öne uzaklığı (yüz genişliği), kafa dönünce nesnenin yüzeyinde kalması için.
- `melt` (0-1, katmanın ayarı): parçanın etrafındaki teni alttaki resme karıştırır. Patates böyle yapıldı: tam ekran `overlay`, dönen `sprite`, sonra gözler ve ağız.
- Parçalar hep ham kamera görüntüsünden alınır.
- `"lipMask": true` seçilirse kopya dış dudak çizgisini izler. Ağız büyüdüğünde yanakların taşmasını önler. Bu seçenek için `at` ve `stretch` alanlarının ikisi de `[0,17]` olmalıdır. Varsayılan olarak kapalıdır.
- Komik Patatesler gibi sabit bir sahnede bir parçanın merkezini `"screen": [0.5, 0.3, 0.4]` ile yerleştirebilirsin. İlk iki sayı soldan ve üstten görüntü oranıdır (0–1). Üçüncü sayı, yüz genişliği yerine kullanılacak uzunluğu görüntü yüksekliği cinsinden belirler (0,001–2). Örnekte 720p için bu uzunluk 288 pikseldir. Bu hedefle `to` kullanma ve `depth` değerini sıfır bırak. `turn`, `shift`, `scale` ve `stretch` çalışmaya devam eder.

## Hazır örnekleri inceleme

Klasör adları `assets/effects` altındadır. [Örnek galeri](docs/effects.png) yapay olarak üretilmiş yüzlerle hazırlanır. Aynı hareketi sekiz farklı anda görmek için `cargo run --profile fast -j 4 --example icons -- dog` çalıştır. Farklı yüz ve ifadeler için `cargo run --profile fast -j 4 --example icons -- --poses popcat no-nose big-mouth` kullan. Sonuçlar `target/look` altına yazılır.

| Referans listesindeki sıra | Örnek klasörler | İncelenecek davranış |
|---|---|---|
| 1, 2, 27 | `potato` | [Görüşmedeki patates](https://www.youtube.com/watch?v=ci3CilSl9ng) ve [yapım rehberi](https://arbootcamp.com/snapchat-intermediate/potato-boss-style) için gövde hareketi ve gözlerin derinliği |
| 3, 11, 12 | `big-mouth`, `no-nose`, `warp`, `big-eyes` | [Koca Ağız](https://www.snapchat.com/lens/e75744cfac3a46c1892983e192e4eb65), dudak maskesi ve yüz oranları |
| 4 | `popcat` | [Pop Cat](https://www.snapchat.com/lens/6f6dd567ae5c4d06b8afcd5dc3255534) için baş açısını koruyarak iki poz arasında geçiş |
| 5–7 | `banana`, `jellyfish`, `pickle` | [Muz](https://www.snapchat.com/lens/01b22ac7929f43f59bc3f307b0100626), [denizanası](https://www.snapchat.com/lens/0ae7d91e7842490cbf19592705501a52) ve [Noel turşusu](https://www.snapchat.com/lens/2daaac9b6efd4f1a9349acf858b730b4) üzerinde canlı mimikler |
| 8–10 | `slime`, `dog`, `cat` | Akış, [köpeğin dili](https://www.snapchat.com/lens/8f1ae501953a4c548bd72f2bd25cb5af) ve başla dönen bıyıklar |
| 13–15 | `baby`, `face-swap`, `cartoon` | Yuvarlak yanaklar, iki kişi arasında yüz aktarımı ve çizgi film gölgelendirmesi |
| 16, 17 | `flowers`, `hearts` | Başla dönen taç ve atan kalpler |
| 18, 19 | `neon`, `glitch`, `night-city`, `space`, `studio` | Parlak kenarlar, renk kayması ve kişi maskesiyle arka plan değiştirme |
| 20, 21 | `pizza`, `disguise`, `sunglasses`, `king` | [Pizza maskesi](https://www.youtube.com/watch?v=kTEkHgJfW8o) ve başa bağlı nesneler |
| 22–26 | `puppy`, `rainbow`, `googly`, `peanut` ve diğerleri | Derlemeler ve [Lenslist seçkisi](https://blog.lenslist.co/2022/02/28/snapchat-lens-selection-february/) için farklı efekt örnekleri |
| 28 | `funny-potato` | [Komik Patatesler](https://www.snapchat.com/lens/653f87a3c2384d2193843d273959e013) için aynı yüzün sahnede birden çok konuma aktarılması |
