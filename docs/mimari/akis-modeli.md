# Akış modeli: nesne düzeyinde görünürlük (T3.4f)

Tür S (T3.4f; K70, K71, K73, K84, K91). Çizgi K91 ile kapandı: tek model yüz modelidir, akış kapısı kalktı; bu belge kayıttır. Akış kapısı için ayrı bir model: adayları nesnelerdir, etiketi yüz modelinin verisinden çıkar. Yüz modeli (K71) çizim ve görüntüleyici için kalır (`model.md`). "2."–"6." `tools/train/visibility.py --objects`'te, "8." `rust/tetra-viewer/src/infer.rs`'te uygulandı. Sonuç "10."dadır: doğruluk, eşlik ve süre tutar, akış kapısı tutmaz (S59). Eğitime derin örtülü büyük şehir girdi (K85); verisi "12.", yeniden eğitim "13.", kapı "14."tedir: kapı 6.400 blokta tutar, 25.600 blokta tutmaz. K87'nin oturumlu düzeni ("15.") nesne modeliyle yapılmadı; K91 ile yüz modelinindir (T3.4j). Dikkatin tanısı (T3.4g) "16."dadır.

## 1. Soru

- **Yükleyicinin sorusu.** Bu pozdan hangi nesne, ne kadar görünecek? Yükleyici nesne yükler ve önceliği görünecek alandır (`akis-ve-pop-in.md` "3." Öncelik).
- **Yüz modeli başka soruyu cevaplar.** Hangi yüz görünür? Listesinden çıkan nesne sırası kapıyı tutmadı (T3.4d; `model.md` "3.3", "3.4"). Ağırlığın biçimi kapıyı yalnız ±1 hücre değiştirdi. Küçük bütçede listenin yanlış nesneleri belleği doldurdu. Ağırlık, yüzün puanı ile kutusunun ekran payından kuruluyordu; kutu, örtülü nesnenin görünen alanını çok aşar.
- **Nesne modeli.** Her aday nesneye iki sayı verir: görünme olasılığı p ve görünürse görünen alanın logaritması. Yükleyicinin önceliği beklenen alandır ("5.").

## 2. Adaylar

- **Süzgeç.** Nesnenin bir köşesi yakın düzlemin (gözün 10⁻⁷ önü) önündeyse ve üçgenlerinin o düzlemde kırpılmış hâlinin ekrandaki kutusu ekranla kesişiyorsa nesne adaydır. Yüzlerin yönüne bakılmaz. Görünen bir nesnenin ekranda bir üçgeni vardır, bu yüzden süzgeç tutucudur. Zarfın yarığından içi görünen yüzün (K80) nesnesi de adaydır: iki yüzlü süzgecin sorunu nesne düzeyinde yoktur.
- **Zemin** bir nesnedir. Akışta hep yüklüdür ve benzetim onu saymaz (`akis-ve-pop-in.md` "3."). Eğitimde kolay bir görünür adaydır.

