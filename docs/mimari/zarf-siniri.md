# Zarfın sınırı (Z6)

Tür S, T (K4, K10, K32, K33, K36, K39; T1.18). Zarflı kabuğun kurmasında kesilen üçgenin kalan kısmının sınırı: bugünkü yazımı ve ölçümü ("1.", "2."; T1.18a, S) ve satırsız sınırın tasarımı ("3."; T1.18b, T). Zarfın kodu `rust/tetra/src/intersect/envelope.rs`'tir. "3."teki sayılar tahmindir.

## 1. Bugünkü sınır

Kesilen üçgenin m. düzey kafesi n = 2^m satırdır; hücre en çok w kadardır. Kesilen üçgen başına:

| Evre | Kod | İş |
|---|---|---|
| Arama | `row_search` (`Facing::rows`) | Yakın parça ve hücre türü başına satır satır koşu |
| Sınır | `row_steps`, `sides`, `number`, `chain`, `straighten` | Koşulardan birim adımlar, kenarların kalan parçaları, köşelerin numarası, döngüler, doğrudaş adımların birleşmesi |
| Kirişler | `chords` | Adımların yerine en çok bir hücre derin kirişler |
| Kalan | `triangulate`, birleştirme | Kalan parçanın üçgenlenmesi ve yüzey |

- **Arama ve sınır satır sayısıyla büyür.** Çıktı küçüktür: standart sahnede w = 0,03'te kirişlerden sonra kesilen üçgen başına 7 köşe kalır.
- **Kararlar kesindir.** Koşunun uçları satır başına i128 ile bulunur; f64 süzgeçtir.

## 2. Satır başına iş olmadan aynı çıktı (T1.18a)

- **Satırlar bellek ayırmaz.** `row_steps` satırın koşularını ve adım aralıklarını satırdan satıra yeniden kullanılan tamponlarda tutar.
- **Adımların sırası sayımla.** Adımlar önce sütuna göre sayılarak dağıtılır, sonra her sütun kendi içinde sıralanır (`sorted_steps`). Sıra bütün adımların sıralanmasınınkidir; kenarların sırası döngülerin izlenişini belirlediği için birebir korunur.
- **Köşelerin numarası sayımla.** Köşeler yüksekliğe göre sayılarak, yükseklik içinde i'ye göre numaralanır (`number`); bütün uçların sıralanması ve uç başına ikili arama kalktı. Numara yalnız köşeyi adlandırır: döngüler kenar sırasıyla izlenir, kararlar konumlara bakar. Kabuk numaradan bağımsızdır.
- **Sınama.**
  - `the_rows_are_the_cells_that_meet`: adımlar hücre aramasınınkidir; numaralı köşelerle izlenen döngüler sıralı numaralamanınkilerle konum konum aynıdır (470 döngü).
  - Ölçüm testi iki sahnenin bütün kabuklarının karmasını yazar: önce ve sonra aynıdır.
  - Aynı ağ denetiminin bütün dizileri yeşildir; sabit dosyalar değişmedi.

**Ölçüm** (`the_boundary_of_the_standard_scenes`, w = 0,03, yarık nesnelerden önce; yüklenen sahnenin bütün kabukları üç turun en iyisi, adım 6 adımın ortancası; arka arkaya iki koşu, önce ve sonra aynı komut):

| Sahne | Kabuk | Sınır, önce / sonra | Arama | Tek gövdenin adımı, önce / sonra |
|---|---|---|---|---|
| Standart, 200 kutu | 200 | 176,6 / 69,1 ms | 35,1 / 32,9 ms | 2,10 / 1,75 ms |
| Genel, `Clutter::MEASURED` | 93 | 31,7 / 14,0 ms | 31,8 / 30,9 ms | 9,21 / 9,29 ms |

- **Sınır** standart sahnede 2,6, genel sahnede 2,3 kat kısalır. Payın çoğu köşe dizinindeydi: standart sahnede tur başına 94,9 ms'den 25,8'e (geçici sayaçla, bir koşu).
- **Tek kutunun adımı** %17 kısalır. Genel sahnede yürüyen gövdenin adımını başka evreler belirler; fark koşudan koşuya oynamanın içindedir (8,9–9,6 ms).
- **Sonra kalan** (aynı test; ms, bütün kabuklar):

