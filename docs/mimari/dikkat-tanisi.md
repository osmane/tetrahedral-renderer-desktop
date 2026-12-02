# Dikkatin tanısı ve karesel maliyet (T3.4g)

Tür S (T3.4g; K70, K72, K73, K87, K88, K89). Akış modeli (`nesne-buyuk-32`, `akis-modeli.md` "13.") adaylar arası dikkati ne için kullanıyor ve karesel maliyeti düşürülebilir mi. Tanı "2."–"7."dedir (T3.4g1–T3.4g4); seçilen yapı ekranda üstüne binen adaylarla sınırlı dikkattir (K88), sonucu "9."dadır (T3.4g5): 25.600 blokta sorgu 28,7 → 7,05 ms; üçüncü basamak karışık cisimlerde tutmaz (K89).

## 1. Soru

- Dikkatin hesabı aday sayısının karesiyle büyür: 25.600 blokta katman başına 8 ms, geçişin %84'ü; 6.400'den 25.600 bloğa sorgu 9,9 katına çıkar (`akis-modeli.md` "10.2", "13.2").
- Model karşılaştırmaları kullanmıyorsa maliyet boşa ödenir. Üç okunuş sınanır: dikkat az kullanılıyor; kalabalık ya da uzaklık istatistiği; örtme benzeri.

## 2. Araçlar

- **Dikkatsiz model** (`visibility.py --layers n --no-attention`). Her katman iki ileri besleme bloğudur (`Block`: norm, 64 → 128 → 64, artık); ilki dikkatin yerinde ve parametresi ona yakındır. `--layers 0`'da başlık gömmeyi okur. Hiçbir aday ötekini görmez. `model_of` mimariyi ağırlıkların adlarından çıkarır.
- **WGSL.** `Weights` katmanları adlardan sayar: dikkatli katman (`encoder.layers.<l>`) üç geçiştir, blok (`blocks.<b>`) bir geçiştir (`BLOCK_WGSL`). Katman sayısı sabit değildir.
- **Değiştirilmiş sahne** (`--edit-views <kayıt> <düzenlemeler> <dizin> [--jobs n] [--view-threads n]`; `labels::export_edited`). Düzenleme bir ad, kaydın bir karesi ve çıkarılacak nesnelerin kayıttaki yerleridir. Şehir pencerenin yüklediği gibi kurulur, o nesneler çıkarılır. Karenin görüşü aynı ızgara gözünden, aynı kamerayla, adımsız yeniden alınır. Eşleme kaydınki olmalıdır: sahnenin kutusunu değiştiren düzenleme reddedilir (göz başka yere düşerdi), bu yüzden zemin ve kutuya değen nesneler (en yüksek bina) çıkarılmaz. Çıktı düzenleme başına bir sahnelik dizilerdir ve tet kamerasının önce ve sonra gördüğü nesnelerdir.
- **Denetimler.** Hiçbir nesne çıkarılmayan düzenleme kaydın karesini bit düzeyinde verir (parçalar, frustum). Kalan adayların öznitelikleri özgün görüşünkilerle aynıdır (en büyük fark 0). Diziler belirlenimcidir (K4): büyük şehirde 10 iş ve 1 işçiyle, 1 iş ve 10 işçiyle aynı bayt (`2268306bc4e9d929`); 6.400 blokta 8 iş ve 1 işçiyle, 3 iş ve 10 işçiyle aynı bayt (`179a7918595b2f0b`). Değiştirilmiş sahneler yalnız tanıdır, eğitime girmez.
- **Örten** (T3.4g3, T3.4g4). i adayının örteni, ekran kutusu i'ninkiyle pozitif alanda kesişen ve en yakın derinliği i'ninkinden önde olan adaydır (ham öznitelikler 6–9 ve 11; görüntüleme dönüşümü). Şehirde zemin sayılmaz: kutusu her şeyle kesişir, binayı örtmez.

## 3. Dikkatsiz model (T3.4g1)