**Ön ölçüm** (T3.4a'nın dizileri ve T3.4d'nin akış yolu dizileri; süzgeç `objects_of`'unki):

| Diziler | Nesne | Aday: ortanca | %95 | ortalama | Görünen nesne: ortanca | ortalama | Süzgecin düşürdüğü görünen |
|---|---:|---:|---:|---:|---:|---:|---:|
| Eğitim, şehir (2.400 görüş) | 101 | 32 | 73 | 35,2 | 12 | 14,1 | 0 |
| Eğitim, karışık (9.600) | 34 | 10 | 28 | 11,6 | 5 | 6,4 | 0 |
| Test, şehir (600) | 101 | 31 | 75 | 34,8 | 11 | 13,1 | 0 |
| Test, karışık (600) | 34 | 8 | 26 | 10,6 | 5 | 6,2 | 0 |
| Akış yolu, 6.400 blok (570) | 6.401 | 1.528 | 1.907 | 1.562 | 27 | 22,9 | 0 |
| Akış yolu, 25.600 blok (570) | 25.601 | 6.332 | 7.091 | 6.398 | 38 | 32,3 | 0 |

- Yüz modelinin aday sayısı 6.400 blokta 3.077, 25.600 blokta 12.700'dür. Nesne adayları onun yarısıdır, altıda biri değil: aday nesne başına ortalama iki yüz adayı düşer.

## 3. Öznitelikler

Nesne başına 14 sayı, kameranın çerçevesinde (`objects_of`). Yüz modelindeki gibi f64'te hesaplanır ve f32'ye çevrilir. Eğitim kümesinin ortalaması ve sapmasıyla ölçeklenir.

1. Nesnenin ağırlık merkezinin yönü (3). Merkez, tutulan üçgenlerinin alanla ağırlıklı merkezidir.
2. Merkezin uzaklığının logaritması.
3. Yüzey alanının uzaklığın karesine oranının logaritması.
4. Göze dönük yüzlerinin katı açısı: Σ alan · cos / uzaklık², her yüz kendi merkezinden; logaritması, 10⁻¹²'den aşağı alınmaz.
5. Kırpılmış ekran kutusu (4, ±1'e) ve ekrandaki payı.
6. Köşelerinin en yakın ve en uzak derinliğinin logaritması.
7. Göz düzleminin nesneyi kesmesi.

- Yüz modelinin normali, bakış kosinüsü ve yüz düzleminin uzaklığı nesnede anlamsızdır. Göze dönük yüzlerin katı açısı onların yerine nesnenin görünebilecek boyunu verir.
- Eğitim verisinde hepsi sonludur. 13.200 görüşün öznitelikleri GPU'da 10,6 s sürer.

## 4. Etiket ve kayıp

- **Etiket** (K67, K71, K73). Nesnenin görünen alanı, görünen yüzlerinin izdüşen alanlarının toplamıdır (ekranın payı). Alanı sıfırdan büyükse nesne görünürdür.
- **Yeni dizi yazılmaz** (T3.4f2). `face_object` nesneyi, `visible_area` alanı verir. Bir nesnenin yüzleri ve üçgenleri dizilerde art arda gelir (`dataset::arrays`). Nesne düzeyindeki etiket T3.4a'nın dizilerinden okunurken çıkar. Diziler belirlenimcidir (K4).
- **Görünürlüğün kaybı.** İkili çapraz entropi, yüz modelininki: görünen nesnenin ağırlığı 2 + 100 · alan, gizli adayınki 1 (`model.md` "2.").
- **Alanın kaybı.** Görünen adaylarda alanın logaritmasının ağırlıklı ortalama kare hatası, aynı ağırlıkla, 0,25 katsayıyla eklenir. Büyük nesnedeki hata yükleyicinin sırasını daha çok bozar. Hedef, eğitimin görünen nesnelerinin log alanının ortalaması ve sapmasıyla ölçeklenir. Ölçek modelin içindedir (`area_mean`, `area_std`) ve dışa yazılır. Alan 10⁻¹²'den aşağı alınmaz; bu bir ekran çözünürlüğü değildir, yalnız logaritmayı sınırlar. Eğitimde en küçük görünen alan 2,1·10⁻¹¹'dir.
- **Piksel altı nesneler** (`docs/fikirler.md`). Eğitim sahnelerinde görünen nesnelerin %0,1–0,2'sinin alanı 1920 × 1080'in bir pikselinden azdır. Görünen alandaki payları 3·10⁻⁹'dur. Kayıpta önemsizdirler, bu yüzden etiketi bir çözünürlüğe bağlamak gerekmez. Akış yolunda paylar 6.400 blokta %1,7, 25.600 blokta %9,2'dir; orada modelin davranışı eğitimden taşınır. Alan çıkışı onları sıranın sonuna koyar.
- **Gizli adayın bedeli** (`docs/fikirler.md` "Gönderilen verinin bedeli"). İlk koşuda gizli adayın ağırlığı sabittir, nesnenin asset boyuyla orantılı değildir. Kapı küçük bütçede tutmazsa ilk denenecek değişiklik budur.

## 5. Çıktı, liste ve politika

- **Liste.** p eşiğe eşit ya da üstündeyse nesne listededir. Eşik, yüz modelindeki gibi kat dışı puanlarda sahne gruplarıyla seçilir (K78, K79). Ölçü "6."nın doğru alanıdır.
- **Öncelik.** Beklenen alan p · exp(m + s · r)'dir: r ikinci çıkış, m ve s ölçektir. Nesnenin ağırlığı bunun milyonda biri olarak yazılır, en az 1.
- **Dosya ve politika değişmez.** `--model-sets`'in dosyası (`tetra-model-sets 2`, kare başına nesne ve ağırlık) ve benzetimin model politikaları T3.4d'ninkilerdir (`model.md` "3.3", "3.4"). M<d>+8 önündeki görüşlerin ağırlıklarını toplar ve büyükten küçüğe sıralar. V<k> de penceredeki pikselleri böyle toplar. Kalan bellek Z0, Z2, Z2+Z0 ya da Z1+Z0 ile dolar. Kapı bant 16, gecikme 2, d = 2 ve 4 iledir.
- **Sıranın ölçüsü** (`priority_report`). k, görüşün görünen nesne sayısıdır. Rapor, ilk k adayın görünen alanın ne kadarını kapladığını verir. Adaylar üç anahtarla sıralanır: beklenen alan, yalnız puan, puan × kutunun ekran payı (T3.4d'nin en iyi ağırlığına benzer). Ayrıca görünen adaylarda log alan hatasının ortancası verilir. Bu sayılar kabule girmez. Beklenen alan kutudan iyi değilse politikanın ağırlığı o kutuyla da denenir.

## 6. Ölçü

- **Doğru alan** (K73'ün A'sı, nesne düzeyinde). Listedeki nesnelerin görünen alanı, görüşün görünen alanına bölünür. Bir nesneyi listelemek bütün yüzlerini listelemektir; listedeki nesneler derinlik testiyle çizilince ölçü budur. Basamaklar K73'ündür. Kabulde ilk basamak aranır: ortalama ≥ %90, en kötü %5'lik görüşlerin ortalaması ≥ %75.
- Kesinlik, yakalama oranı, listenin adaylara oranı ve görüş başına listelenen, görünen ve aday nesne sayıları raporlanır. Eğitim sahnelerindeki aynı sayılar yanındadır (K74). Bütün adaylar satırı süzgecin tavanıdır: süzgeç görünen nesne düşürmediği için %100'dür.

## 7. Süre (hesap)

- **25.600 blok.** Yüz modelinin dikkati 12.700 adayda katman başına 29 ms'dir ve aday sayısının karesiyle büyür (`model.md` "3.4"). Nesne adaylarının ortancası 6.332'dir: (6.332 / 12.700)² · 29 ≈ 7,2 ms, üç katmanda ~22 ms. Geçişin geri kalanı yüz modelinde %9'dur (8,6 ms) ve aday sayısıyla büyür: ~4 ms. Toplam ~26 ms, %95'lik görüşlerde (7.091 aday) ~32 ms (hesap).
- **6.400 blok.** 1.528 adayda ~2–3 ms (hesap).
- Kapının sınırı 33–67 ms'dir. Ölçülen süre "10.2"dedir.

## 8. Çıkarım (T3.4f4)

- **Dışa yazım.** `candidates.txt` `objects`'tir. Eşlik için test görüşlerinin aday nesneleri (`candidate_object.npy`, sahnedeki nesne numarası), ham öznitelikleri, puanları ve ikinci çıkışı (`area_scores.npy`) yazılır. `weights.txt` başlığın iki çıkışını ve alanın ölçeğini taşır.
- **WGSL.** Nesne başına bir iş parçacığı öznitelikleri hesaplar: önce yüzleri (katı açı), sonra üçgenleri (kutu, derinlik), ikisi de art arda. Nesnelerin yüz ve üçgen aralıkları sahne yüklenirken `face_object`'ten bir kez çıkar. Sıkıştırma, gömme ve katmanlar yüz modelininkilerdir; başlık iki çıkışlıdır.
- **Eşlik.** Aday kümeleri, öznitelikler, iki çıkış ve basamakların listeleri PyTorch'unkiyle karşılaştırılır.
- `--model-sets` nesne modelinde ağırlığı beklenen alandan (`--weight expected`, varsayılan) ya da puan × kutudan (`box`) yazar ("5."). Pencere nesne modelini yüklemez: çizdiği yüz modelinin listesidir (K84).

## 9. Komutlar ve sınama

- **Eğitim.** `python -I -u -B tools/train/visibility.py <veri dizini> <çıktı> --objects --epochs 30 --folds 4 --groups --export <dışa yazım>`. `--objects`, `--pairs` ve `--two-sided` ile birlikte verilmez. Veri T3.4a'nın dizileridir (`model.md` "1."). Süre son model ve dört kat modeliyle ~10–15 dk'dır (tahmin: görüş başına ~16 aday, yüz modelinin onda biri).
- **Boya göre yığın** (`--bucket`; T3.4f7). Eğitim görüşleri 16'lık yığınlarla işler; yığındaki her görüş yığının en çok adaylı görüşüne kadar dolgu alır. `--bucket` bir turun görüşlerini aday sayısına göre sıralar (eşitler karıştırılmış sırayla), yığınlara böler ve yığınların sırasını karıştırır. Seçenek verilmezse yığınlar ve rastgele sayılar eskisidir. Süre "12."dedir.
- **Duman sınaması** (CPU, küçük plan; `model.md` "1.3"). 2 tur eğitim, dışa yazım ve rapor çalışır; yüz modelinin yolu (`--two-sided`) değişmedi.

## 10. Sonuç (T3.4f3–T3.4f5)

Ölçüm makinesi (K3), RTX 3060, Vulkan; eğitim 30 tur, kat dışı 4 kat, sahne grupları (K78, K79). Veri T3.4a'nınkidir (40 eğitim, 4 test sahnesi). Son model 170 s, katlar 4 × 127–176 s; toplam ~12,5 dk.

### 10.1 Doğruluk ve sıra (T3.4f3)

Test görüşleri (tür başına 600); eşik kat dışı puanlarda seçildi. Bütün adaylar satırı %100'dür: süzgeç görünen nesne düşürmez.

| Basamak | Eşik | Tür | Doğru alan: ortalama | En kötü %5 | Liste / aday | Kesinlik | Yakalama |
|---|---:|---|---:|---:|---:|---:|---:|
| %90 / %75 | 0,0029 | şehir | %99,90 | %97,99 | 0,64 | 0,59 | 0,995 |
| %90 / %75 | 0,0029 | karışık | %99,28 | %85,67 | 0,91 | 0,63 | 0,988 |
| %95 / %85 | 0,0017 | şehir | %99,94 | %98,89 | 0,66 | 0,57 | 0,997 |
| %95 / %85 | 0,0017 | karışık | %99,39 | %87,75 | 0,93 | 0,63 | 0,991 |
| %99 / %95 | 0,0001 | şehir | %99,98 | %99,60 | 0,80 | 0,47 | 1,000 |
| %99 / %95 | 0,0001 | karışık | %99,87 | %97,31 | 0,98 | 0,60 | 0,999 |

- **Üç basamak da testte tutar.** İlk basamağın eşiğinde kat dışı puanlar şehirde %99,79 / %95,81, karışıkta %99,39 / %87,81'dir; eğitim sahnelerinde %100 / %99,99 ve %100 / %100. Sahne çiftlerinin ilk basamağı tuttuğu pay şehirde 1,000, karışıkta 0,960'tır.
- **Eşik çok düşüktür.** Model gizli adayların bir kısmını emin puanlar: testte gizlilerin puan ortancası 0,002, %90'lık dilimi 0,80. Basamağı kaçan görüşleri tutmak için eşik 0,003'e iner; liste uzar.
- **Sıra** (`priority_report`, test). Görünen nesne sayısı kadar ilk aday görünen alanın şehirde %99,40'ını, karışıkta %93,77'sini kaplar (beklenen alanla). Yalnız puanla %98,43 ve %91,55, puan × kutuyla %98,85 ve %95,24'tür. Log alan hatasının ortancası 0,35 ve 0,55'tir.

### 10.2 Eşlik ve süre (T3.4f4)

- **Eşlik** (`--infer`, 1.200 test görüşü). Aday kümeleri her görüşte PyTorch'unkidir; hiçbir basamakta iki yanda farklı listelenen nesne yoktur. Farkların en büyüğü öznitelikte 3,2·10⁻⁴ (en yakın derinliğin logaritması), puanda 1,9·10⁻⁵, ikinci çıkışta 1,7·10⁻⁵'tir. Yüz modelinin eşliği değişmedi.
- **Süre** (GPU boşken, zaman damgası, görüş başına 5 sorgunun ortancası):

| Görüşler | Aday: ortalama | GPU ms: ortanca | %95 | En uzun |
|---|---:|---:|---:|---:|
| Test, şehir | 35 | 0,36 | 0,39 | 0,43 |
| Test, karışık | 11 | 0,78 | 0,85 | 1,34 |
| Akış yolu, 6.400 blok | 1.562 | 2,82 | 3,77 | 4,34 |
| Akış yolu, 25.600 blok | 6.398 | 28,99 | 32,82 | 37,04 |

- 25.600 blokta yüz modelinin sorgusu 96 ms'ydi. Hesap ~26 ve ~32 ms'ydi ("7."). Dikkat katman başına 8,1 ms'dir, geçişin %84'ü. Öznitelikler 0,15 ms sürer.
- Karışık cisimlerde sorgu, daha az adaya karşın uzundur: nesne başına iş parçacığı cismin bütün üçgenlerini sırayla dolaşır.
- **Kapının süre koşulu tutar.** Ortanca ve %95, 2 karede bir cevaba (33 ms) sığar. En uzun görüş 2 karede bir cevaba sığmaz, 4 karede bir cevaba (67 ms) sığar.

### 10.3 Kapı (T3.4f5)

Bant 16, gecikme 2; hücreler T3.4d'ninkilerdir (6.400 blokta 43, 25.600 blokta 44). Liste modelin eşiğe eşit ya da üstünde puan verdiği nesnelerdir; akış listesinin eşiği bir politika parametresidir (T3.4d'deki gibi), doğruluğun eşiğinden ayrıdır. Tablodaki sayı her satırın en iyi model politikasınındır.

| Liste eşiği | Ağırlık | Nesne / kare: 6.400 | 25.600 | Kapı: 6.400 | 25.600 |
|---|---|---:|---:|---:|---:|
| 0,0029 (ilk basamak) | beklenen alan | 1.224 | 6.301 | 20 / 43 | 9 / 44 |
| 0,3–0,95 | beklenen alan | 867–455 | 4.832–3.216 | 20 / 43 | 9 / 44 |
| 0,98 | beklenen alan | 328 | 2.546 | 21 / 43 | 9 / 44 |
| 0,995 | beklenen alan | 154 | 1.305 | 26 / 43 | 10 / 44 |
| 0,999 | beklenen alan | 43 | 330 | 30 / 43 | 13 / 44 |
| 0,995 | puan × kutu | 154 | 1.305 | 22 / 43 | 7 / 44 |
| T3.4d: yüz modeli, 0,923 | tepe | 38 | 71 | 34 / 43 | 17 / 44 |

- **En iyi biçim** p ≥ 0,999'dur, beklenen alanla. Bilinen pozlarla M4+8+Z2+Z0, 6.400 blokta 6, 8, 11 ve 5 hücre tutar (sokak, köşe, binaların yanı, dönüş): 30 / 43. 25.600 blokta 4, 4, 4 ve 1: 13 / 44.
- **Tahmin edilen pozlarla** (T3.4d4'ün tahmini) 6.400 blokta M2+8+Z2+Z0 28, M4+8+Z2+Z0 29 hücre tutar. 25.600 blokta bunlar 14 ve 13'tür.
- **Kapı tutmaz** (K70): iki şehirde de, T3.4d'nin gerisindedir. Gevşetilmedi.

### 10.4 Okuma

- **Görünürlük çıkışı büyük şehre taşınmaz.** 6.400 blokta görüş başına 1.562 aday vardır, %1,5'i görünür; eğitimde şehir görüşünün %40'ı görünürdür. Gizli nesnelerin puan ortancası testte 0,002, 6.400 blokta 0,50'dir. p ≥ 0,9'da kesinlik testte 0,90, 6.400 blokta 0,04'tür; p ≥ 0,995'te 0,96 ve 0,11. Yüz modeli aynı veriyle eğitildiği hâlde orada kare başına 38 nesne listeliyordu.
- **Beklenen alan büyük nesneleri öne koyar.** 6.400 blokta görünen nesne sayısı kadar ilk aday görünen alanın %99,45'ini kaplar (puan × kutuyla %99,22, yalnız puanla %76,79). Küçük görünen nesneler derine düşer: beklenen alanla sıralarının ortancası 38, %90'lık dilimi 367, %99'luk dilimi 1.250'dir (1.562 adayda).
- **Uzun liste doldurmayı önler.** Liste önce yüklenir, Z2'nin doldurmasına yer ve kanal kalmaz. Liste kısaldıkça kapı yükselir, ama 25.600 blokta kısa listede de (330 nesne) kesinlik düşüktür.
- **Doğruluk tek başına yetmez** (`model.md` "2.1"). Basamaklar listenin boyunu tartmaz; listenin bedelini akış kapısı tartar.

## 11. Açık noktalar

- **Taşınmanın yolu** (K85). Eğitimin sahneleri sığ örtülüdür (100 blok); akışın şehirleri derin örtülüdür. Eğitime üçüncü tür girdi: 1.600 bloklu ayrık, zeminli şehir (19.212 üçgen, boy sınırının içinde), sokak düzeyinde pozlar (T3.4f6, "12."). Model 6.400 bloğa taşındı, 25.600 bloğa kısmen ("14."). Bundan sonra eğitim şehirleri 100–1.600 bloktur ve her oturumda yenilenir (K87, "15."). Aday çiftinin geometrisi (K76'nın çift yanlılığı) seçilmedi.
- **Dikkatin süresi** 25.600 blokta sınıra yakındır ("10.2"). Tanısı ve düşürme seçenekleri "16."dadır.
- **Gizli adayın bedeli** ("4.") denenmedi: kapıyı düşüren listenin boyudur, gizli adayın ağırlığı değil.

## 12. Büyük şehrin verisi (T3.4f6)

Üçüncü tür (K85): derin örtülü büyük şehir. Nesne modeli için girdi; K91 ile yüz modelinin oturumlu eğitimine (T3.4j) de girer. Kod `rust/tetra-viewer/src/dataset.rs` (`Kind`, `Plan`) ve `labels.rs`'tedir (`street_poses`).

- **Tür.** `Kind::BigCity`, adı `bigcity`: ayrık, zeminli şehir, 1.600 blok (40 × 40 parsel; 1.601 nesne, 19.212 üçgen, 9.606 yüz), zarf w = 0,01. `Plan` kutu sayısını türe göre alır (`boxes` 100, `big_boxes` 1.600). Varsayılan plan yüz modelinin iki türüdür; büyük şehir `--kinds` ile girer. Görüntüleyici yüz modelinin planına bakar: 1.600 bloklu şehir orada "eğitimin dışında"dır.
- **Tohumlar ve ayrılık.** Üretici nesneleri parsel sırasıyla tohumdan çeker. Aynı tohumla 1.600 bloklu şehrin ilk sırası (40 nesne), kapının şehirlerinin (tohum 1) ilk sırasının başıyla aynıdır. Bu yüzden büyük şehrin tohumları 100 kaydırılır (`dataset::BIG_SEEDS`): eğitim `bigcity-101`–`bigcity-108`, test `bigcity-1101` ve `bigcity-1102`. Kat dışı katlar (K78) tohumdan çıkar, (tohum − 1) mod 4: sekiz sahne dört kata ikişer düşer. Akış yolu (`measure::stream_poses`) eğitime girmez.
- **Pozlar** (`CameraPath::Streets`; `--export-labels --path streets`). Sahne tohumundan sokak düzeyinde bir yürüyüş. Üreticinin çerçevesinde parsel sınırları sokaktır: nesneler parselin 0,5 içinde kalır. Göz şehrin içindeki (kenarında olmayan) rastgele bir kavşaktan başlar. Sokak boyunca poz başına 1 birim yürür: akış yolunun kare başına 0,25'inin 4 katı, 300 pozda 30 parsel boyu.
- **Kavşakta** düz gider (ağırlık 2), sola ya da sağa döner (1'er). Şehrin kenarına çıkan yol seçilmez; geri yalnız başka yol yoksa döner.
- **Göz ve bakış.** Poz sokağın ortasından en çok 0,25 yandadır; yükseklik 1,0–2,0 arasında düzgündür (akış yolu 1,5), eğim ±10°. Bakış %40 ileri (yönden ±20°), %40 yana (sol ya da sağ 90°, ±20°), %20 her yöne. Bölümün adı bakışı söyler: `ahead`, `side`, `around`. Akış yolunun bölümleri bunlara karşılık gelir: sokakta ileri, binaların yanında yana, dönüşte her yön.
- **Adım.** İlk göz pozun yerindedir; sonraki her göz bir öncekinden `Visibility::step_eye` ile yürür, yüzeyin önünde durur. Gözü bir cismin içinde bırakan adım reddedilir (gezer yoldaki gibi, `model.md` "1.").
- **Sınama** (`rust/tetra-viewer/tests/dataset.rs`). Küçük plana 36 bloklu büyük şehir girdi: 1 ve 3 işçide aynı kayıt ve diziler, gözler cisimlerin dışında. Yürüyüşün her hedefi şehrin içindeki bir sokaktadır, yüksekliği ve eğimi aralıktadır; üç bakış da vardır.

**Ön ölçüm** (release, 10 işçi, 20 poz; adaylar ve görünen nesneler `objects_of`'un süzgeciyle, "2."):

| Sahne | Yükleme ms | Görüş ms: ortanca | %95 | en uzun | Kayıt MB | Aday: ortanca | %95 | ortalama | Görünen nesne: ortanca | ortalama |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| bigcity-101 | 527 | 19,9 | 37,9 | 39,7 | 2,15 | 580 | 705 | 477 | 16 | 14,2 |
| bigcity-1101 | 547 | 17,0 | 51,2 | 55,2 | 2,18 | 464 | 898 | 438 | 16 | 16,9 |

- Adayların ~%3'ü görünür. Akış yolunda bu pay 6.400 blokta %1,5, eğitimin 100 bloklu şehrinde %40'tır ("2.").
- Plan (8 eğitim, 2 test, 300 poz): sahne başına ~8 s, eski 44 sahneyle ~3 dk (hesap).

**Diziler** (`--export-training <dizin> --kinds city,clutter,bigcity --train city=8,clutter=32,bigcity=8`; release, 10 işçi; büyük şehrin 10 sahnesi):

| Tür | Yükleme ms | Görüş ms: ortanca | %95 | en uzun | sahne başına toplam s | Görünen yüz: ortanca | Kayıt MB |
|---|---:|---:|---:|---:|---:|---:|---:|
| Büyük şehir (10 sahne) | 473–556 | 12,8–26,9 | 26,1–76,7 | 94,4 | 4,1–9,8 | 14–30 | 4,5–5,1 |

- **Bütün** 184,4 s; büyük şehrin 10 sahnesi ~80 s. Başarısız görüş, reddedilen adım ya da nesne, cismin içine adım ve çözülemeyen hücreli kare yoktur. En uzun görüş 94 ms'dir; veri toplanırken her görüş beklenir (K71), çekirdek karesinin 50 ms'si (K7) burada sınır değildir.
- **Diziler.** Eğitim: 48 sahne, 138.351 yüz, 292.410 üçgen, 14.400 görüş, 793.755 görünen yüz; 22,4 MB, karma `b19682105f7b9de1`. Test: 6 sahne, 24.086 yüz, 49.892 üçgen, 1.800 görüş, 70.473 görünen yüz; 3,2 MB, karma `0145ee39a97ca4c1`. Kayıtlar 305 MB.
- **Aynılık** (K4). Eski 44 sahnenin kayıtları T3.4a'nınkilerle bayt bayt aynıdır. `bigcity-101` ve `bigcity-1101`'in kayıtları 1 ve 10 işçide aynıdır (1 işçide 30,8 s).
- **Adaylar ve görünen nesneler** (`objects_of`'un süzgeci; süzgeç görünen nesne düşürmez):

| Diziler | Aday: ortanca | %95 | ortalama | Görünen nesne: ortanca | ortalama | Piksel altı görünen |
|---|---:|---:|---:|---:|---:|---:|
| Eğitim, büyük şehir (2.400 görüş) | 326 | 1.108 | 419,8 | 15 | 14,7 | %0,5 |
| Test, büyük şehir (600) | 125 | 1.128 | 409,0 | 10 | 13,8 | %0,4 |

- Adayların ortalamada %3,5'i görünür: 100 bloklu şehirde %40, akış yolunda 6.400 blokta %1,5'tir ("2."). Aday sayısı geniş dağılır: süzgeç örtüye bakmaz, sayı gözün önündeki şehrin boyudur. Şehrin kenarına doğru bakan göz az, içine boylamasına bakan göz binden çok aday görür.
- **Eğitimin süresi** (T3.4f7'nin ön ölçümü; üç türün dizileri, `--objects --epochs 1`, GPU boşken). Bir tur karışık yığınlarla 41 s, `--bucket` ile 8 s'dir; eski dizilerde ~6 s'ydi ("10."). Karışık yığınlarda neredeyse her yığına bir büyük şehir görüşü düşer ve bütün yığın binlik dolgu alır. Tek turdan sonra kayıp 0,2237 ve 0,2285'tir. 30 tur, son model ve dört kat (kat 3 / 4 veri): karışık yığınlarla ~85 dk, `--bucket` ile ~20 dk (hesap; değerlendirme ~1,5 dk dahil).

## 13. Yeniden eğitim (T3.4f7)

Ölçüm makinesi (K3), RTX 3060, Vulkan. `visibility.py --objects --epochs 30 --folds 4 --groups --bucket`, "12."nin dizileriyle: 48 eğitim sahnesi (şehir 8, karışık 32, büyük şehir 8), 6 test sahnesi. Koşu kullanıcının onayıyla `--bucket` iledir (2026-11-27). Son model 258 s, dört kat 755 s; bütün ~21 dk. Dışa yazım, `model.pt` ve `report.json` git'in dışındaki `models/nesne-buyuk-32`'dedir.

### 13.1 Doğruluk ve sıra

Test görüşleri (tür başına 600); eşik kat dışı puanlarda, tür başına 2 sahnelik gruplarla seçildi (büyük şehirde ve şehirde 28, karışıkta 496 grup).

| Basamak | Eşik | Tür | Doğru alan: ortalama | En kötü %5 | Liste / aday | Kesinlik | Yakalama |
|---|---:|---|---:|---:|---:|---:|---:|
| %90 / %75 | 0,00028 | büyük şehir | %100,00 | %99,92 | 0,155 | 0,217 | 0,999 |
| %90 / %75 | 0,00028 | şehir | %99,96 | %99,18 | 0,739 | 0,509 | 0,998 |
| %90 / %75 | 0,00028 | karışık | %99,70 | %94,00 | 0,952 | 0,609 | 0,992 |
| %95 / %85 | 0,00009 | büyük şehir | %100,00 | %99,98 | 0,210 | 0,160 | 0,999 |
| %95 / %85 | 0,00009 | şehir | %100,00 | %99,95 | 0,795 | 0,474 | 0,999 |
| %95 / %85 | 0,00009 | karışık | %99,89 | %97,82 | 0,970 | 0,601 | 0,997 |
| %99 / %95 | 0,000045 | büyük şehir | %100,00 | %100,00 | 0,289 | 0,116 | 1,000 |
| %99 / %95 | 0,000045 | şehir | %100,00 | %100,00 | 0,844 | 0,447 | 1,000 |
| %99 / %95 | 0,000045 | karışık | %100,00 | %99,98 | 0,984 | 0,594 | 0,999 |

- **Üç basamak üç türde de testte tutar.** İlk basamağın eşiğinde eğitim sahneleri üç türde %100 / %100'dür; kat dışı puanlar büyük şehirde %100,00 / %99,95, şehirde %99,97 / %99,36, karışıkta %99,70 / %94,04. Grupların ilk basamağı tuttuğu pay 1,000, 1,000 ve 0,968'dir: eşiği karışık cisimler belirler.
- **Eşik on kat düştü** (T3.4f3'te 0,0029). Gizli adayların puanı sıfıra yaklaştı: testte ortanca 0,000, %90'lık dilim 0,004 (T3.4f3'te 0,002 ve 0,80). Şehirde ve karışıkta liste uzadı (0,64'ten 0,74'e, 0,91'den 0,95'e), doğru alan arttı.
- **Sıra** (`priority_report`, test). Görünen nesne sayısı kadar ilk aday görünen alanın büyük şehirde %99,85'ini, şehirde %99,28'ini, karışıkta %95,62'sini kaplar (beklenen alanla). Yalnız puanla %99,74, %97,93 ve %92,28; puan × kutuyla %99,65, %99,01 ve %96,49'dur. Log alan hatasının ortancası 0,42, 0,38 ve 0,53'tür.

### 13.2 Eşlik ve süre

- **Eşlik** (`--infer`, 1.800 test görüşü). Aday kümeleri her görüşte PyTorch'unkidir; hiçbir basamakta iki yanda farklı listelenen nesne yoktur. Farkların en büyüğü öznitelikte 3,2·10⁻⁴ (karışık, en yakın derinliğin logaritması), puanda 2,0·10⁻⁵, ikinci çıkışta 1,9·10⁻⁵'tir.
- **Süre** (GPU boşken; görüş başına 5 sorgunun ortancası). Mimari değişmedi, süre "10.2"ninkidir:

| Görüşler | Aday: ortalama | GPU ms: ortanca | %95 | En uzun |
|---|---:|---:|---:|---:|
| Test, büyük şehir | 409 | 0,44 | 1,90 | 2,53 |
| Akış yolu, 6.400 blok | 1.562 | 2,83 | 3,79 | 4,20 |
| Akış yolu, 25.600 blok | 6.398 | 28,05 | 31,77 | 36,12 |

- Kapının süre koşulu tutar: ortanca ve %95 2 karede bir cevaba (33 ms), en uzun görüş 4 karede bir cevaba (67 ms) sığar.

### 13.3 Akış şehirlerinde

Akış yolunun görüşleri ("10.4"ün sayıları; modelin puanları, kesin etiketlerle). Akış şehirleri eğitime girmez.

| | 6.400 blok: T3.4f3 | 6.400 blok: T3.4f7 | 25.600 blok: T3.4f7 |
|---|---:|---:|---:|
| Gizli nesnelerin puanı: ortanca / %99 | 0,50 / 1,000 | 0,000 / 0,197 | 0,000 / 0,035 |
| Görünen nesnelerin puanı: %5 / ortanca | 0,957 / 0,999 | 0,023 / 0,694 | 0,000 / 0,164 |
| p ≥ 0,9: kesinlik / yakalama | 0,04 / 0,96 | 0,92 / 0,36 | 0,79 / 0,26 |
| p ≥ 0,995: kesinlik / yakalama | 0,11 / 0,76 | 0,99 / 0,21 | 0,92 / 0,19 |
| İlk basamağın listesi: nesne / görüş | 1.225 | 120 | 855 |
| Görünen nesnelerin beklenen alanla sırası: ortanca / %90 / %99 | 38 / 367 / 1.250 | 17 / 57 / 115 | 41 / 502 / 1.896 |

- **Gizli ve görünen ayrıştı.** 6.400 blokta gizli nesnelerin puanı sıfıra indi, yüksek eşikte kesinlik 0,04'ten 0,92–0,99'a çıktı. Bedeli: model görünen nesnelerde de temkinlidir, yüksek eşikte yakalama düşüktür. İlk basamağın listesi GPU'da iki şehirde de görünen alanın %100'ünü tutar (`--infer --all`); 25.600 blokta yakalama ~0,96'dır, kaçanların alanı yok denecek kadar küçüktür.
- **Beklenen alan büyük nesneleri öne koyar.** İlk k aday görünen alanın 6.400 blokta %99,91'ini, 25.600 blokta %99,87'sini kaplar. Küçük görünen nesneler 6.400 blokta öne geldi; 25.600 blokta hâlâ derindedir.
- Kapı T3.4f8'dedir ("14.").

## 14. Kapı yeniden (T3.4f8)

T3.4f5'in koşuları "13."ün modeliyle: bant 16, gecikme 2; hücreler T3.4d'ninkilerdir (6.400 blokta 43, 25.600 blokta 44). Tablodaki sayı her satırın en iyi model politikasınındır; bilinen pozlar.

| Liste eşiği | Ağırlık | Nesne / kare: 6.400 | 25.600 | Kapı: 6.400 | 25.600 |
|---|---|---:|---:|---:|---:|
| 0,00028 (ilk basamak) | beklenen alan | 120 | 855 | 43 / 43 | 35 / 44 |
| 0,001–0,01 | beklenen alan | 93–65 | 409–141 | 43 / 43 | 36 / 44 |
| 0,03–0,1 | beklenen alan | 53–41 | 91–53 | 43 / 43 | 35 / 44 |
| 0,3–0,5 | beklenen alan | 28–19 | 27–19 | 42–43 / 43 | 33 / 44 |
| 0,9–0,999 | beklenen alan | 9–4 | 11–5 | 34–25 / 43 | 27–25 / 44 |
| 0,00028; 0,01; 0,5 | puan × kutu | 120; 65; 19 | 855; 141; 19 | 43 / 43 | 33–34 / 44 |
| T3.4f5: 0,999 | beklenen alan | 43 | 330 | 30 / 43 | 13 / 44 |
| T3.4d: yüz modeli, 0,923 | tepe | 38 | 71 | 34 / 43 | 17 / 44 |

- **En iyi biçim** liste p ≥ 0,01, beklenen alan, M2+8+Z2+Z0'dır: 6.400 blokta 10, 11, 11 ve 11 hücre (sokak, köşe, binaların yanı, dönüş), 43 / 43; 25.600 blokta 10, 11, 8 ve 7, 36 / 44. M4+8+Z2+Z0 6.400 blokta da 43 / 43, 25.600 blokta 33 / 44'tür.
- **Tahmin edilen pozlarla** (T3.4d4'ün tahmini, p ≥ 0,01) M2+8+Z2+Z0 6.400 blokta 43 / 43, 25.600 blokta 35 / 44 tutar; M4+8+Z2+Z0 41 / 43 ve 28 / 44.
- **Kapı 6.400 blokta tutar, 25.600 blokta tutmaz** (K70). Kapı iki şehri ister; gevşetilmedi.
- **25.600 blokta tutmayan hücreler** (ilk basamağın listesi, M2+8+Z2+Z0): sokakta 1×; binaların yanında 3×, 6×, 8× (V8'in azalmasının %47–49'u, gereken %50) ve 24×; dönüşte 12×–32× (model politikası en iyi z-buffer'dan kötüdür). Bu hücrelerde en iyi z-buffer'ın pop-in'i görünen piksellerin %0,001–0,1'idir. Okunuş değişmez (K83, K84).
- **Okuma.** 1.600 bloklu eğitim şehri 4 kat büyük şehre (6.400) taşındı, 16 kat büyüğüne (25.600) kısmen taşındı. 25.600 blokta gizli nesneler doğru bastırılır, görünen küçük nesneler düşük puanlanır: görünenlerin puan ortancası 0,164, beklenen alanla sıralarının %90'lık dilimi 502'dir ("13.3").

## 15. Oturumlu eğitim ve puanlama (T3.4f9–T3.4f14; K87)

Yapılmadı (K91). Düzen yüz modelinin oturumlu eğitimine (T3.4j) geçti; yüz modeline göre biçimi `docs/kurallar.md` "6."da, tasarımı `oturumlu-egitim.md`'de, zinciri `oturum-zinciri.md`'dedir (K96). Buradaki kapıya bağlı puan ve kabul yerine doğruluk gelir. Görünürlüğün yöntemini model kendisi bulur: mimariye bir yöntem (z-buffer, rasterleştirici, kaplama haritası) konmaz; mimaride yalnız dikkatin komşuluğu vardır (K88). Çizginin modeli yerel dikkatlidir (`--local`). Model oturumdan oturuma silinmeden eğitilir; her oturumun verisi yenidir.

- **Oturumun verisi** (T3.4f10). Yeni tohumlu sahneler: 100, 300, 500 ve 1.600 bloklu ayrık, zeminli şehirlerden 8'er, 32 karışık sahne (32 cisim); sahne başına 600 poz. Dörtte biri (şehir boyu başına 2, karışıkta 8) eğitime girmez, eşiğin sahneleridir. Hiçbir oturumun sahnesi ve pozu başka oturumda kullanılmaz.
- **Poz karışımı.** Şehirde sokak düzeyinde yürüyüş %40 ("12."), alçak irtifa uçuşu %30, şehrin uzağından %15, gezinti ve rastgele %15 (`model.md` "1."). Karışıkta gezinti, rastgele ve uzaktan. Uçuşun ve uzak bakışın aralıkları T3.4f10'un tasarımıyla buraya yazılır.
- **Test.** Tür ve boy başına 2 sabit sahne, 300 poz, aynı karışımla. Bütün oturumlarda aynıdır; doğruluk oturumlar arasında aynı görüşlerle karşılaştırılır.
- **Devam** (T3.4f11). İlk oturum sıfırdan, 30 tur; sonrakiler önceki modelden (kötüleşmeden sonra en iyisinden), 10 tur. Öznitelik ve alan ölçekleri ilk oturumda donar. Her oturumun modeli `models/akis-o<k>`'da saklanır, silinmez.
- **Eşik.** Eğitilen modelin oturumun taze sahnelerindeki puanlarında, K79'un gruplarıyla. Kat dışı yardımcı modeller (K78) akış modelinde eğitilmez; T3.4f7'de sürenin dörtte üçü onlarındı.
- **Puanlama sahneleri** (T3.4f9). 6.400 ve 25.600 bloklu ayrık, zeminli şehirler, eğitimin, testin ve kapının tohumlarından ayrı tohumla; akış yolu kapınınkidir. Çok cisimli karışık sahneler. Etiketleri eğitime ve eşiğe girmez. Taban `nesne-yerel-32`'dir (yerel dikkat, "13."ün verisi; K88), yanında `nesne-buyuk-32`.
- **Puan.** Şehirlerde kapının hücreleri (K70'in tanımı, bant 16, gecikme 2, bilinen pozlar), T3.4f8'in politika ve eşiklerinin en iyisiyle; yanında "13.3"ün satırları. Karışıkta ilk basamağın doğru alanı (ortalama, en kötü %5). Eğitim, test ve puanlama yan yana yazılır: eğitim yükselip öbürleri yükselmiyorsa ezberdir.
- **Belirgin iyileşme.** Oturum, öncekine göre 25.600 bloklu puanlama şehrinde tutan hücrelerin payını en az 5 puan artırır. Vermezse bir oturum daha denenir; iki oturum üst üste yoksa bugünkü altyapı (bütün adaylara dikkat, "3."ün 14 özniteliği) yanlış sayılır ve yeni altyapı sorulur.
- **Kabul** (T3.4f14). Puanlama şehirlerinde kapı tutunca kapının şehirleriyle (tohum 1) T3.4f8'in koşuları; kabul T3.4f'ninkidir.

### 15.1 Zincir

Oturum başına bir satır: oturum, tohumlar, komut, devam edilen model, eşik, test, puanlama. Model tek komutla yeniden üretilmez; zincir bu tablodan yeniden oynatılır.

| Oturum | Devam | Tohumlar | Tur | Eşik | Puanlama: 6.400 / 25.600 | Not |
|---|---|---|---:|---:|---|---|

## 16. Dikkatin tanısı (T3.4g)

Tanının bütünü `dikkat-tanisi.md`'dedir; burada okunuşu.

- **Dikkat kullanılıyor** ("3."). Dikkatsiz biçimlerin eğitim kaybı üç katıdır; akış şehirlerinde görünenlerin sırası ortancada 3,4–4,6 kat derindir. Süreleri 25.600 blokta 3,9 ve 0,4 ms'dir, büyümeleri doğrusaldır (3,8 kat).
- **Kalabalık istatistiği değil** ("4."). Uzaktaki gizli adaylar eklenince (+%25, +%100) görünenlerin puanı ortancada değişmez.
- **Örtme benzeri** ("5.", "6."). Örtenler kalkınca görünür olanın puanı yükselir, gizli kalanınki değişmez. Dört baş kütlenin %37–93'ünü ekranda üstüne binen ve önde olan adaylara verir.
- **Yerel dikkat** (K88, T3.4g5; `dikkat-tanisi.md` "9."). Aday yalnız ekranda üstüne binen adaylara bakar. Sorgu 25.600 blokta 28,7 → 7,05 ms, büyüme 4,3 kat; akış şehirlerinde görünenler daha iyi puanlanır (25.600 blokta ortanca 0,164 → 0,743). İlk iki basamak testte üç türde tutar, üçüncüsü karışıkta tutmaz (K89). K87'nin çizgisi ("15.") yerel dikkatle başlar (`models/nesne-yerel-32`).
