# Görüşün evreleri: içi, büyümesi ve hızın adayları

Tür S (K4, K7, K14, K17, K42, K44–K47; B-2; T1.25, `arsiv/gorevler/T1.25.md`). Tek ağın kamera görüşünün (`rust/tetra/src/visibility/parts.rs` `PartView::view_with`) evrelerinin içi, sahne büyüyünce büyümesi ve standart sahnenin yukarı görüşünü çekirdek karesinin bütçesine (50 ms, K7) indirecek adaylar. Ölçümler T1.25a'nındır (2026-11-16, release, bir koşu; bir koşunun oynaması ~%15). "Hesap" yazan sayı ölçümden çıkarıldı, ölçülmedi. Adayların ikisi geçici prototiple ölçüldü ("6."); prototipler commit edilmedi.

## 1. Görüşün evreleri

| Evre | Kod | Nerede koşar |
|---|---|---|
| Yayılma | `CameraView::flood_with`: başlangıç ve konili taşkın (`konili-taskin.md`) | Çağıran |
| Örtünün kurulumu | `CoverSetup::begin` (`ortme.md` "3.") | Çağıran |
| Örtünün birimleri | `CoverJob::sort`, aday başına | İşçiler (`ViewWork::covers`) |
| Silüetler | `find_silhouettes` | Çağıran |
| Kesit dizini | `SectionIndex::build` (`kesit-dizini.md` "3.") | Çağıran |
| Kamalar | `WedgeJob::trace`, silüet başına | İşçiler (`ViewWork::wedges`) |
| İzler | Kamaların koşularından izler ve koşular: çift ayıklama, sıralama | Çağıran |
| Düzenlemeler | `ArrangementJob::cut`, aday yüz başına: kurulum, frustum, dokunma, bölgeler, kesme, uyum, kaynaklar, hücreler (`gorus-duzenlemesi.md`) | İşçiler (`ViewWork::arrangements`, en çok kesilen önce) |
| Toplama | Düzenlemelerin hücreleri ve yüz içi birleşmeleri, aday sırasıyla | Çağıran |
| Bağ | `link`: yüzler arası ortak kenar | Çağıran |
| Etiketler, tanıklar | Bileşenler ve etiketleri; etiketsiz ya da çelişen bileşenin tanık ışını | Çağıran |
| Halkalar | `rings`, yüz başına | Çağıran |

`--measure-core`'un sütunları bunların toplamıdır: taşkın = yayılmadan kesit dizinine kadar; kamalar; düzenlemeler; "bağ, etiket, halka" = izler, toplama, bağ, etiketler, tanıklar, halkalar.

## 2. Ölçüm yolu