"13."ün verisi ve eğitimi (`--objects --bucket --groups`, 30 tur), kat dışı katlar olmadan. GPU boşken, RTX 3060, Vulkan; süre görüş başına 5 sorgunun ortancası. Eşlik iki biçimde de tutar: 1.800 test görüşünde aday kümeleri PyTorch'unkidir, hiçbir basamakta farklı listelenen nesne yoktur, puan farkı en çok 5,8·10⁻⁶.

| Model | Parametre | Eğitim s | Son kayıp | Test, ilk k'nın alanı: büyük şehir / şehir / karışık | GPU ms: 6.400 | 25.600 | Büyüme |
|---|---:|---:|---:|---|---:|---:|---:|
| Dikkatli (`nesne-buyuk-32`) | 105.794 | 258 | 0,060 | %99,85 / %99,28 / %95,62 | 2,82 | 28,72 | 10,2× |
| Dikkatsiz, 3 katman | 105.602 | 145 | 0,171 | %98,61 / %97,56 / %97,22 | 1,05 | 3,94 | 3,8× |
| Dikkatsiz, katmansız | 5.378 | 98 | 0,186 | %98,59 / %97,47 / %97,07 | 0,11 | 0,41 | 3,7× |

Akış şehirlerinde ("13.3"ün satırları; `diag.py`):

| Şehir, model | Gizli: ortanca / %99 | Görünen: %5 / ortanca | Görünenlerin sırası: ortanca / %90 / %99 | p ≥ 0,9: kesinlik / yakalama |
|---|---|---|---|---|
| 6.400, dikkatli | 0,000 / 0,197 | 0,023 / 0,694 | 17 / 57 / 115 | 0,92 / 0,35 |
| 6.400, 3 katman | 0,002 / 0,528 | 0,015 / 0,279 | 62 / 384 / 678 | 0,60 / 0,25 |
| 6.400, katmansız | 0,010 / 0,529 | 0,030 / 0,297 | 57 / 427 / 802 | 0,70 / 0,23 |
| 25.600, dikkatli | 0,000 / 0,035 | 0,000 / 0,164 | 41 / 502 / 1.896 | 0,79 / 0,26 |
| 25.600, 3 katman | 0,001 / 0,371 | 0,002 / 0,135 | 175 / 1.760 / 4.127 | 0,41 / 0,26 |
| 25.600, katmansız | 0,009 / 0,404 | 0,013 / 0,248 | 188 / 2.090 / 3.991 | 0,60 / 0,20 |

- **Yakın değil.** Eğitim kaybı üç katıdır. Akış şehirlerinde gizli nesnelerin %1'i 0,37–0,53'ün üstünde puan alır; görünenlerin sırası ortancada 3,4–4,6 kat, %90'lık dilimde 3,5–7,5 kat derindir. İlk k adayın alanı yakındır (%99,2–99,5, dikkatliyle %99,9): alanı büyük nesneler taşır, onları dikkatsiz model de bulur. Bu yüzden kat dışı eşikle doğruluk koşulmadı.
- Karışık cisimlerde dikkatsiz biçimin sırası dikkatlinin üstündedir (%97,2 ve %95,6).
- **25.600 blokta görünenlerin düşük puanı.** Bir kısmı nesnenin kendi özniteliklerindendir: dikkatsiz biçimlerde de görünenlerin ortancası 6.400'den 25.600 bloğa düşer (0,28 → 0,14, 0,30 → 0,25). Dikkatli modelde düşüş daha büyüktür (0,69 → 0,16); uzaktaki gizli adaylar bunu yapmaz ("4."), kalan payın nedeni ölçülmedi.

## 4. Uzaktaki gizli adaylar (T3.4g2)