| Sahne | w | Arama | Sınır | Kirişler | Kalan | Kirişten sonra köşe | Tek gövdenin adımı |
|---|---|---|---|---|---|---|---|
| Standart | 0,03 | 32,9 | 64,6 | 0,6 | 8,3 | 11.200 | 1,61 ms |
| Standart | 0,1 | 13,4 | 19,3 | 0,7 | 6,3 | 11.200 | 1,81 ms |
| Genel | 0,03 | 30,9 | 14,1 | 24,4 | 32,7 | 21.540 | 9,49 ms |

Standart sahnede satırla orantılı iş (arama ve sınır) kurmanın %92'si (w = 0,03) ve %82'sidir (w = 0,1).

## 3. Satırsız sınır: tasarım (T1.18b)

### 3.1 Fikir

- **Bir parçanın çıkan hücreleri dışbükeydir.** Bir duvar parçasının ve hücre türünün çıkardığı hücreler, (i, j) düzleminde yarı düzlemlerle tanımlı dışbükey bir çokgenin tamsayı noktalarıdır. Satırdaki koşunun ucu, eksenlerin doğrusal biçimlerinin en büyüğünün tavanı ya da en küçüğünün tabanıdır.
- **Sınır sayısal doğru parçalarıdır.** Bir j aralığında birleşimin koşu ucunu tek bir parçanın tek bir ekseni veriyorsa o aralıktaki merdiven sayısal bir doğrudur. Aralıkların uçları olaylardır: etkin eksenin değiştiği, iki parçanın koşularının birleştiği ya da ayrıldığı, koşunun üçgenin kenarına değdiği satırlar.
- **Olaylar ikiye bölerek bulunur.** Olay satırı, bugünkü kesin satır değerlendirmesiyle (`Facing::rows`'un tek satırı) ikiye bölme aramasında bulunur: olay başına O(log n) satır. Olay sayısı parça ve eksen sayısına bağlıdır, satır sayısına değil.
- **Köşeler doğrudan seçilir.** Her sayısal doğru parçasında merdivenin kalan taraftaki köşelerinin dışbükey zarfı sürekli kesirlerle O(log n) adımda kurulur (bir doğrunun altındaki kafes noktalarının dışbükey zarfı; bilinen yöntem). Zarfın köşeleri kesiğin köşeleri, kenarları kirişleridir. Olay satırlarında köşe merdivenin o satırdaki kafes noktasıdır.
- **Kenarların kalan parçaları** (`sides`) da olaylardan çıkar: koşunun 0. satırda, i = 0'da ya da i = n − 1 − j'de üçgenin kenarına değdiği j aralıkları doğrusal eşitsizliklerdir.
- **Sonrası aynıdır.** Döngüler, üçgenleme ve birleştirme bugünkü koddur.

### 3.2 Kesinlik

- Kararlar bugünkü gibi i128'dedir. Olay arama tek satırı değerlendirir: jβ (2^16 · 2^82) ve sınırlar 2^125'in altında kalır, `narrow`'un hesabıdır.
- Sürekli kesirler eğimi (β/α, ikisi de 2^82'nin altında) Öklid adımlarıyla açar; ara değerler küçülür, taşma yoktur. Uç değerleri satırın kesin değerlendirmesiyle sınanır.
- Yeni yüklem gerekmez; kesin yüklemler değişmez (`docs/kurallar-tet-agi.md` "2.").

### 3.3 Güvenceler

- **w içinde (pay).** Çıkan hücre kümesi bugünkünün aynısıdır: koşu uçları aynı kesin değerlendirmenin değerleridir. Köşeler merdivenin kalan taraftaki köşeleridir: kalan hücrelerin köşesi oldukları için zarfın dışındadırlar. Kiriş, bugünkü kiriş gibi yalnız kalan alanı alır: sayısal doğrunun kalan taraftaki köşelerinin zarf kenarı merdivenin kalan tarafında ve en çok bir hücre derindir. Kalan kısım, zarfın dışındaki kalan hücrelerin birleşiminin içinde kalır.
- **Başka parçaya değmeyen kiriş.** Kiriş, birleşimdeki boşluğun en az iki hücre olduğu aralıkta alınır. Boşluk iki doğrusal biçimin farkıdır; aralığın iki ucunda sınanır. Yetmeyen yerde aralık olay satırında bölünür.
- **Kapalı.** Süpürme her bileşen için kapalı bir çokgen verir; üçgenin kenarlarıyla kapanış bugünküdür.
- **Uyumlu.** Komşu üçgenlerin ortak kenardaki köşeleri üçgenlemede bugünkü gibi birbirine eklenir. Kenarın kalan parçaları her üçgenin kendi kafesiyle kesin bulunur.
- **Kâhin.** Bugünkü satır yolu testte kâhin kalır (satırlar için hücre aramasının kaldığı gibi). Rastgele örneklerde ve ölçüm sahnelerinde şunlar sınanır:
  - yeni köşeler merdivenin köşeleridir;
  - her kiriş bugünkü `valid`'in koşullarını sağlar;
  - kalan kısım bugünkü kalan hücrelerin içindedir.

  `check_mode` her değişiklikten sonra kabuğun duvarlara w'den uzak olduğunu denetlemeyi sürdürür.

### 3.4 Kabuk değişir

- Köşeler bugünkü açgözlü kirişlerin seçtiklerinden farklıdır: bugün kiriş sabit köşeden başlar ve en çok 8 köşe ileriye bakar; zarf kenarı her doğruda en uzunudur. Köşe sayısı aynı ya da azdır (tahmin).
- Zarflı sabit satırlar yenilenir (K10): `yarik.txt`'nin `<tür>e` satırları ve onları okuyan denetimler (`rust/tetra/tests/gap.rs`, `same_mesh.rs`). Yenileme gerekçesiyle başlığa ve commit'e yazılır, kullanıcıya bildirilir.

### 3.5 Beklenen kazanç (tahmin)

Dayanak "2."nin son tablosudur. Yeni iş kabuk başına çift hazırlığı (`Facing::new`, ~4,5 µs; `zarf-compute.md` "3."), olaylar ve çıktıdır: ~0,03–0,06 ms.

| Sahne | w | Bugün arama + sınır, kabuk başına | Tek gövdenin adımı | Beklenen adım |
|---|---|---|---|---|
| Standart | 0,03 | 0,49 ms | 1,61–1,75 ms | ~1,2 ms (%25–30 kısa) |
| Standart | 0,1 | 0,16 ms | 1,81 ms | ~1,7 ms (%6–7 kısa) |
| Genel | 0,03 | 0,48 ms (kirişler 0,26 ms ayrıca) | 9,5 ms | %5–8 kısa |

- **Çok gövdeli kare** kurmayı T1.17'den beri 10 işçide böler; orada kazanç küçüktür.
- **Daha dar zarfta** satır 2^m ile büyür, kazanç da.

### 3.6 Bedel ve riskler

- **Yeni kesin kod.** Olay süpürmesi, sayısal doğrunun zarfı ve boşluk sınaması: 600–1.000 satır (tahmin). Kâhin bugünkü satır yoludur.
- **Sabit satırlar** yenilenir; kabuğu değiştiren adım önce sorulur (K10, K33).
- **Dar ve uzun şerit** olay sayısını artırabilir: iki parçanın koşusu her satırda birleşip ayrılıyorsa olay satır kadardır. O üçgende bugünkü satır yoluna düşülür; bu çıktıyı değiştirmez, yalnız kazancı düşürür.

### 3.7 Karar

Uygulama (T1.18c) ertelendi (S30, K39). Dar zarf (w ≤ 0,03) sık kullanılırsa ya da büyük sahnede sınır öne çıkarsa yeniden sorulur.