- **Kanca** (`tetra::visibility::set_view_probe`, `ViewPart`). `ops::set_op_probe`'un desenidir: iş parçacığına bağlı bir işlev görüşün parçalarını söyler; çekirdek saat okumaz, bir parça sonrakine kadar sürer. Kama, örtü birimi ve düzenleme parçalarını onları yapan iş parçacığında söyler; tek işçide (`OneThread`) bütün parçalar sırayla söylenir. Kanca görüşü değiştirmez: ölçüm her görüşte kancalı tek işçili görüşün sayılarını 10 işçili görüşünkilerle karşılaştırır.
- **Ölçüm** (`--measure-view`; `rust/tetra-viewer/src/measure.rs` `view_parts_report`). Her görüş için 10 işçide evreler (`view_phases`, üç görüşün en iyisi, bir saniyeyi aşanda bir); tek işçide kancayla parçalar (her parça üç görüşün en iyisi); en büyük düzenleme birimi, boyları ve parçaları; en uzun kama ve örtü birimi; en uzun bağ ve halka. Kancanın bedeli gürültü içindedir: standart sahnenin yukarı görüşü tek işçide kancayla 307 ms, kancasız 311 ms (T1.25'in görev dosyası, aynı gün).
- **Sahneler** (K32). Standart sahne (gömülü şehir, tohum 1, zarf w = 0,1) 200, 800 ve 1.600 kutuda, ölçümün dört gözünden (köşe, çatı, sokak, yukarı). Genel sahne (`Clutter::MEASURED`: 200 gövde ve 4 büyük gövde, w = 0,1) küpün sekiz köşesinden merkeze bakan gözlerle (45°, 16:9). `--measure-core` artık yukarı gözünü her boyda ölçer.

## 3. Evrelerin içi

**10 işçide evreler** (ms; standart sahne):

| Görüş | Görüş | Taşkın | Örtünün birimleri | Kamalar | Düzenlemeler | Bağ, etiket, halka |
|---|---|---|---|---|---|---|
| 200, yukarı | 145,9 | 27,3 | 19,1 | 22,9 | 45,5 | 50,2 |
| 800, yukarı | 1.200,6 | 113,6 | 85,4 | 125,1 | 425,4 | 536,4 |
| 1.600, yukarı | 4.109,1 | 149,0 | 78,9 | 288,2 | 1.552,6 | 2.119,4 |
| 200, köşe / çatı / sokak | 4,8 / 2,3 / 3,3 | | | | | |
| 800, köşe / çatı / sokak | 16,0 / 6,9 / 20,3 | | | | | |
| 1.600, köşe / çatı / sokak | 31,9 / 36,0 / 24,1 | | | | | |

**Tek işçide parçalar** (ms; yukarı göz; kancayla):

| Parça | 200 | 800 | 1.600 | 200 → 800 |
|---|---|---|---|---|
| Yayılma | 3,6 | 16,8 | 54,1 | 4,7 kat |
| Örtünün kurulumu | 0,3 | 1,9 | 4,5 | |
| Örtünün birimleri | 19,7 | 100,5 | 115,1 | 5,1 |
| Silüetler | 4,8 | 27,0 | 51,8 | 5,6 |
| Kesit dizini | 0,4 | 2,0 | 4,5 | |
| Kamalar | 146,4 | 817,7 | 1.895,9 | 5,6 |
| İzler | 2,2 | 31,8 | 120,0 | **14,5** |
| Düzenlemeler: bölgeler / kesme / uyum | 6,3 / 20,7 / 1,9 | 34,0 / 91,3 / 11,2 | 77,6 / 193,4 / 20,5 | 5,4 / 4,4 / 5,9 |
| Düzenlemeler: kaynaklar | 33,0 | 376,4 | 1.383,7 | **11,4** |
| Düzenlemeler: hücreler / kurulum, frustum, dokunma | 12,3 / 5,9 | 54,3 / 26,6 | 117,5 / 51,6 | 4,4 / 4,5 |
| Toplama / bağ / etiketler | 0,6 / 2,0 / 0,3 | 5,1 / 11,5 / 2,3 | 4,7 / 25,2 / 6,1 | |
| Halkalar | 40,9 | 503,0 | 1.949,0 | **12,3** |
| Görüş | 306,8 | 2.116,0 | 6.082,3 | 6,9 |

- **Boylar** (200 → 800 → 1.600): ulaşılan tet 9.269 → 38.461 → 77.889; aday 584 → 2.306 → 4.577; silüet ve kama 1.168 → 4.612 → 9.154; iz 1.431 → 5.818 → 11.736; hücre 10.277 → 42.370 → 85.977. Hepsi kutu sayısıyla doğrusaldır (×3,9–4,2).
- **En büyük düzenleme zeminin üst yüzüdür** (2 üçgen): 200 kutuda 42,1 ms (düzenlemelerin %52'si; 481 iz ve koşu, 3.095 parça, 1.635 doğru, 199'u bölme doğrusu), 800'de 427,4 ms (%72), 1.600'de 1.504,9 ms (%82). İçinde kaynaklar 23,2 / 335,9 / 1.302,8 ms'dir. Düzenleme yüz başına tek birimdir: 10 işçide düzenlemeler evresi bu birimin süresidir.
- **Zeminin halkaları** 33,0 / 469,9 / 1.887,4 ms: halkaların %81–97'si.
- **Örtünün en uzun birimi** 16,8 / 84,1 / 81,5 ms'dir: zeminin birimi, önündeki bütün birimler sırayla çıkarılır (`CoverJob::unit`, yakın × parça). 10 işçide örtünün birimleri evresi bu birimin süresidir (19,1 / 85,4 / 78,9 ms).
- **Kamalar işçilere dağılır** (10 işçide 6,4–6,6 kat; en uzun kama 1,9 / 5,3 / 10,2 ms). Demet başına süre sabittir (0,67 / 0,68 µs); kama başına demet 187 → 262'dir (×1,4). Kör kamalar (hiçbir koşusu görünmeyen) kamaların %28–30'u, demetlerin %11'idir.
- **Öbür gözler** 2–36 ms'dir; görüş bütçeyi yalnız yukarı gözde aşar.

## 4. Büyümenin nedeni

Boylar doğrusal büyür; üç parça kareseldir (200 → 800'de 11–15 kat):

- **Kaynaklar** (`cut`, `holding`). Bir parçanın etiket kaynakları, kenarının doğrusunu tutan izlerdir ve koşulardır. Doğru başına bir kez bulunur ama her doğru için bütün izler ve koşular sınanır: doğru × grup. Zeminde 1.635 × 481 = 0,79 milyon → 6.324 × 1.847 = 11,7 milyon sınama (×14,8, hesap); süre ×14,5.
- **Halka adları** (`rings`). Halkanın her kenarı, kenarını tutan adlı doğruların en küçüğüyle adlanır; her kenar için yüzün bütün doğruları taranır: kenar × doğru. Ayrıca halkanın başlangıcı her halkada eşlemenin başından aranır (halka × nokta).
- **İzlerin çift ayıklaması** (`view_with`, `traces.contains`): iz × iz.

Kalan parçalar doğrusala yakındır (×4,4–5,9). Doğrusalın üstündeki pay iki yerdendir: kama başına demetin artması (yoğun şehirde kama düzlemi daha çok tetten geçer) ve büyüyen ağda önbellek (yayılmada tet başına süre 0,39 → 0,44 µs, silüetlerde aday başına ×1,4).

## 5. Genel sahne

Küpün sekiz köşesinden (ms; 10 işçi):

| Göz | Görüş | Taşkın | Örtünün birimleri | Kamalar | Düzenlemeler | Bağ, etiket, halka | Örtünün en uzun birimi (tek işçi) |
|---|---|---|---|---|---|---|---|
| 0 | 327,8 | 101,1 | 58,1 | 101,1 | 48,8 | 76,8 | 28,1 |
| 1 | 345,5 | 60,6 | 24,1 | 111,6 | 45,9 | 127,4 | 14,1 |
| 2 | 142,2 | 44,8 | 27,6 | 23,3 | 33,7 | 40,4 | 18,8 |
| 3 | 318,8 | 125,8 | 89,3 | 84,6 | 40,5 | 67,9 | 73,7 |
| 4 | 317,0 | 61,5 | 24,4 | 118,6 | 47,0 | 89,9 | 14,5 |
| 5 | 360,4 | 51,3 | 22,1 | 131,2 | 58,6 | 119,3 | 15,8 |
| 6 | 202,1 | 47,9 | 20,4 | 66,8 | 32,2 | 55,2 | 15,0 |
| 7 | 539,8 | 182,4 | 149,5 | 166,6 | 75,6 | 115,2 | 109,1 |

- Genel sahne şehirden ağırdır: 1.166–2.451 aday, 885–2.316 silüet, 14–41 bin hücre. Tek işçide görüş 0,33–2,27 s; kamalar %43–64, örtünün birimleri %8–31'dir.
- **Kamalar** 10 işçide 6,1–6,9 kat hızlanır. Kama başına bakılan üçgen 36–340'tır (şehrin yukarı görüşünde 16): büyük gövdelerin üçgenleri kesit dizininde geniş kutulardır.
- **Halkalar ve kaynaklar** tek işçide 31–91 ve 26–70 ms'dir; büyük yüz yoktur, karesel pay küçüktür.
- Bütçe (K7) genel sahnenin bu boyu için hedef değildir; iyileştirmeler orada da ölçülür ve yavaşlatmamalıdır (K32).

## 6. Adaylar

### 6.1 Aday 1: doğruların düzleme göre dizini (T1.25b'de uygulandı)

- **Yol.** Gözden geçen iki düzlem ancak normalleri paralelse birdir. Normalin bileşenleri ortak bölenlerine bölünür, ilk sıfır olmayanı artı yapılır: anahtar budur, eşitliği kesindir. Yüzün doğruları anahtarlarıyla öbeklenir. *Kaynaklar:* bir doğruyu tutan izler ve koşular, doğrunun öbeğindeki düzlemli olanlardır (tarama yerine öbek). *Halka adları:* kenarı tutan doğrular kenarın doğrusunun öbeğidir; ad ve "ilk kesen doğru" öbekten okunur. *Halkanın başlangıcı:* eşleme bir imleçle sırayla gezilir (boşalan kayıt geri dolmaz, sıra aynıdır). *İzler:* çift ayıklama (yüz, anahtar, örtülü yan) kovasında yapılır, sıra ilk görülendir.
- **Neden aynı.** Kenarın iki ucu ayrı ve yüzün düzlemindedir, göz o düzlemde değildir: bir düzlem kenarı ancak kenarın doğrusunun düzlemiyse tutar. Normali geniş (derin göz) bir doğru varsa yüz bugünkü taramaya döner.
- **Prototip** (ortam değişkeniyle açıldı). Kâhinler açıkken yeşil: `kamera.txt` ve `sehir-gorus.txt` bütün sütunlarıyla (`rust/tetra-viewer/tests/camera.rs`), `rust/tetra/tests/camera.rs` (`the_splits_keep_what_is_seen` dahil), `sector_view.rs`, `visibility.rs`. Hücreler değişmez.

| Görüş (10 işçi) | Önce | Prototip | Zeminin kaynakları, tek işçi | Zeminin halkaları, tek işçi |
|---|---|---|---|---|
| 200, yukarı | 145,9 ms | 91,8 ms | 23,2 → 4,4 | 33,0 → 6,4 |
| 800, yukarı | 1.200,6 ms | 423,2 ms | 335,9 → 20,5 | 469,9 → 25,9 |
| 1.600, yukarı | 4.109,1 ms | 833,8 ms | 1.302,8 → 38,6 | 1.887,4 → 41,0 |
| Genel sahne, sekiz köşe | 142–540 ms | 115–462 ms (−%10…−%19) | | |

- 200 kutuda yukarı görüşün düzenlemeleri 45,5 → 28,3, bağ, etiket ve halka 50,2 → 14,3 ms; izler tek işçide 2,2 / 31,8 / 120,0 → 0,8 / 3,0 / 10,4 ms. Öbür şehir gözleri gürültü içindedir (±2 ms). 800'ün 200'e oranı 8,2'den 4,6'ya iner.
- **Uygulama** (T1.25b; `gorus-duzenlemesi.md` "9."). Öbek en az 16 iz ve koşulu yüzde kurulur: ilk uygulamada her yüz öbeklenince köşe gözü tek işçide 9,9 → 10,6 ms uzadı (ortak bölen hesabı). `--measure-core 200`, dönüşümlü üç turun ortancası: yukarı göz 1 / 10 işçide 279,0 / 134,5 → 228,4 / 88,1 ms; köşe, çatı ve sokak %94–101, yalnız çatı 10 işçide 2,0 → 2,2 ms (önceki turda 2,0 → 1,9). `--measure-view` (bir koşu): yukarı göz 82,1 / 393,5 / 797,3 ms (200 / 800 / 1.600), genel sahnenin sekiz gözü 101–452 ms.

### 6.2 Aday 4: örtünün büyük biriminde erken "görülür" (T1.25c'de uygulandı)

- **Yol** (`CoverJob::unit`). Yakın birimler bulunduktan sonra, çıkarmadan önce birimin konisinin içinden örnek yönler denenir (prototipte frustumdaki çokgenin merkezinden köşelerine ve kenarlarına doğru 1 + 5 × 4 × köşe yön). Tamsayı yön çokgenin kenar düzlemlerinin kesin içinde ve her yakın birimin kapalı konisinin kesin dışındaysa (bir düzleminin kesin dış yanında) yön ve çevresi kalır: karar `Seen`, çıkarma yapılmaz. Örnek tutmazsa bugünkü çıkarma sürer.
- **Neden aynı.** Böyle bir yönün çevresi bütün yakın birimlerin dışındadır; çıkarma da orada alanlı parça bırakır ve `Seen` der. Tek fark parça sınırıdır (`MAX_PIECES`): bugünkü yol orada `Unknown` der, örnek `Seen`. İkisi de adayı tutar; adaylar, silüetler ve görüş aynıdır, örtünün sayıları değişebilir.
- **Prototip** (aday 1 ile birlikte; kâhinler yeşil, "8."). Şehirde örtünün en uzun birimi 200 / 800 / 1.600 kutuda 16,8 / 84,1 / 81,5 → 0,07 / 0,78 / 2,45 ms; 10 işçide yukarı görüşün taşkını 26,7 → 6,1, 112,2 → 32,0, 146,7 → 68,1 ms; görüş 91,8 → 74,2, 423,2 → 335,9, 833,8 → 764,6 ms. Seyrek örnekle (1 + 4 × köşe) 800'de örnek tutmadı.
- **Genel sahnede** taşkın 10 işçide köşe 2'de 45,6 → 16,8, 3, 4, 5, 6'da %13–20 kısalır; 0, 1 ve 7'de 101,5 → 125,0, 52,6 → 61,5, 183,0 → 194,1 ms uzar. Uzun birimler gizli ya da ince büyük yüzlerdir: örnek hiç tutmaz, bedeli çıkarmanın üstüne eklenir.
- **Uygulama** (T1.25c; `ortme.md` "3." Örnek yön). Prototipin gizli yüzlerdeki bedeli, örneğin yakın birimleri keşif sırasıyla sınamasındandı. Örnekler en az 16 yakın birimi olan birimde, birimler alana göre sıralandıktan sonra denenir; son örten birim önce sınanır: örtülü örnek çoğu kez ilk birimde düşer. `--measure-core 200` (dönüşümlü üç tur, ortanca): yukarı göz 1 / 10 işçide 222,6 / 85,3 → 204,8 / 67,9 ms; köşe ve sokak 10 işçide +0,3 ve +0,2 ms (turlar örtüşür; örtünün kuralı %5 ya da 0,5 ms'dir, K28), öbürleri %100–102. `--measure-view`: yukarı göz 69,0 / 321,9 / 700,1 ms (200 / 800 / 1.600); genel sahnenin sekiz gözü 10 işçide %3–27 kısalır (köşe 2'de 100,7 → 73,1, 7'de 452,0 → 410,1 ms), uzayan yok.

### 6.3 Aday 3: halkalar işçilerde ve büyük yüzün ucuz parçaları (T1.25d'de uygulandı)

- **Halkalar** yüz başınadır ve yalnız yüzün parçalarını ve görünürlüklerini okur: yüz başına bir iş birimi olur, sonuçlar yüz sırasıyla toplanır (K4). Aday 1'den sonra 200 kutuda halkalar tek işçide 10,1 ms (zemin 6,4), 800'de 40,6 (zemin 25,9): 10 işçide süre zeminin halkasıdır. Zeminin halkasında kenarın ikizi parçaların kenar eşlemesinde aranır (`edges`, 18 bin kayıt); ikiz düzenlemenin birleşmelerinden hazır alınırsa ~%50 kısalır (hesap).
- **Bağ, etiketler, toplama** 200 kutuda 3,0, 800'de 18 ms'dir; bağ yüz çifti başınadır ama birleşim sırası bileşenlerin sırasına girer. Bu görevde tek iş parçacığında kalır.
- **Zeminin düzenlemesinin sonucu değiştirmeyen kısaltmaları** (hesap; aday 1'den sonra zeminin birimi 200 kutuda 23,6 ms, 800'de 110,5):
  - *Kaynaklar* (4,4 / 20,5 ms): izin iç yanları (`inner`) her sınamada yeniden bulunur (iki yüklem); iz başına bir kez bulunur, öbeğin listesi kopyalanmaz: ~1,5 / ~7 ms.
  - *Hücreler* (3,7 / 15,8 ms): köşenin f64 konumu ve ışını parçanın her köşesinde yeniden hesaplanır (nokta başına ~3 kez); nokta başına bir kez: ~1,5 / ~6 ms.
  - *Bölgeler* (5,7 / 31,4 ms): `touches` bölgenin köşelerinin yanlarını her grup için yeniden bulur; ebeveynden kalan köşeler için yan saklanır: ~3 / ~17 ms.
- **Kazanç** (hesap): 200 kutuda 10 işçide düzenlemeler ~27 → ~19, bağ, etiket, halka ~18 → ~10 ms.
- **Uygulama** (T1.25d). Halkalar `RingJob`'dur (`ViewWork::rings`, havuzda en çok parçalı önce; hücreli görüşte çağıranda); parça kenarlarının eşlemesi sıralı dizidir, ikiz ikili aramayla bulunur (birleşmelerin sırası aynı); izin iç yanları düzenlemenin başındaki `ends`'ten okunur; köşenin konumu ve ışını nokta başına bir kez. Bölgenin köşe yanlarının saklanması yapılmadı (saklamanın bedeli yüklemle yakın, hesap). `--measure-core 200` (üç tur, ortanca): yukarı göz 1 / 10 işçide 206,6 / 67,5 → 200,0 / 59,5 ms; öbür gözler %79–97. `--measure-view`: yukarı göz 61,0 / 280,3 / 623,3 ms; zeminin birimi tek işçide 17,2 ms (bölgeler 5,1, kesme 7,2, kaynaklar 1,9, hücreler 2,2), halkası 5,0 ms; genel sahnenin sekiz gözü 63–388 ms.

### 6.4 Aday 2: büyük yüzün düzenlemesi birden çok birim (T1.25e'de ödünç verme olarak uygulandı)

- **Neden gerekli.** Aday 1, 4 ve 3'ten sonra 10 işçide düzenlemeler evresi zeminin birimidir (~15–19 ms, hesap): 200 kutuda görüşün üçte biri.
- **Yol.** T1.23'ün bölgeleri kesmede birbirinden bağımsızdır. Bir üçgenin bölge ağacı bugünkü sırayla kurulur (bölme doğruları aynı sırayla açılır); yapraklar havuzun boştaki iş parçacıklarına ödünç verilir (`Pool::lend`; T1.17'de hücrenin kabukları gibi), her yaprak kendi nokta tablosuyla keser. Sonra ağaç tek iş parçacığının sırasıyla (bugün bölmeler ve yaprak kesmeleri iç içedir) yeniden gezilir: her bölmenin ve yaprağın açtığı noktalar, açılış sırasıyla, ortak tablodaki kesişim aramasından (`crossing`) geçirilir ve kimliklerini tek iş parçacığındaki sırayla alır; doğrulara kayıt sırası da odur. Uyum, kaynaklar ve hücreler birleşmeden sonradır.
- **Kimlikler neden korunmalı.** Hücrelerin köşe konumu noktayı ilk kuran düzlem çiftindendir; halkanın yürüyüşü birden çok halka kenarının buluştuğu köşede nokta kimliklerinin sırasına bağlıdır (`gorus-duzenlemesi.md` "6."). Birleşme tek iş parçacığının kimliklerini ve sırasını vermezse hücreler değişir: durulur, sorulur (K17, K42).
- **Kazanç** (hesap). Bölgeler ve kesme zeminin biriminin ~%60'ıdır; birleşmedeki kesişim araması kesmenin ~%25'i (tahmin). 200 kutuda zeminin birimi ~15 → ~6–8 ms, 800'de ~74 → ~25 ms. Bedel: en karmaşık aday; çekirdekte yeni bir iş birimi türü (yaprak) ve birleşme.
- **Ölçülen pay** (T1.25e, geçici sayaç, 200 kutu, tek işçi, bütün görüş): kesişim araması 7,2 ms (33.702 çağrı), bölgelerin dokunma sınaması 5,3 ms. Yaprakları kesip kimlikleri yeniden kurmak kesişim aramasını tek iş parçacığında bırakır.
- **Uygulanan** (T1.25e). Büyük yüzün yalnız okuyan parçaları havuzun boştaki iş parçacıklarına ödünç verilir (`Lend`, `ArrangementJob::cut_lent`; görüntüleyicide `Pool::lend`): bölge parçalarının dokunma sınaması (en az 64 grup), parçaların kaynakları (en az 256 parça), yüz içi birleşmeler ve noktaların konumları (en az 1.024). Sonuçlar sırayla toplanır, kimlikler değişmez; kesme ve uyum tek iş parçacığındadır. `--measure-core 200` (üç tur): yukarı göz 10 işçide 59,7 → 57,1 ms, öbür gözler %95–100. `--measure-view`: 58,0 / 282,4 / 594,4 ms (200 / 800 / 1.600). Kazanç hesaptan azdır: bölgeler birimin başında, öbür iş parçacıkları kendi düzenlemelerini bitirmeden koşar; 10 işçide birim tek işçidekinden ~%20 uzundur.

### 6.5 Kalanlar

- **Kamalar** (200 kutuda 10 işçide 23, 800'de 123 ms): işçilere dağılır; demet başına süre sabit, kama başına demet yoğun şehirde artar. Kör kamaların erken elenmesi demetlerin ~%11'ini kazandırır (hesap; kör kamanın koşusu tek bir örtülü koşudur, onu kurmak kamanın aralığından yapılır); kalan, kamanın kendi yöntemidir. Bu görevin adayı değildir; GPU dışarıdadır (`docs/fikirler.md`).
- **Yayılma ve silüetler** (200 kutuda 3,1 + 3,8, 800'de 20 + 28 ms) çağıran iş parçacığındadır; silüetler aday başına birim olabilir (hesap: 800'de ~25 ms kazanç). Sonraya kalır.
- **Genel sahnenin gizli büyük yüzleri** örtüde 28–109 ms'lik birimlerdir; aday 4 onları kısaltmaz.
- **f'nin küçük işleri** (T1.25f; K46). Halkanın içi: kenar adı kenarın doğrusuna bağlıdır, doğru başına bir kez bulunur; çıkışlar eşleme yerine sıralı dizide yığınlardır. Bağ yüz başına iş birimidir (`LinkJob`, `ViewWork::links`): birleşim çiftleri yüz sırasıyla uygulanır. Silüetler ön yüz başına iş birimidir (`SilhouetteJob`, `ViewWork::silhouettes`): göz yanlarının önbelleği yalnız okunur, sonuçlar ön yüz sırasıyla, ilk hata sıradaki ilktir. Parça kenarının ikizini düzenlemenin sonunda hazırlamak denendi, kazancı gürültü içinde kaldı, alınmadı. **Yaprakların ödünç kesimi** de denendi ve alınmadı: kalabalık üçgenin bölgeleri bir kopyada bulundu, yapraklar kendi küçük düzenlemelerinde ödünç iş parçacıklarında kesildi ve köşelerin yanları kaydedildi, asıl geçiş tek iş parçacığının sırasıyla yürüyüp yanları kayıttan okudu (kimlikler aynı; standart 50, zarfsız gömülü 50 ve küçük genel sahnenin 24 görüşünde 2.188 yaprak, görüş ve hücreler aynı). 200 kutunun yukarı görüşünde düzenlemeler 19,8 → 19,6 ms kaldı: kayıttan okumanın bedeli (kesişim araması, parçaların kurulması) kesimin kendisine yakındır; genel sahnede çok üçgenli yüzlerde her kalabalık üçgen düzenlemeyi kopyaladığı için düzenlemeler uzadı (köşe 1'de 35 → 54 ms). `--measure-core 200` (üç tur): yukarı göz 10 işçide 58,1 → 54,7 ms, öbür gözler %97–101. `--measure-view`: 800 kutuda 282 → 260 ms, genel sahnenin sekiz gözü 59–369 ms.

## 7. Öneri: aşamalar ve eşik

| Aşama | İş | 200, yukarı (10 işçi) | 800, yukarı | Sonuç |
|---|---|---|---|---|
| Bugün | | 145,9 ms | 1.200,6 ms | |
| T1.25b | Aday 1 | 82–88 (uygulandı) | 394 (uygulandı) | Aynı; hücreler aynı |
| T1.25c | Aday 4, sıralı birimlerle örnek | 68–69 (uygulandı) | 322 (uygulandı) | Aynı görüş; örtünün sayıları parça sınırında değişebilir |
| T1.25d | Aday 3 | 60–61 (uygulandı) | 280 (uygulandı) | Aynı; hücreler aynı |
| T1.25e | Aday 2, ödünç verme | 57–58 (uygulandı) | 282 (uygulandı) | Aynı; hücreler aynı |

- **Sıra.** Aday 1 kazancın en büyüğü ve en basitidir; büyümeyi doğrusala yaklaştırır. Aday 4 taşkının çoğunu siler. Aday 3 küçük ve güvenlidir. Aday 2 en karmaşığıdır ve 50 ms için gereklidir (hesap): d'den sonra yeniden ölçülür, yine gerekliyse yapılır.
- **Eşik önerisi.**
  - 200 kutuda dört göz 10 işçide 50 ms'nin altında (K7). Hesap ~47 ms'dir; pay dardır, kamalar 23 ms'dir.
  - 800 kutuda yukarı görüş 200'ünkinin en çok 5 katı (görev dosyasında ~4): kamaların kama başına demeti ×1,4 büyür, yöntem değişmeden kamalar 5,3–5,5 kat büyür. Hesap ~4,7 kat.
  - Yavaşlayan yok: görev dosyasındaki gibi; genel sahnenin sekiz gözü de 10 işçide önceki sürenin en çok %105'i (üç turun ortancası).
- **Ulaşılamazsa.** e'den sonra 50 ms tutmazsa kalan pay kamalardadır; durulur, sorulur (kamaların ayrı bir araştırması).

## 8. Açık noktalar

- Aday 4'ün prototipi aday 1 ile birlikte kâhinlerden geçti (`rust/tetra/tests/camera.rs` `the_cover_keeps_what_is_seen` dahil, `sector_view.rs`, görüntüleyicinin `camera.rs`); uyarlanır örnek ayrıca sınanır.
- Aday 2'nin birleşmesinin bedeli tahmindir; yaprak sayısı ve boyu (`LEAF_GROUPS`) aynı kalır, iş birimi yapraktır.
- Hücreli görüş (`SectorView`) aynı düzenleme ve halka kodunu kullanır; aday 1 ve 3 ona da uygulanır, ölçümü T1.24'ten sonradır.

## 9. Sonuç (T1.25'in kapanışı, K47)

| Görüş (10 işçi) | Başlangıç | Sonra |
|---|---|---|
| Standart sahne 200, yukarı (`--measure-core 200`, üç turun ortancası) | 128,8 ms | 55,7 ms |
| Aynısı, tek işçi | 267,7 ms | 195,5 ms |
| Standart sahne 800 / 1.600, yukarı (`--measure-view`) | 1.201 / 4.109 ms | 260 / 566 ms |
| Standart sahne 200, köşe / çatı / sokak | 4,0 / 2,1 / 3,2 ms | 3,3 / 1,8 / 2,6 ms |
| Genel sahne, sekiz köşe | 142–540 ms | 59–369 ms |

- **Eşik.** 50 ms tutmadı; 800 / 200 oranı 4,8'dir (en çok 5 kat tutar). Kalan pay: kamalar 21, zeminin düzenlemesi 20 (kesme ve bölgeler, tek birim), bağ-etiket-halka 8, taşkın 6 ms. Kamaların hızı ayrı araştırmadır (`docs/fikirler.md`).
- **Yavaşlayan yok.** Dönüşümlü üç tur: `--measure-core 200`'ün görüşleri 1 ve 10 işçide başlangıcın %43–100'ü; `the_city_views_measured`'ın 14 satırı %39–96, kamera paketleri aynı.