- **Görüşler.** 6.400 bloğun akış yolundan 16 görüş (her 38 karede bir; 1.369–1.929 aday) ve büyük şehrin iki test sahnesinden 8'er görüş (300'den çok adaylıların arasına yayılmış; 414–1.283 aday).
- **Düzenleme.** Görüşün gizli adayları en yakın derinliklerine göre en uzaktan sıralanır; adayların %20'si, %50'si ve %75'i çıkarılır. Geri eklenince adaylar %25, %100 ve %300 artar. Çıkarılanların, görünen her nesnenin (zemin dışında) en uzak derinliğinden geride kalan payı 6.400 blokta ortalama %93, %57 ve %47'dir; büyük şehirde %50–70, %35–53, %32–48.
- **Tet kamerası.** 96 düzenlemenin hiçbirinde görünen küme değişmez: gizli nesne çıkarılınca hiçbir ışının ilk çarptığı yüz değişmez.

Görünen nesnelerin puanının, çıkarılan gizli adaylar geri eklenince değişimi (p özgün − p değiştirilmiş; ortanca [%10, %90]; düşen / yükselen payı):

| Eklenen | 6.400 blok (16 görüş, 357 nesne) | Büyük şehir 1101 (8, 163) | Büyük şehir 1102 (8, 161) |
|---|---|---|---|
| +%25 | −0,001 [−0,039, +0,027]; 0,61 / 0,35 | −0,000 [−0,037, +0,020]; 0,58 / 0,38 | +0,001 [−0,010, +0,052]; 0,35 / 0,61 |
| +%100 | −0,000 [−0,077, +0,079]; 0,57 / 0,42 | −0,000 [−0,061, +0,070]; 0,54 / 0,44 | +0,001 [−0,015, +0,130]; 0,37 / 0,60 |
| +%300 | +0,036 [−0,018, +0,261]; 0,24 / 0,74 | +0,039 [−0,007, +0,332]; 0,25 / 0,74 | +0,021 [−0,006, +0,344]; 0,28 / 0,70 |

- Gizli kalanların değişimi %10–%90'da ±0,0002 içindedir. Dikkatsiz biçimlerde değişim tam sıfırdır (denetim).
- **Kalabalık okunuşu tutmaz.** Uzaktaki gizli adaylar görünenlerin puanını düşürmez. %300'de, çıkarılanlar orta uzaklığa da uzanınca, eklenmeleri görünenlerin puanını yükseltir.

## 5. Örteni kaldırma (T3.4g3)

- **Hedefler.** "4."ün görüşlerinin her birinden iki gizli aday, tohumla: biri en yakın derinliğe göre yakın yarıdan, biri uzak yarıdan (64 hedef). Hedefin örtenleri ("2.") çıkarılır: hepsi (ortanca 21–31, en az 6, en çok 61) ya da en yakın yarısı.
- Puan değişimi p değiştirilmiş − p özgündür. "Gelen": gizliyken görünür olan bütün kalan adaylar; "gizli kalan" ve "görünür kalan" öbürleri.

| Şehir, çıkarılan | Hedef görünür olur | Hedefin değişimi | Gelen: değişim (yükselen payı) | Gizli kalan: ortanca [%10, %90] | Görünür kalan: ortanca [%10, %90] |
|---|---|---|---|---|---|
| 6.400, hepsi | 32 / 32 | +0,147 [+0,000, +0,913] | 646: +0,715 [+0,002, +0,997] (1,00) | 0 [−0,000, +0,002] | −0,025 [−0,239, +0,065] |
| 1101, hepsi | 16 / 16 | +0,791 [+0,219, +0,996] | 331: +0,760 [+0,131, +0,998] (1,00) | 0 [−0,000, +0,041] | −0,083 [−0,394, +0,006] |
| 1102, hepsi | 16 / 16 | +0,306 [+0,017, +0,970] | 370: +0,637 [+0,021, +0,998] (0,99) | 0 [−0,000, +0,051] | 0 [−0,174, +0,146] |
| 6.400, yarısı | 2 / 32 | gizli kalan 30: +0,171 [+0,000, +0,698] | 552: +0,838 [+0,011, +0,998] (1,00) | 0 [−0,000, +0,003] | −0,027 [−0,242, +0,064] |
| 1101, yarısı | 1 / 16 | gizli kalan 15: +0,542 [+0,241, +0,860] | 291: +0,852 [+0,149, +0,998] (1,00) | 0 [−0,000, +0,051] | −0,102 [−0,411, +0,006] |
| 1102, yarısı | 0 / 16 | gizli kalan 16: +0,284 [+0,039, +0,748] | 296: +0,753 [+0,048, +0,999] (0,99) | 0 [−0,000, +0,059] | 0 [−0,142, +0,146] |

