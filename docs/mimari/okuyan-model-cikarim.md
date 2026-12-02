# Okuyan modelin GPU çıkarımı (T3.4r2)

Tür S (T3.4r2, T3.4r5, T3.4s2; K123–K125); "9." tür T (T3.4t3). Okuyan modelin (`okuyan-model.md`) görüntüleyicide, elle yazılmış WGSL ile çalışması. Kod `rust/tetra-viewer/src/reader.rs`, dışa yazım `tools/train/reader.py --export`. Çok düzeyli modelinki (`okuyan-model-olcek.md` "3.") "9."dadır.

## 1. Dışa yazım

```
python -I -X utf8 -u -B tools/train/reader.py models/<ad> --load data/reader/<ad>/model.pt --export \
    --test data/fixed/test,data/fixed/score --cells city100,city300,city500,city1600,clutter,clutter200 [--export-views 10]
```

- `weights.npy`, `weights.txt`: ağırlıklar (yüz modelininkiyle aynı biçim).
- `reader.txt`: yapı, tavan (`cap`), koordinat birimi, sayı bloklarının ölçekleri, pencerenin başlangıç eşiği (0,01; basamak tutmadığından ortak eşik yoktur, raporun sabit eşiklerinden hücre eşiklerine en yakını).
- `thresholds.txt` (raporun ortak basamakları; bu modelde boş), `plan.txt` (eğitimin sahneleri).
- Eşlik: her test sahnesinin her 10. görüşü, en olası kararla (K121): okunan üçgenler ve turları, okunan yüzlerin logitleri.

## 2. Yükleme

Sahne yüklenince not GPU'da bir kez yazılır (üçgen başına iki katman, koşu başına iki katman). Bölmeler (köşe/birim, yer = sıra/üçgen sayısı) CPU'da f32'de yapılır: PyTorch'unki gibi tam yuvarlanır, gölgelendiricininki değil.

## 3. Sorgu

Tek compute geçişi, sabit sırada ~150 dispatch (özet biçiminde ~250); turların hepsi GPU'dadır, CPU'ya bir şey okunmaz (karelere bölünen sorgu "7."dedir):