- **Yön doğrudur.** Görünür olan nesnelerin %99–100'ünün puanı yükselir, ortancada +0,64–0,85; gizli kalanlarınki ortancada değişmez. Hedeflerin özgün puanı ortancada 0,000'dır.
- **Tam değildir.** Örtenlerin yarısı çıkınca gizli kalan hedefin puanı da yükselir (ortanca +0,17–0,54). Görünür olan hedefin bir kısmı düşük kalır (6.400 blokta ortanca +0,15).
- Dikkatsiz biçimlerde değişim tam sıfırdır.

## 6. Dikkatin yönü (T3.4g4)

- Geçiş katman katman yeniden kurulur (ön normlu kodlayıcı) ve modelin çıktısını tam verir (fark 0; iki başın anahtarları yer değiştirince fark 18,8). Görüşler: 1.800 test görüşü, 6.400 bloğun her 5. görüşü (114), 25.600 bloğun her 10. görüşü (57).
- Hücre: örtenlere düşen kütle (eşit dağılıma oranı). Eşit dağılımın payı örten sayısının aday sayısına oranıdır. Son iki sütun görünen adaylara (sorgunun kendisi dışında) düşen kütledir. Örteni olmayan sorgular sayılmaz.

**Gizli sorgular** (eşit pay: şehir 0,122, karışık 0,253, büyük şehir 0,037, 6.400 0,020, 25.600 0,010):

| Baş | Test, şehir | Karışık | Büyük şehir | 6.400 | 25.600 | Görünenlere: 6.400 | 25.600 |
|---|---:|---:|---:|---:|---:|---:|---:|
| L0H0 | 0,05 (0,4) | 0,14 (0,6) | 0,01 (0,3) | 0,01 (0,3) | 0,00 (0,4) | 0,01 | 0,00 |
| L0H1 | 0,19 (1,6) | 0,47 (1,8) | 0,08 (2,1) | 0,04 (2,0) | 0,02 (2,0) | 0,06 | 0,03 |
| L0H2 | 0,36 (2,9) | 0,75 (3,0) | 0,18 (4,8) | 0,13 (6,3) | 0,07 (7,3) | 0,09 | 0,05 |
| L0H3 | 0,43 (3,5) | 0,46 (1,8) | 0,19 (5,1) | 0,12 (5,9) | 0,05 (5,3) | 0,04 | 0,01 |
| L1H0 | 0,86 (7,1) | 0,93 (3,7) | 0,85 (22,9) | 0,83 (40,9) | 0,75 (74,8) | 0,81 | 0,75 |
| L1H1 | 0,32 (2,6) | 0,50 (2,0) | 0,12 (3,1) | 0,06 (3,1) | 0,03 (2,5) | 0,08 | 0,03 |
| L1H2 | 0,18 (1,5) | 0,51 (2,0) | 0,04 (1,2) | 0,03 (1,3) | 0,01 (1,4) | 0,01 | 0,01 |
| L1H3 | 0,66 (5,4) | 0,45 (1,8) | 0,77 (20,7) | 0,70 (34,6) | 0,45 (44,3) | 0,23 | 0,12 |
| L2H0 | 0,84 (6,9) | 0,82 (3,2) | 0,66 (17,7) | 0,57 (28,4) | 0,37 (37,1) | 0,17 | 0,08 |
| L2H1 | 0,15 (1,2) | 0,19 (0,8) | 0,04 (1,0) | 0,03 (1,3) | 0,01 (1,4) | 0,12 | 0,03 |
| L2H2 | 0,18 (1,5) | 0,41 (1,6) | 0,05 (1,3) | 0,02 (1,2) | 0,02 (2,3) | 0,13 | 0,06 |
| L2H3 | 0,83 (6,8) | 0,59 (2,3) | 0,76 (20,3) | 0,73 (36,2) | 0,65 (64,4) | 0,72 | 0,66 |