- Başlangıç: kameranın, kutunun ve sayımların sayıları kamera katmanlarından; notun vektörleri satırlara kopyalanır.
- Tur başına: gövdenin iki katmanı (LayerNorm, QKV, çevrimiçi softmax'lı dikkat, çıkış, ileri besleme); ikinci turdan sonra bitirme kararı; notun ve okunan yüzlerin istekleri; tavan (sınırı aşınca modelin kendi sırası: önce yüzlerin istedikleri dizinin sırasıyla, sonra notun istekleri olasılıkça, sınırdaki değer radix seçimiyle); okunan üçgenlerin kayıtları yüzlerine eklenir. Yeni yüzün satırı turu ve yüz numarasıyla sabittir (tarama): sonuç belirlenimcidir.
- **Özet biçimi** (T3.4s2; `okuyan-model-olcek.md` "2."). Katman başına: satırların girişi (norm1; kendi sorguları, özetlerin anahtarı ve değeri tek matriste); özetlerin satırlara bakışı 256 satırlık parçalarda (parçanın en büyük puanı, toplamı ve normlanmamış çıkışı) ve parçaların sabit sırayla birleşmesi; özetlerin kendi geçişi (çıkış, birbirine bakış, ileri besleme, satırların okuyacağı anahtar ve değer: satırların çekirdekleri m satırla ve özetlerin dizileriyle); kamera satırının anahtarı ve değeri; satırların m + 1 anahtara bakışı, çıkış, ileri besleme. Özetlerin satırlara sorduğu sorgu yalnız ağırlıklara bağlıdır: yüklemede CPU'da f64'te yazılır. Özetlerin dizileri gizli tampondadır; satırların ileri beslemesi orayı ancak onlar okunduktan sonra yazar. Katmanda 15 dispatch (tam dikkatte 5).
- Bitmiş turun dispatch'leri sıfır boyludur: boyları GPU'nun yazdığı ayrı bir tampondadır (dolaylı dispatch). Boyu yazan çekirdekler doğrudan çağrılır.
- Son: okunan her yüzün puanı; liste eşikle yüzlerin maskesine yazılır, çizim onu kullanır.
- Sinüsler büyük argümanlıdır (sıra numarası × frekans, 10⁶'yı aşar): aralık 96 bitlik 2/π ile tamsayılarda indirgenir, GPU'nun kendi sinüsü kullanılmaz.

## 4. Sınırlar

- Geçişin satırı (kamera + not + okunan yüzler) tam dikkatte en çok 65.536'dır (sorgunun tamponları ~235 MB); aşan sorgu reddedilir, satır nedenini yazar. Özet biçiminde iş satırla doğrusaldır, sınır tamponlarınkidir: 262.144 satır (satır başına ~3,5 KB; tamponlar sahnenin yüz sayısıyla boylanır, 25.600 blokta ~620 MB). İlk sınır 16.384'tü: 4.000 bloklu şehirde (not ~3.000 vektör) uzaktan bakış ~18.000 yüz okuyup 21.000 satıra çıkıyor, reddedilen sorgunun boş listesi ekranı karartıyordu; yaklaşınca görüntü geliyordu. Bugün aynı bakış 2 geçiş, ~120 ms'dir.
- Tam dikkat okunan yüz sayısının karesiyle büyür (`okuyan-model.md` "10."); özet biçimi sayısıyla.

## 5. Eşlik ve süre (2026-11-30, RTX 3060, Vulkan)

`tetra-viewer --reader-parity models/buyuk-w003-s1 [--verbose] [--stages]`: 360 test görüşü.

| Hücre | Görüş | Aynı okuma | Aynı liste | En büyük logit farkı | GPU ortanca / en çok (ms) |
|---|---:|---:|---:|---:|---|
| `city100` | 60 | 60 | 60 | 4,2·10⁻⁵ | 1,5 / 3,0 |
| `city300` | 60 | 60 | 60 | 6,0·10⁻⁵ | 1,6 / 4,2 |
| `city500` | 60 | 60 | 60 | 7,6·10⁻⁵ | 1,8 / 5,3 |
| `city1600` | 60 | 60 | 60 | 1,7·10⁻⁴ | 4,1 / 16,9 |
| `clutter` | 60 | 60 | 60 | 1,2·10⁻⁴ | 2,6 / 4,4 |
| `clutter200` | 60 | 60 | 59 | 4,9·10⁻⁴ | 19,1 / 63,9 |

- Her görüşte okunan üçgenler ve turları PyTorch'unkidir. Ayrılan tek listede bir yüzün logiti eşiğe 6·10⁻⁶ yakındır (yuvarlama).
- Büyük sahnede sürenin çoğu dikkattir (`clutter200`'de ~%85); küçük sahnede dispatch'lerin sabit yüküdür (~1,5 ms).
- Pencerede (`--shot`, 100 bloklu test şehri, köşe gözü): okunan 451 yüz, 5 geçiş, 3,6 ms; kesin görüşün 37 görünen yüzünün hepsi listede.

## 6. Eğitimin dışındaki boyda: 4.000 ve 6.400 blok (2026-11-30)

Kullanıcının gözlemi: 4.000 ve daha çok bloklu şehirde, yapay zekâ görüşü açıkken şehrin hemen üstünden alçak uçuşta kare hızı kullanışsız düşer. Pencerede yinelendi (RTX 3060, Vulkan, kart boşken; `buyuk-w003-s1`, eşik 0,01; ayrık, zeminli şehir, tohum 1). Model en çok 1.600 blokla eğitildi.

| Şehir | Göz ve bakış | Görünen yüz | Okunan yüz (üçgen payı) | Geçiş | Liste | Doğru alan | Sorgu ms |
|---|---|---:|---:|---:|---:|---:|---:|
| 4.000 | köşeden alçak: (0,22; 0,012; 0,22), −45°, −15° | 1.949 | 18.174 (%75,0) | 3 | 18.055 | %99,97 | 198 |
| 4.000 | ortadan alçak: (0; 0,012; 0), −45°, −15° | 803 | 3.138 (%12,3) | 2 | 2.852 | %98,76 | 14 |
| 4.000 | (0,1; 0,02; 0,1), −45°, −30° | 2.003 | 9.856 (%39,4) | 3 | 8.053 | %98,45 | 71 |
| 4.000 | karşı köşeden dışa: (−0,2; 0,012; −0,2), −45°, −15° | 70 | 2.230 (%9,1) | 2 | 1.053 | %97,47 | 11 |
| 4.000 | uzaktan: (0,45; 0,3; 0,45), −45°, −25° | 9.603 | 17.064 (%70,3) | 2 | 17.064 | %99,41 | 98 |
| 6.400 | köşeden alçak: (0,22; 0,010; 0,22), −45°, −15° | 2.834 | 29.138 (%75,0) | 3 | 28.863 | %99,96 | 443 |

- **Kare süresi sorgunun süresidir.** Köşeden alçak bakışta kare aralığı 198,9 ms, modelin GPU geçişi 198,4 ms'dir; aynı pozda modelsiz, z-buffer'lı kare 0,48 ms. Kare sorguyu bekler (`yapay-zeka-gorusu.md` "3."); sorgunun gönderilmesi ve listenin çizimi ölçülebilir bir süre almaz.
- **Model eğitilmediği boyda seçmez.** Köşeden alçak bakışta tavana dek okur (görünen yüzlerin 9,3 katı) ve okuduğunun hemen hepsini listeler (kesinlik 0,10); şehirde bir kez okuyup bitirmek yerine üç geçiş yapar. Eğitildiği boylarda üçgenlerin %18–20'sini okur (`okuyan-model-olcumleri.md` "9.10").
- **Süre satır sayısının karesini izler.** Satır notun vektörleri ve okunan yüzlerdir; tablonun süreleri geçişlerin satır karelerinin toplamıyla orantılıdır: milyon çift başına ~0,24 ms (iki katman). Dikkatin payı dispatch başına sürede `city1600`'ün ilk test görüşünde %50, `clutter200`'ünkinde %84'tür (`--stages`).
- **Not sahneyle büyür.** 4.000 blokta 3.001, 6.400 blokta 4.801 vektördür ve her geçişte tamamı gövdeden geçer.
- **Hesap** (ölçülmedi). Model köşeden alçak bakışta görünenin iki katını okusaydı sorgu ~15 ms olurdu. 25.600 blokta yalnız notun dikkati geçiş başına ~87 ms'dir. ~12.000 bloğun üstünde tavana dek okuyan sorgu satır sınırını aşar ("4.").
- **Yineleme.** Süre: `tetra-viewer --city 4000 --layout apart-floor --no-mesh --zbuffer-at 0.22,0.012,0.22 --zbuffer-look -45,-15 --model models/buyuk-w003-s1 --ai-view model --no-vsync --time-frames 30 --shot <png>`. Görünen yüz ve doğru alan: `--city 4000 --layout apart-floor --gap e0.01 --eye-at 0.22,0.012,0.22 --look -45,-15 --through --model models/buyuk-w003-s1 --ai-view diff --no-vsync --shot <png>`.

## 7. Sorgunun karelere bölünmesi (T3.4r5; K124)

Model görüşü kipinde uzun süren sorgu karelere bölünür; pencere son biten listeyi çizer. Kare hızını düzeltir, cevabı kısaltmaz: denemedir (K124). Kod `reader.rs` (`Flight`, `Course`, `Reader::advance`), `gpu.rs` (`render`).

- **Ne bölünür.** Sorgunun planı aynı sırayla koşar. Kare, planın kaldığı yerden bütçesine sığan dispatch'leri alır. Dikkat tek başına bölünebilen dispatch'tir: kare, satır öbeklerinden (64 satır, dört baş) sığanı alır; parçanın ilk öbeği denetim bloğuna yazılır (`PART`). Öbür dispatch'ler bütün alınır.
- **Cevap aynıdır.** Her satırın toplamları hangi parçada koşarsa koşsun aynıdır: bölünen sorgu tek geçiştekinin okumasını ve listesini verir ("Eşlik").
- **Turun satırı okunur.** Dikkatin parçalarını boylamak için turun satır sayısı gerekir. İlk turunki bilinir (kamera ve not); sonraki her turun başında denetim bloğu beklemeden okunur (32 sözcük) ve cevap gelene dek kare sorgudan bir şey almaz. Satırı kalmayan tur sorgunun bittiğini söyler.
- **Bütçe** karenin sorgudan ekran kartında aldığı süredir (panelde, başlangıç 8 ms; `--ai-budget <ms>`). Karenin ilk aldığı, ne kadar sürerse sürsün alınır: sorgu hep ilerler.
- **Tempo.** Parçanın süresi çarpma-toplama sayısından öngörülür (dikkatte satır çifti başına 256; `Cost`); kartın hızı her parçanın zaman damgasından öğrenilir (`Pace`), RTX 3060'ınkinin yarısından başlar. Zaman damgası vermeyen kartta başlangıç hızı kalır.
- **Çizilen liste** ayrı bir dizidedir: sorgu kendi dizisine yazar, bitince çizilen diziye kopyalanır. Sorgu başladığı kamerayla biter; kamera değişmişse yenisi sonraki karede başlar.
- **Kısa sorgu bölünmez.** Son sorgunun GPU süresi bütçenin yarısını aşmıyorsa sorgu kendi karesinde bütün koşar, listesi o karenindir. Sahnenin ilk sorgusunda ölçü sahnenin en uzun sorgusunun hesabıdır.
- **Bekleyenler.** Panelin "Sorguyu bekle" seçeneği, kesin görüş ve fark kipleri, betikler (`--ai-budget` verilmedikçe) ve `--time-frames`'in GPU ölçümü: kare kendi sorgusunu bekler, bu belgenin "6."daki davranışı. Bekleyen kare uçuştaki sorguyu bırakır.
- **Satır.** Bölünen sorgunun cevabı kaç karede ve kaç ms'de geldiğini, parçalarının zaman damgaları okununca GPU süresini yazar.

**Eşlik** (`--reader-parity models/buyuk-w003-s1 --spread <ms>`: her görüş, pencerenin kareleri gibi, gönderim başına en çok o kadar ms'lik parçalarla sorulur). 2 ms'de ve 0,05 ms'de 360 test görüşünün sonucu tek geçiştekidir: okuma 360'ında, liste 359'unda PyTorch'unkiyle aynı, logit farkları aynı. 0,05 ms'de bir sorgu en çok 1.028 parçadır. Pencerede bölünen ve bekleyen sorgunun listesi aynıdır (4.000 blok: 18.055 yüz, aynı özet).

**Ölçüm** (2026-11-30, RTX 3060, Vulkan, kart boşken; "6."nın pozları; `--ai-budget <ms> --time-frames 300`: cevap biter bitmez yenisi sorulur, hareket eden kamera gibi; kare ms ortanca / %95 / en uzun).

| Şehir, bakış | Bütçe | Bekleyen kare ms | Bölünen kare ms | Cevap: kare, ms | GPU toplamı ms |
|---|---|---:|---|---|---:|
| 4.000, köşeden alçak | 8 ms, vsync'siz | 204 | 8,3 / 11,9 / 15,0 | 32, 239 | 231 |
| 4.000, köşeden alçak | 8 ms, 60 Hz | – | 16,7 / 17,3 / 17,6 | 30, 484 | 236 |
| 4.000, köşeden alçak | 12 ms, 60 Hz | – | 16,7 / 17,9 / 23,0 | 19, 300 | 219 |
| 6.400, köşeden alçak | 8 ms, vsync'siz | 443 | 7,8 / 13,3 / 21,4 | 70, 550 | 540 |
| 4.000, ortadan alçak | 8 ms, vsync'siz | 16 | 1,4 / 10,8 / 11,7 | 5, 16 | 14 |
| 1.600, (0,22; 0,02; 0,22) | 8 ms, vsync'siz | 12,6 | 1,2 / 10,9 / 11,6 | 5, 14 | 12 |
| 100, (0,22; 0,06; 0,22) | 8 ms, vsync'siz | 1,6 | 1,7 / 2,7 / 4,8 | bölünmez | – |

- **Kare akıcıdır, liste geriden gelir.** 4.000 blokta alçak uçuşta kare 204 ms'den 8,3 ms'ye iner; 60 Hz'de her kare 16,7 ms'dir. Liste, sorulduğu kameradan 0,24 s (vsync'siz), 60 Hz'de 0,48 s (8 ms) ya da 0,30 s (12 ms) sonra gelir; arada yeni görünen yüzler eksik kalır.
- **60 Hz'de ekran kartı karenin yarısında boştur** (8 ms'lik bütçe): cevap vsync'sizin iki katı sürer. 12 ms'de 300 karenin en uzunu 23 ms'dir (bir kare kaçar).
- **Bölmenin bedeli.** Parçaların GPU toplamı tek geçişin %13–22 üstündedir (231–236'ya karşı 204; 540'a karşı 443).
- **Kare bütçeden uzundur:** sorgunun payına karenin kendi işi (~1 ms) eklenir; parçalar öngörülenin ±%20'sindedir.
- B-20'nin önlemi (büyük sahnede karenin sorguyu beklemesi) bölünen sorguda gerekmez: karenin GPU işi bütçe kadardır.

## 8. Özet biçimi (T3.4s2; 2026-11-30, RTX 3060, Vulkan, kart boşken)

Model `ozet64-w003-s1` (64 özet ve kamera satırı; `okuyan-model-olcek.md` "2.", `okuyan-model-olcumleri.md` "9.12"); okuması ilk basamağın altındadır, ölçü yalnız çıkarımındır.

**Eşlik** (`--reader-parity models/ozet64-w003-s1 [--stages] [--spread 2]`): 360 test görüşünün hepsinde okunan üçgenler, turları ve liste PyTorch'unkidir; en büyük logit farkı 5,7·10⁻⁵. Karelere bölünen sorgu (2 ms ve 0,05 ms) aynı cevabı verir.

| Hücre | GPU ortanca / en çok (ms) | Tam dikkat ("5.") |
|---|---|---|
| `city100` | 3,5 / 5,5 | 1,5 / 3,0 |
| `city1600` | 4,2 / 7,2 | 4,1 / 16,9 |
| `clutter` | 4,6 / 5,7 | 2,6 / 4,4 |
| `clutter200` | 7,0 / 16,2 | 19,1 / 63,9 |

- **Küçük sahnede yavaşlar.** Özetlerin m satırlık geçişleri ve kameranın anahtarı birer küçük dispatch'tir, her biri gecikmeyle ~0,12 ms (`--stages`): 100 blokta sorgu 3,4 ms'nin ~2 ms'si. Özet biçiminde izdüşümlerin parçaları (sorgu, anahtar, değer; ileri beslemenin iki yarısı) ayrı workgroup'lardadır, kameranın anahtarı ve değeri tek döngüdedir: `-d2`'de 100 blokta 3,16 → 2,65 ms, 500 blokta 3,40 → 2,89 ms, 200 cisimde 6,38 → 6,10 ms; cevap aynı. Kalanı özetlerin geçişlerinin birleştirilmesidir.

**Pencere** ("6."nın pozları; `--time-frames 30`, kare sorguyu bekler; doğru alan `--ai-view diff`).

| Şehir, bakış | Görünen yüz | Okunan yüz (üçgen payı) | Geçiş | Liste | Doğru alan | Sorgu ms | Tam dikkat ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| 4.000, köşeden alçak | 1.949 | 16.864 (%68,4) | 2 | 16.862 | %99,99 | 11,0 | 198 |
| 6.400, köşeden alçak | 2.834 | 20.889 (%52,6) | 2 | 20.888 | %99,81 | 13,7 | 443 |

- Kare aralığı 4.000 blokta 13,4 ms (önceki 198,9). Model eğitilmediği boyda yine çok okur (görünenin 7–9 katı): süreyi dikkatin biçimi, okumanın miktarını boy belirler (T3.4u).

## 9. Çok düzeyli model (T3.4t3)

Kod `rust/tetra-viewer/src/levels.rs`; kimlik görüntüsü `identity.rs`. Model `tools/train/levels.py` (`okuyan-model-olcek.md` "3.").

- **Dışa yazım** (`reader.py --export`, modelin yapısına göre). `weights.npy`, `weights.txt` eskisi gibi; yapı `levels.txt`'tedir (`kind levels`, boylar, tavan 16.384 üçgen, pencerenin başlangıç eşiği, sayı kodlayıcıların ölçekleri). Eşlik: test görüşlerinin okunan üçgenleri (sahnenin numaralarıyla) ve turları, açılan grupları (standart grupların yaprak düzeyden başlayan sırasıyla) ve yüzlerin logitleri. Eski modellerin dışa yazımı ve yüklenmesi değişmez; pencere ikisini de listeler.
- **Yükleme.** Sahnenin yüzleri çekirdeğin okuma sırasına konur (`tetra::reading`, iş parçacıklarında), standart gruplar kutularıyla alınır, not GPU'da alttan üste parça parça yazılıp ana belleğe okunur. Sahnenin dizileri ve not GPU'da tutulmaz.
- **Sorgu.** Turları CPU sürer. GPU tur başına geçişi (özet dikkatli iki katman) ve kafaları (aç, iste, yüzün isteği, puan; kamera satırında bitirme) satırların hepsinde koşturur; logitler okunur, kararlar burada en olası olarak verilir (K121), PyTorch'un `Levels.episode`'unun sırasıyla. Turun eklediği satırlar (açılan grupların üyeleri: notları ve gözden görülen kutuları; okunan üçgenler, yüzlerine toplanır) sonraki geçişten önce GPU'ya yazılır. Aynı turda açılan yaprak gruplar o turda da ister: üyelerin satırları yazılıp istek kafaları ayrıca okunur.
- **Çekirdekler** (tek WGSL modülü): yoğun katman (8 satır × 64 çıkış), LayerNorm, sayı kodlayıcı (sinüsler `reader.rs`'in tamsayılı indirgemesiyle), az anahtarlı dikkat (satırların özetlere ve kameraya, özetlerin birbirine), parçalı dikkat (özetlerin satırlara: 256 satırlık parçalar ve birleştirme), satır kopyalama ve toplama, paketleme. Toplamlar sabit sıradadır: aynı sahne ve kamera aynı listeyi verir.
- **Sayılar** PyTorch'unkiler gibi f32'de CPU'da yapılır: kameranın çerçevesi, kutuların köşeleri ve göz sorgunun çerçevesinde, yaprak üçgenin köşeleri grubun kutusuna göre. Kamera satırı CPU'da hesaplanır.
- **Pencere.** Model klasöründen ya da `--model` ile yüklenir; sahne değişince yeniden okunur. Kamera ya da eşik değişince sorgu o karede bütün koşar ve beklenir; liste yüzlerin maskesine yazılır, eski modelinki gibi çizilir. Karelere bölme (K124) bu modelde yoktur; satırın "GPU" süresi sorgunun bütün süresidir (CPU'daki kararlar ve okumalar dahil).
- **Eşlik** (`tetra-viewer --levels-parity <dışa yazım> [--verbose]`). Ön modelde (`models/kat-on`) 240, eğitilen modellerde (`kat-w01-s7`, `kat-w01-s7-g`) 360 test görüşünün hepsinde okunan üçgenler ve turları, açılan gruplar ve liste PyTorch'unkidir; logit farkı en çok 1,4·10⁻⁴. Sorgu ortanca 21–66 ms, en çok 152 ms (kart boşken): eski modelin tek geçişli sorgusundan (3–7 ms) yavaştır, tur başına bir bekleme ve CPU'daki kararlar.
- **Pencerenin tavanı.** Dışa yazım tavanı 131.072 üçgendir (`--cap-rows`; eğitimde 16.384): ağaç gibi küçük yüzlü sahnede görünen yüz on binleri aşar. Geçiş en çok 262.144 satırdır; açmalar, tavanın daha okutabileceği yüzlere yer bırakılarak olasılıkça kesilir.
- **Kimlik görüntüsü** (K133, K135). Sahnenin yüzleri 1920×1080 bir görüntüye derinlik tamponuyla, 6 milyon üçgenlik tamponlar hâlinde çizilir; her piksel ilk karşılaştığı yüzü tutar. Listenin payı: kimliği listede olan piksellerin bütün yüz piksellerine oranı (K73'ün doğru alanı, alan yerine pikselle). `--levels-zcheck <dışa yazım> <dizinler> [--cells …] [--every n]` kayıtlı şehirlerde tet kamerasının doğru alanıyla yan yana yazar; ön modelle 100, 1.600 ve 6.400 blokta (50 görüş) ortalama fark < 0,0001, en büyüğü 0,0001.
- **Büyük şehir** (`--levels-measure <dışa yazım> [blok…]`). Ayrık, zeminli şehir (tohum 1) ağsız kurulur; yükleme (sıra, not) ve üç pozda (B-22'nin köşeden alçak bakışı, ortadan alçak bakış, uzaktan bakış; 60°, 16:9) sorgunun süresi, satırları, okuduğu, açtığı ve listesi ile kimlik görüntüsünün ölçüsü.

**Büyük boyun ölçüsü** (T3.4t4; 2026-12-01, RTX 3060, Vulkan, kart boşken; `--levels-measure models/kat-w01-s7-g`; ayrık, zeminli şehir, tohum 1, ağsız, pencerenin y yukarı şehri; eşik 0,01; sorgu üç sorgunun ortancası, ayraçta GPU'yu bekleme).

| Sahne | Yükleme: sıra / not | Bakış | Z-buffer'ın gördüğü yüz | Okunan yüz | Açılan grup | Satır | Listenin piksel payı | Sorgu ms |
|---|---|---|---:|---:|---:|---:|---:|---:|
| 40 bin blok | 20 ms / 0,1 s | köşeden alçak | 16.094 | 73.163 | 1.980 | 104.950 | %94,3 | 1.257 (1.082) |
| | | uzaktan | 70.237 | 77.631 | 1.994 | 109.627 | %59,7 | 450 (330) |
| 100 bin | 33 ms / 0,2 s | köşeden alçak | 34.658 | 74.839 | 4.908 | 153.376 | %91,5 | 1.786 (1.386) |
| | | uzaktan | 123.579 | 83.207 | 5.000 | 163.209 | %34,4 | 734 (464) |
| 1 milyon | 0,2 s / 2,4 s | köşeden alçak | 156.735 | 72.909 | 11.815 | 262.134 | %42,6 | 1.799 (1.201) |
| | | uzaktan | 221.152 | 90.327 | 10.729 | 262.143 | %4,0 | 1.794 (1.225) |
| 10 milyon | 2,1 s / 23 s | köşeden alçak | 462.466 | 0 | 8.185 | 131.068 | %0 | 431 (395) |
| | | uzaktan | 231.214 | 0 | 8.186 | 131.069 | %0 | 433 (398) |
| Örnek ağaç (531 bin üçgen) | 22 ms / 0,1 s | köşeden alçak | 87.709 | 130.923 | 2.204 | 166.308 | %52,5 | 572 (416) |

- **Yüklenir, reddedilmez.** 10 milyon blokta (120 milyon üçgen) yükleme 25 s'dir (şehrin yüzleri ayrıca 32 s); ana bellekte sahne 4,3 GB, not 4,1 GB.
- **Okuma görünenin ~2–5 katıdır** ama görünen yüzün kendisi boyla büyür (1 milyon blokta alçak bakışta 157 bin, 10 milyonda 462 bin). Tavan ve satır sınırı listeyi keser.
- **10 milyon blokta liste boştur.** Model yukarı düzeylerde neredeyse her grubu açar; satır sınırı yapraklara inmeden dolar, hiçbir üçgen okunmaz. B-23.
- **Süre GPU'dadır** (%65–90): yoğun katman çekirdeği kartın gücünün küçük bir payını kullanır. Pencerede 1 milyon blok ~30 s'de yüklenir (süreç en çok 5,9 GB).