**Görünen sorgular** (eşit pay: 0,091, 0,186, 0,024, 0,006, 0,003):

| Baş | Test, şehir | Karışık | Büyük şehir | 6.400 | 25.600 | Görünenlere: 6.400 | 25.600 |
|---|---:|---:|---:|---:|---:|---:|---:|
| L0H0 | 0,04 (0,5) | 0,13 (0,7) | 0,01 (0,5) | 0,00 (0,1) | 0,00 (0,2) | 0,00 | 0,00 |
| L0H1 | 0,10 (1,1) | 0,34 (1,8) | 0,06 (2,7) | 0,03 (5,2) | 0,01 (4,4) | 0,09 | 0,04 |
| L0H2 | 0,24 (2,6) | 0,60 (3,2) | 0,08 (3,6) | 0,03 (5,5) | 0,01 (4,5) | 0,09 | 0,04 |
| L0H3 | 0,29 (3,2) | 0,29 (1,5) | 0,11 (4,8) | 0,05 (8,5) | 0,02 (6,3) | 0,10 | 0,04 |
| L1H0 | 0,52 (5,8) | 0,71 (3,8) | 0,39 (16,3) | 0,39 (63,5) | 0,23 (91,8) | 0,60 | 0,58 |
| L1H1 | 0,17 (1,9) | 0,36 (2,0) | 0,10 (4,2) | 0,03 (5,1) | 0,01 (5,1) | 0,06 | 0,02 |
| L1H2 | 0,16 (1,7) | 0,39 (2,1) | 0,05 (2,2) | 0,00 (0,8) | 0,00 (0,8) | 0,02 | 0,01 |
| L1H3 | 0,29 (3,2) | 0,23 (1,2) | 0,32 (13,5) | 0,33 (52,7) | 0,22 (87,6) | 0,32 | 0,30 |
| L2H0 | 0,38 (4,2) | 0,53 (2,9) | 0,42 (17,8) | 0,48 (77,0) | 0,37 (146,1) | 0,47 | 0,41 |
| L2H1 | 0,16 (1,8) | 0,18 (1,0) | 0,17 (7,3) | 0,23 (37,8) | 0,15 (59,7) | 0,39 | 0,29 |
| L2H2 | 0,17 (1,9) | 0,35 (1,9) | 0,08 (3,5) | 0,06 (10,3) | 0,02 (8,5) | 0,29 | 0,09 |
| L2H3 | 0,52 (5,8) | 0,39 (2,1) | 0,45 (19,1) | 0,45 (72,7) | 0,21 (84,2) | 0,77 | 0,68 |

- **Dört baş örtenlere bakar.** L1H0, L1H3, L2H0 ve L2H3 gizli sorgularda kütlenin akış şehirlerinde %37–83'ünü, test sahnelerinde %45–93'ünü örtenlere verir: büyük şehirlerde eşit payın 17–75 katı (şehirde 5–7, karışıkta 2–4). Arkada olup üstüne binenlere eşit payın altında bakarlar (L1H0, L2H0, L2H3: 0,1–0,4 katı): yön önedir.
- L1H0 ve L2H3'ün kütlesi çoğunlukla görünen adaylaradır (%58–81); L1H3 ve L2H0 örtenlere bakar ama örtenleri çoğu kez kendileri gizlidir (görünenlere %8–47).
- Öbür sekiz baş (katman 0'ın hepsi, L1H1, L1H2, L2H1, L2H2) büyük şehirlerin gizli sorgularında kütlelerinin en çok %19'unu örtenlere verir; kütle örten kümesinin dışındadır. Ne taşıdıkları ölçülmedi.

## 7. Okuma

- **Az kullanılıyor: hayır** ("3."). Dikkatsiz model gizli ve görüneni ayıramaz; eğitim kaybı üç katı, görünenlerin sırası 3,5–4 kat derin.
- **Kalabalık ya da uzaklık istatistiği: hayır** ("4."). Gizli adaylar eklenince görünenlerin puanı düşmez. 25.600 blokta görünenlerin düşük puanının bir kısmı dikkatsiz biçimlerde de vardır ("3.").
- **Örtme benzeri: evet** ("5.", "6."). Örtenler kalkınca görünür olanın puanı yükselir, gizli kalanınki değişmez; dört başın kütlesi ekranda üstüne binen ve önde olan adaylardadır. Kendi bulduğu yöntem tam değildir: örtenlerin yarısı kalkınca gizli kalan hedefin puanı da yükselir.
- **Karesel maliyeti düşürme yolu var.** Ekranda üstüne binen adaylar azdır: bir adayın kutusu ortalama 64 (6.400 blok), 130 (25.600 blok) adayınkiyle kesişir (ortanca 56 ve 115, %95'i 110 ve 224, en çok 2.049 ve 7.326); bu çiftler bütün çiftlerin %4,0'ı ve %2,0'ıdır, test görüşlerinde %6,5. Sekiz başın baktığı yer bu kümenin dışındadır: o bilginin bedeli ancak yeniden eğitimle ölçülür.

## 8. Seçenekler (T3.4g5; S61)

S61'in seçenekleri; seçim A'dır (K88). Süreler seçim anındaki hesaptır, ölçülenler "9."dadır.

- **A. Ekranda üstüne binenlerle sınırlı dikkat.** Aday yalnız kutusu kendi kutusuyla kesişen adaylara bakar, önde ya da arkada; hangisinin önemli olduğunu model öğrenir. Dikkatin işi çiftlerin %2–4'üdür: 25.600 blokta katman başına ~0,3–0,5 ms, sorgu ~5–7 ms; büyüme ~4–5 kat. Bedel: komşuluğun kuralı mimariye konur (K87'nin sınırı; görev bunu sorulacak örnek sayar); çok büyük kutulu adaylarda iş düzensizdir; GPU'da komşu listesi ekran ızgarasıyla kurulur.
- **B. Ucuz ilk eleme.** Katmansız model (25.600 blokta 0,41 ms) bütün adayları puanlar; dikkatli model yalnız en olası ilk M adayda koşar, öbürleri gizli sayılır. "4." uzaktaki gizlilerin görünenlere etkisiz olduğunu gösterir. Bedel: ilk basamağın kaçırdığı görünen nesne listeye giremez (katmansız modelin p ≥ 0,01'de yakalaması 6.400 blokta 0,989, 25.600 blokta 0,977). M = 512'de sorgu ~1 ms.
- **C. Küçük anahtar kümesi.** Her aday bütün adaylara değil, ucuz modelin en olası saydığı M adaya bakar; her aday yine dikkatle puanlanır. L1H0 ve L2H3'ün kütlesi görünenlerdedir ("6."). Maliyet N · M: M = 256'da 25.600 blokta çiftlerin %4'ü, sorgu ~6 ms. Bedel: gizli örtenlere bakan iki baş (L1H3, L2H0) kümenin dışında kalan örtenleri göremez.
- **D. Nesne gruplarının tek adayla sorgulanması** (`docs/fikirler.md`). Aday sayısını düşürür; grubun tanımı ve etiketi ayrı tasarım ister.
- **E. Bugünkü yapı.** Karesel kalır; T3.4f9 bugünkü mimariyle başlar.
- **Öneri (Claude).** A: tanının doğrudan gösterdiği yapıdır ve ilk basamağın hatasına bağlı değildir. Kabul önerisi: üç basamak testte her türde tutar (K59, K73); sorgu 25.600 blokta 28 ms'nin en çok yarısıdır; 6.400'den 25.600 bloğa büyümesi 9,9 kattan küçüktür; eşlik tutar.

## 9. Yerel dikkat (T3.4g5; K88, K89)

- **Model** (`visibility.py --local`, `local_mask`). Mimari `nesne-buyuk-32`'ninkidir; dikkat maskelidir: aday kendisine ve kutusu kendisininkiyle pozitif alanda kesişen adaylara bakar. Ağırlıklarda `local_attention` tamponu işarettir. Tek katmanlı denemede kutusu kesişmeyen bir adayın değişimi çıktıyı tam 0 değiştirir. Zemin her kutuyla kesişir: üç katmanda bilgi her adaya ulaşabilir.
- **Eğitim.** "13."ün verisi ve yöntemi (`--objects --local --epochs 30 --folds 4 --groups --bucket`), kullanıcının onayıyla. Son model 363 s, katlar 4 × 220–230 s. Son kayıp 0,0591 (`nesne-buyuk-32` 0,0602). Saklandığı yer git'in dışındaki `models/nesne-yerel-32`'dir.
- **WGSL.** Gömmeden sonra üç geçiş: kutu merkezinin Morton anahtarı (eksen başına 10 bit); sıra (anahtarların kararlı taban sıralaması, dört geçişte beşer bit; T3.4h3'e dek her adayın yeri kendinden küçük anahtarların sayısıydı, aynı sırayı verir); kutuların sırayla toplanması ve 16'lık karoların birleşik kutusu. Dikkat sıraya göre 16 sorguluk bloklarla koşar. 64 karonun birleşik kutusu bir adımda sınanır, yalnız bloğunkiyle kesişenler okunur. Her bloğun anahtarları 8 parçaya bölünür, her parça bir iş grubudur; parçaların softmax'i sabit sırayla birleşir.
- **Neden böyle.** Morton sırasında karoların 25.600 blokta %7,9'u, 6.400 blokta %17'si kesişen çift taşır (doğal sırada %35 ve %63); birleşik kutuyla okunan karolar %8,4 ve %18'dir. Ama her görüşte 1–4 blok (zemin, göze yakın binalar) karoların yarısından çoğunu okur. Bölmeden önce dikkat 25.600 blokta katman başına 2,4 ms'ydi, bu blokların süresi; bölünce 0,64 ms.

**Doğruluk** (test görüşleri; eşik kat dışı puanlarda, K78, K79; "13.1"in biçimi):

| Basamak | Eşik | Tür | Doğru alan: ortalama | En kötü %5 | Liste / aday | Kesinlik | Yakalama |
|---|---:|---|---:|---:|---:|---:|---:|
| %90 / %75 | 0,0013 | büyük şehir | %100,00 | %99,95 | 0,108 | 0,310 | 0,998 |
| %90 / %75 | 0,0013 | şehir | %99,95 | %99,00 | 0,686 | 0,547 | 0,996 |
| %90 / %75 | 0,0013 | karışık | %99,06 | %81,22 | 0,934 | 0,617 | 0,986 |
| %95 / %85 | 0,0005 | büyük şehir | %100,00 | %99,96 | 0,127 | 0,265 | 0,999 |
| %95 / %85 | 0,0005 | şehir | %99,96 | %99,16 | 0,719 | 0,522 | 0,997 |
| %95 / %85 | 0,0005 | karışık | %99,45 | %88,94 | 0,949 | 0,611 | 0,991 |
| %99 / %95 | 0,0002 | büyük şehir | %100,00 | %99,99 | 0,163 | 0,207 | 1,000 |
| %99 / %95 | 0,0002 | şehir | %99,98 | %99,64 | 0,764 | 0,492 | 0,999 |
| %99 / %95 | 0,0002 | karışık | %99,70 | **%94,08** | 0,964 | 0,604 | 0,995 |

- **İlk iki basamak üç türde tutar; üçüncüsü karışıkta tutmaz** (K89; gevşetilmedi). Kat dışı puanlarda karışık %99,91 / %98,29'dur, grupların tuttuğu pay 0,980. `nesne-buyuk-32`'de aynı satır %100,00 / %99,98'di.
- **Sıra** (`priority_report`, test). İlk k aday görünen alanın büyük şehirde %99,83'ünü, şehirde %99,35'ini, karışıkta %95,64'ünü kaplar (`nesne-buyuk-32`: %99,85, %99,28, %95,62).

**Süre** (GPU boşken; görüş başına 5 sorgunun ortancası, ms):

| Model | 6.400 blok: ortanca / %95 / en uzun | 25.600 blok | Büyüme | Dikkat, katman başına: 6.400 / 25.600 |
|---|---|---|---:|---|
| `nesne-buyuk-32` | 2,82 / 3,82 / 4,19 | 28,72 / 32,62 / 36,99 | 10,2× | 0,61 / 8,02 |
| Yerel | 1,66 / 2,13 / 2,33 | 7,05 / 8,05 / 8,73 | 4,3× | 0,12 / 0,64 |

- **Süre koşulu tutar** (K89): 7,05 ≤ 14 ms, büyüme 4,3 < 9,9. 25.600 blokta geçişin geri kalanı baskındır: üç katmanın sorgu, anahtar ve değer izdüşümü ve ileri beslemesi 4,5 ms, sıra 0,39 ms, dikkat ve birleştirme 2,2 ms. Test görüşlerinde ortanca 0,42–0,86 ms.
- **Eşlik** (`--infer`, 1.800 test görüşü). Aday kümeleri her görüşte PyTorch'unkidir, hiçbir basamakta iki yanda farklı listelenen nesne yoktur. Farkların en büyüğü öznitelikte 3,2·10⁻⁴, puanda 3,2·10⁻⁵; ikinci çıkışta 6,0·10⁻³ (büyük şehirde; nedeni ölçülmedi).

**Akış şehirlerinde** ("13.3"ün satırları; p ≥ 0,00028 `nesne-buyuk-32`'nin ilk basamağının eşiğidir):

| | 6.400: `nesne-buyuk-32` | 6.400: yerel | 25.600: `nesne-buyuk-32` | 25.600: yerel |
|---|---|---|---|---|
| Gizli: ortanca / %99 | 0,000 / 0,197 | 0,000 / 0,255 | 0,000 / 0,035 | 0,000 / 0,104 |
| Görünen: %5 / ortanca | 0,023 / 0,694 | 0,111 / 0,875 | 0,000 / 0,164 | 0,094 / 0,743 |
| p ≥ 0,9: kesinlik / yakalama | 0,92 / 0,35 | 0,93 / 0,47 | 0,79 / 0,26 | 0,86 / 0,40 |
| p ≥ 0,00028: nesne / görüş; yakalama | 120; 1,000 | 116; 1,000 | 853; 0,962 | 537; 1,000 |
| Görünenlerin sırası: ortanca / %90 / %99 | 17 / 57 / 115 | 16 / 51 / 83 | 41 / 502 / 1.896 | 28 / 116 / 193 |

- **Büyük şehre taşınma iyileşti.** 25.600 blokta görünenlerin puan ortancası 0,164'ten 0,743'e, sıralarının %90'lık dilimi 502'den 116'ya iner; ilk basamağın listesi kısalır, yakalama 1,000 olur. Bütün adaylara dikkatte bir sorgunun kütlesi binlerce ilgisiz adaya dağılır; yerel dikkatte komşu sayısı eğitimdekine yakındır. "3."teki kalan payın açıklaması budur diye okunabilir; ayrıca ölçülmedi.
- **Yüz modelinde** (T3.4h; K90, K93): yerel dikkat temel ve iki yüzlü modelde, payla (`model.md` "3.5").
- **Açık noktalar.** Üçüncü basamak karışıkta (K87'nin çizgisinde yeniden ölçülür). Dikkatin parça tamponu nesne başına 2.560 bayttır: 25.601 nesnede 66 MB; 102.400 blokta 262 MB, wgpu'nun varsayılan bağlama sınırını (128 MB) aşar. Pencere nesne modelini yüklemez (K84).
