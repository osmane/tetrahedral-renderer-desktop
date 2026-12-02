# Görünürlük modeli (T3.4)

Tür T (T3.4; K71–K80). Faz 3'ün modeli: eğitim verisi, ilk model, değerlendirme ve çıkarım. Esası `noral-gorunurluk.md`'dir; görevin bölünmesi ve kabulü `docs/gorevler/T3.4.md`'dedir. Bugün "1." (T3.4a), "2." (T3.4b) ve "3." (T3.4c) uygulandı; "3.3" T3.4d'nin ilk iki adımının ölçümüdür.

## 1. Eğitim verisi (T3.4a)

- **Sahneler** (K75). İki tür, 100 blok boyunda. *Şehir:* ayrık, zeminli, 100 kutu (1.212 üçgen, 606 yüz; K63). *Karışık cisimler:* genel örtüşme sahnesi (`tetra::scenes::Clutter`), 32 küçük cisim (kutu, ikosfer, silindir, rastgele dışbükey cisim sırayla) ve 2 büyük (levha, çubuk), ortalama 1 komşu; ≈1.500 üçgen, 1.730–1.919 yüz. Cisimler birbirini keser; ikisinde de zarf w = 0,01'dir. Kayıtta `scene clutter 32 <tohum> e0.01` (`labels::training_clutter`).
- **Bölünme.** Şehirde 8 (tohum 1–8), karışık cisimlerde 32 eğitim sahnesi (tohum 1–32; K77); tür başına 2 test sahnesi (tohum 1001, 1002). Test sahneleri ve yolları eğitimde görülmez.
- **Pozlar** (`--path roam`, `labels::roam_poses`). Sahne başına 300; sahne tohumundan. *Gezer yol* (`roam`, ilk yarı): sahnenin kutusunun üstünden başlar; her pozda kutunun en büyük kenarının (s) yüzde biri kadar bakışı boyunca ilerler; yönü rastgele 8°'ye, eğimi 4°'ye kadar döner (eğim ±40°), göz merkezden uzaklaştıkça (0,15 s'den 0,5 s'ye) merkeze doğru 6° ve 3°'ye kadar ek döner; kutudan (her yanda s / 20 büyütülmüş) çıkacaksa geri döner. *Rastgele* (`random`, ikinci yarı): hedef büyütülmüş kutuda düzgün dağılımlı, bakış kutunun içinde düzgün dağılımlı bir noktaya (eğim ±60°). Her göz bir öncekinden hedefine adımla yürür, yüzeyin önünde durur (`Visibility::step_eye`). Gözü bir cismin içinde bırakan adım reddedilir, göz yerinde kalır (`labels::inside_an_object`: cismin pozundaki kaynak üçgenleriyle, dünya koordinatında ışın sayımı, f64). Bu poz seçimidir, etiket değil; etiket tet kamerasınındır.
- **İlk deneme** merkeze çekmesiz ve bakışı rastgele yöndeydi: karışık cisimlerde gezer yolun karelerinin ortancası 0 görünen yüzdü (göz kutunun kenarında dışarı bakıyordu). Çekmeyle iki sahnede 56 ve 18'dir.
- **Yarıktan içeri** (T3.4b'de bulundu). Cisimlerin kesiştiği yerde zarfın yarığı gözün adımını cismin içine geçirebilir: ret yokken clutter-2'nin 300 görüşünün 110'unda göz çubuğun içindeydi ve görünen yüzleri içten görüyordu. Mesh'in sahip kümeleri bunu söyleyemez: zarf kipinde başka cisimleri kesen cisimler sahip kümelerine girmez (clutter-2'nin 14 kümesi yalnız kesişmeyen tek cisimlerdir). Temsilin tutulan üçgenleri de yetmez: kesişen cismin temsili yarıkta açıktır, ışın delikten geçer (ilk denemede testin 8 görüşünde göz bir silindirin içindeydi). Kaynak üçgenleri kapalıdır. Retle karışık sahnelerde sahne başına 2–110 adım reddedilir.
- **Komut.** `tetra-viewer --export-training <dizin> [--kinds city,clutter,bigcity] [--train <n>|<tür>=<n>,…] [--test <n>] [--poses <n>] [--view-threads <n>]`; `--train` bir sayıyla bütün türleri, `city=8,clutter=32` biçimiyle türleri ayrı ayrı (varsayılan) verir. Varsayılan türler bu modelin iki türüdür; `bigcity` akış modelinin büyük şehridir (K85; `akis-modeli.md` "12."). Her sahnenin kaydı (`etiket-kaydi.md`, hücresiz) `<dizin>/records/<tür>-<tohum>.txt`; dizileri `<dizin>/train/` ve `<dizin>/test/`. Kod `rust/tetra-viewer/src/dataset.rs`.

### 1.1 Diziler

Numpy dosyaları (`.npy` 1.0, küçük uçlu); Python kaydın metnini okumaz. Bir dizin kayıtların dizilerini kayıt sırasıyla art arda tutar. Ofset dizileri (`scene_faces`, `face_triangles`, `view_visible`) her öğenin ilkini, sonra toplamı verir.

| Dosya | Tür, biçim | İçerik |
|---|---|---|
| `scenes.txt` | metin | Kayıt başına satır: sıra, ad, sahne sözcükleri, nesne, yüz, üçgen, kare sayısı |
| `scene_faces` | i8, S + 1 | Sahnenin ilk yüzü |
| `face_object`, `face_facet` | i4, F | Yüzün sahnedeki nesnesi, nesnedeki yüz numarası (`part` satırınınki) |
| `face_normal` | f4, F × 3 | Birim dış normal |
| `face_triangles`, `triangles` | i8, F + 1; f4, T × 3 × 3 | Yüzün temsilde tutulan üçgenleri, köşeler görüntüleme koordinatında, dışa dönük |
| `view_scene`, `view_camera` | i4, V; f4, V × 11 | Görüşün sahnesi; göz (görüntüleme), bakış, yukarı, düşey açı (radyan), en boy oranı |
| `view_flags` | u1, V | 1 görüş başarısız, 2 çözülemeyen hücre var |
| `view_visible`, `visible_face` | i8, V + 1; i4, N | Görüşün görünen yüzleri (yüz dizisine sıra), artan |
| `visible_area`, `visible_whole` | f4, N; u1, N | Görünen bölgenin ekranın payı olarak izdüşen alanı; yüz bütün mü |
| `face_open` | u1, F | Yüzün nesnesi açık mı (çekirdeğin sözü; T3.4j, `etiket-kaydi.md` "2.") |
| `view_kind` | u1, V | Pozun türü: 1 sokak, 2 alçak uçuş, 3 uzaktan, 4 gezinti, 5 rastgele, 0 başka (`oturumlu-egitim.md` "2.") |

- **Gizli yazılmaz** (K67): görünmeyen yüzler sahnenin yüzlerinden görüşün listesi çıkarılınca bulunur.
- **İzdüşen alan** (K73). Parçanın halkaları, istenen kameranın (bakış, yukarı, açı, oran) görüntü düzlemine izdüşürülür; alan bütün halkaların ayakkabı bağı formülüyle (delikler ters yönde) toplanır, ekranın alanına bölünür. Kaydın kesin köşelerinin görüntüleme dönüşümüdür (K6). Bir görüşün parçaları ekranda örtüşmez; alanların toplamı en çok 1'dir. Aynı yüzün birden çok parçası toplanır.
- **Aynılık** (K4). Kayıt ve diziler işçi sayısından bağımsızdır; dizin karması `--export-training`'in raporundadır. T3.4j1'den beri karma iki yeni diziyle hesaplanır: eğitim `932428f80823787f`, test `0eb6a9c99fe90525`; "1.2"deki karmaların 14 dosyası bayt bayt aynıdır (yeniden üretildi).

### 1.2 Ölçüm

Ölçüm makinesi (K3), release, 10 işçi. Sorgu tet kamerasının görüşüdür; sahne başına 300 kare.

| Tür | Yükleme ms | Sorgu ms: ortanca | %95 | en uzun | sahne başına toplam s | Görünen yüz: ortanca | %95 | Kayıt MB |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Şehir (10 sahne) | 26–32 | 1,7–2,6 | 5,8–9,7 | 19,3 | 0,64–1,01 | 14–28 | 57–109 | 2,2–3,6 |
| Karışık cisimler (34) | 170–460 | 1,7–7,7 | 21,1–55,7 | 137,4 | 1,6–4,0 | 24–78 | 156–308 | 4,9–9,5 |

- **Bütün** 115,4 s. T3.4a'nın 20 sahnelik planı 10 işçide 42,7 s, 1 işçide (eğitimle aynı anda) 183,4 s sürdü; kayıtların ve dizilerin karmaları iki işçi sayısında aynıydı. Başarısız görüş, çekirdeğin reddettiği adım ya da nesne ve çözülemeyen hücreli kare yoktur.
- **Diziler.** Eğitim: 40 sahne, 61.503 yüz, 138.714 üçgen, 12.000 görüş, 733.542 görünen yüz; 14,0 MB, karma `ad287402ee2c0eb9` (K77'den önceki 16 sahnenin karması `2962dca30abae92f`). Test: 4 sahne, 4.874 yüz, 11.468 üçgen, 1.200 görüş, 56.224 görünen yüz; 1,1 MB, karma `3a67da5ee36c89c8` (K77'den önceyle aynı). Kayıtlar 271 MB.
- **Dağılım.** Görünen yüzler ekranın ortancada %63'ünü (test %74) kaplar; boş görüş eğitimde 184 (%1,5), testte 9. Eğitimde görüşün görünen yüzleri sahnenin yüzlerinin ortancada %2,6'sı, %95'lik dilimde %13,5'idir: sınıflar çok dengesizdir.

### 1.3 Sınama

`rust/tetra-viewer/tests/dataset.rs` ve `dataset.rs`'in birim testleri. Küçük plan: 16 kutuluk şehir ve 8 cisimli karışık sahne, birer eğitim ve test sahnesi, 12 poz.

- **Aynılık.** 1 ve 3 işçide kayıtlar ve diziler bayt bayt aynı; bölünmelerin sahneleri `city-1`, `clutter-1`, `city-1001`, `clutter-1001`.
- **Gözler dışarıda.** Gezer yolun hiçbir gözü bir cismin içinde değildir (`inside_an_object`).
- **Bağlar ve alan.** Her görünen yüz kendi sahnesinin yüzlerindedir, görüş içinde artar; alanı sonlu ve pozitiftir; görüşün alanları toplamı ≤ 1 + 10⁻⁵.
- **Birim.** Başlığın 64 bayta dolgusu ve satır sonu; gözün önündeki karenin ve deliğin ekrandaki payı, gözün arkasındaki köşe NaN.

## 2. İlk model (T3.4b)

Kod `tools/train/visibility.py` (PyTorch 2.0.1; K75): `python tools/train/visibility.py <veri dizini> <çıktı dizini> [--epochs n] [--pairs] [--folds k] [--groups] [--load <model.pt>] [--export <dizin>]`; `--load` eğitimsiz değerlendirir (katların modelleri yine eğitilir). `--objects` akışın nesne modelidir (`akis-modeli.md`). Çıktı `model.pt` (ağırlıklar), `report.json` ve katlarla `oof_scores.npy`'dir; `--export` çıkarımın girdisini yazar ("3.").

- **Adaylar.** Görüşün adayları göze dönük (n · (göz − ağırlık merkezi) > 0) ve frustuma değen yüzlerdir: üçgenlerinin gözün 10⁻⁷ önündeki düzlemle kırpılmış hâlinin ekrandaki kutusu ekranla kesişir. Kapalı cisimlerin dışındaki gözde her görünen yüz adaydır. Kaçan, zarfın yarığından iç yüzü görünen yüzlerdir ("2.1").
- **Öznitelikler** (18, kameranın çerçevesinde): ağırlık merkezinin yönü ve uzaklığının logaritması, normal, bakış kosinüsü, alanın uzaklığın karesine oranının logaritması, kırpılmış ekran kutusu (±1'e) ve ekrandaki payı, en yakın ve en uzak derinliğin logaritması, göz düzlemini kesme, yüz düzleminin göze uzaklığının logaritması. Eğitim kümesinin ortalaması ve sapmasıyla ölçeklenir.
- **Mimari.** Görüşün adaylarının kümesi üzerinde transformer: iki katmanlı gömme (64), 3 ön-normlu kodlayıcı katmanı (4 baş, ileri besleme 128), aday başına bir puan; 105.857 parametre. Konum kodlaması yoktur; adayların ilişkisini dikkat kurar.
- **Kayıp.** İkili çapraz entropi; görünen yüzün ağırlığı 2 + 100 · alan (ekranın payı), gizli adayınki 1: kaçan görünür yüz delik bırakır, ekranda büyüdükçe ağır cezalandırılır (`noral-gorunurluk.md` "5."). AdamW, tek döngülü öğrenme hızı (en çok 10⁻³), 16 görüşlük yığın.
- **Eşik.** Liste, eşiğe eşit ya da üstünde puan alan adaylardır; test görüşlerine eğitim sahnelerinde seçilen eşik uygulanır. Bir basamağın (ortalama ve en kötü %5; K59, K73) eşiği:
  - *Kat dışı* (`--folds 4`, K78). Her türün eğitim sahneleri tohumlarının kalanına göre 4 kata ayrılır; her katı öbür katlarla eğitilen model puanlar. Değerlendirilen model bütün eğitim sahneleriyle eğitilendir.
  - *Sahne grupları* (`--groups`, K79). Kat dışı puanlarda, her türün eğitim sahnelerinden testin o türdeki sahne sayısı kadarlık bütün grupların (çiftler: şehirde 28, karışıkta 496) en az %95'inde basamağın tuttuğu en büyük değer.
  - Seçeneksiz: eğitim sahnelerinde iki türün de basamağı tuttuğu en büyük değer (ilk değerlendirmeler).
- **Raporlananlar.** Tür başına (şehir, karışık) ve bölünme başına: doğru alanın ortalaması ve en kötü %5'lik görüşlerinin ortalaması (K73), listenin adaylara oranı, yüz ve nesne düzeyinde kesinlik ve yakalama oranı. "Bütün adaylar" satırı süzgecin izin verdiği en iyi doğruluktur.

### 2.1 Sonuç

Ölçüm makinesi (K3), RTX 3060, CUDA; 30 tur. Sayılar test görüşlerinindir (tür başına 600; test dizisi K77'den önceyle aynıdır); eğitiminkiler `report.json`'dadır. Eşik ilk basamağındır.

| Model, karışık sahne | Eşik | Tür | Doğru alan: ortalama | En kötü %5 | Liste / aday | Kesinlik | Yakalama | Nesne kesinliği |
|---|---|---|---:|---:|---:|---:|---:|---:|
| Bütün adaylar | 0 | şehir | %100 | %100 | 1 | 0,34 | 1 | 0,38 |
| Bütün adaylar | 0 | karışık | %99,2 | %83,7 | 1 | 0,37 | 1 | 0,59 |
| Temel, 8 | eğitim, 0,797 | şehir | %98,4 | %86,6 | 0,32 | 0,89 | 0,84 | 0,89 |
| Temel, 8 | eğitim, 0,797 | karışık | %95,3 | %55,7 | 0,33 | 0,84 | 0,76 | 0,91 |
| Çift yanlılığı, 8 | eğitim, 0,847 | şehir | %98,3 | %85,0 | 0,31 | 0,93 | 0,85 | 0,92 |
| Çift yanlılığı, 8 | eğitim, 0,847 | karışık | %95,1 | %62,2 | 0,31 | 0,88 | 0,73 | 0,91 |
| Temel, 32 | eğitim, 0,923 | şehir | %97,2 | %82,0 | 0,27 | 0,95 | 0,75 | 0,95 |
| Temel, 32 | eğitim, 0,923 | karışık | %96,0 | %60,7 | 0,30 | 0,95 | 0,77 | 0,97 |
| Temel, 32 | kat dışı, 0,739 | şehir | %98,7 | %88,5 | 0,33 | 0,89 | 0,86 | 0,89 |
| Temel, 32 | kat dışı, 0,739 | karışık | %98,0 | %73,1 | 0,36 | 0,90 | 0,87 | 0,95 |
| İki yüzlü, 32 | sahne grupları, 0,395 | şehir | %99,7 | %96,1 | 0,16 | 0,80 | 0,95 | 0,81 |
| İki yüzlü, 32 | sahne grupları, 0,395 | karışık | %99,3 | %88,3 | 0,19 | 0,78 | 0,90 | 0,89 |

- **Temel model** (8 karışık sahne; 206 s, 105.985 parametre). Görüş başına testte şehirde 77,5 aday, 26,4 görünen yüz; karışıkta 170,1 ve 62,7. Şehirde ilk basamak geçer; karışık cisimlerde ortalama geçer, en kötü %5 geçmez.
- **Çift yanlılığı** (`--pairs`, K76; 978 s, 106.285 parametre). Her katmanın dikkatine aday çiftinin geometrisinden (ekran kutularının örtüşmesi, derinlik sırası) bir yanlılık eklenir. Karışık cisimlerin en kötü %5'i 6,5 puan yükselir, şehirde 1,6 puan düşer; ilk basamak yine geçmez. 32 sahneyle tur başına ~200 s'dir (GPU belleği dolar); o koşu 5. turda durduruldu.
- **Veri artışı** (K77; 650 s). Eğitim eşiğinde karışık cisimlerin en kötü %5'i testte %55,7'den %60,7'ye çıkar, şehirde %86,6'dan %82,0'a iner. Eğitimde ikinci basamak da tutar; üçüncüsü bütün adaylarla bile tutmaz.
- **Eğitim eşiği taşınmaz** (K78). Model kendi eğitim sahnelerini emin puanlar: görünen alanın eğitim eşiğinin altında kalan payı eğitimde %1,6, testte %2,3. En büyük kaçan yüzlerin puanı 0,85–0,92'dir; çoğu göz düzlemini kesen, ekranı kaplayan yüzlerdir. Kat dışı eşikte (0,739) testte karışık cisimler %73,1 ile geçmez; kat modelleri 4 × 480 s.
- **Sınırdaki eşik yarı yarıyadır** (K79). Kat dışı puanlarda basamağı tutan en büyük eşik, kat dışı sahnelerde en kötü %5'i tam %75'e getirir; iki sahnelik test başka bir örneklemdir. O eşikte kat dışı karışık sahne çiftlerinin %62,7'si basamağı tutar, şehrinkilerin hepsi.
- **Süzgecin tavanı** (K80). Bütün adaylarla testte karışık cisimlerin en kötü %5'i %83,7'dir; kat dışı eğitim sahnesi çiftlerinin yalnız %87,7'si ilk basamağı tutar. clutter-7'nin (%50,1) ve clutter-3'ün (%60,0) tavanı tek başına %75'in altındadır. Düşen görünür alanın tamamı gözden öte dönük yüzlerindir: cisimlerin kesiştiği yerde zarfın yarığı bir yüzün içini gösterir (eğitimde karışık cisimlerin görünür alanının %0,96'sı, clutter-3'te %4,1'i). K79'un kuralı bu süzgeçle karışık cisimlerde hiçbir eşikte tutmaz.
- **İki yüzlü adaylar** (K80; son model 3.890 s, katlar 4 × ~1.840 s, 30 tur). Süzgeç görünür yüz düşürmez; adaylar görüş başına testte şehirde 191, karışıkta 401'dir (önce 78 ve 170). K79'un ilk basamak eşiğinde (0,395) kat dışı karışık sahne çiftlerinin %95,2'si basamağı tutar ve testte iki tür de geçer: **T3.4b'nin kabulü sağlandı.** İkinci basamağın eşiğinde (0,124) testte şehir %99,9 / %98,2, karışık %99,7 / %95,0; üçüncününkinde (0,0046) %99,99 / %99,8 ve %99,95 / %98,9, liste adayların %25 ve %44'ü.
- **Ortalama hedefli eşik** (ilk değerlendirme, 8 sahne): eğitimde ortalaması %99'u tutan eşikle karışık cisimler testte temelde %96,7 ve %63,6, çiftli modelde %96,4 ve %68,1'dir.
- **Göz düzlemini kesen yüzler.** İlk özniteliklerde böyle yüzün kutusu bütün ekran, en yakın derinliği sabit sayılıyordu; karışık cisimlerin en kötü görüşlerinde kaçan büyük yüzlerin %74'ü bunlardı (adayların %19'u). Kutu gözün önündeki düzlemle kırpılınca ortalama hedefli eşikte testte karışık cisimlerin en kötü %5'i %44,4'ten %63,6'ya, şehirde %87,1'den %91,0'a çıktı; adaylar %16 azaldı.
- **Gözün cisim içinde kalması** ilk iki denemede süzgecin tavanını %55,5'e düşürüyordu ("1."): ret kaynak üçgenleriyle yapılınca kalktı.
- **A'da doğruluk tek başına kabul değildir.** Eşik düştükçe doğruluk artar, bütün adaylar ilk basamağı ortalamada tutar; bedel listenin boyudur. Listenin yeterince küçük olup olmadığını akış kapısı tartar (T3.4d, K70).

## 3. Çıkarım (T3.4c)

Kod `rust/tetra-viewer/src/infer.rs` (K72, K75): dışa yazılan model, wgpu üzerinde elle yazılmış WGSL hesaplama gölgelendiricileriyle; kütüphane yoktur.

- **Dışa yazım** (`visibility.py --export <dizin>`): `weights.npy` (bütün tensörler tek f4 dizide), `weights.txt` (ad, biçim, ofset), `thresholds.txt` (basamak başına eşik), `candidates.txt` (süzgeç: `front`, `two-sided`, `open` ya da `objects`), `plan.txt` (eğitimin sahneleri; `yapay-zeka-gorusu.md` "7."), eşlik için test görüşlerinin adayları, ham öznitelikleri ve puanları. Yalnız çift yanlılıksız model okunur.
- **Sahne ve kamera.** Yüzlerin üçgenleri, normali, alanı ve ağırlık merkezi bir kez yüklenir (alan ve merkez f64'te toplanır); sorgu yalnız kamerayı yükler, çerçevesi f64'te dikleştirilir.
- **Sorgu** tek hesaplama geçişidir, 13 gönderim. Yüz başına iş parçacığı adayları ve öznitelikleri hesaplar (eğitim aracınınkiyle aynı hesap, f32). Tek iş grubu adayları yüz sırasında, sabit sıralı taramayla sıkıştırır; sayıları sonraki gönderimlerin iş grubu sayısını GPU'da verir (dolaylı gönderim). Gömme, katmanların norm ve q, k, v'si, çıkış izdüşümü, norm ve ileri beslemesi ve puan 16 adaylık bloklarla koşar: iş parçacığı bir çıkıştır, her ağırlık 16 satır için bir kez okunur; matrisler yüklenirken devrik bir kopyaları da yazılır, komşu iş parçacıkları komşu ağırlıkları okur (T3.4h3; önce dört satırlık bloklar ve PyTorch'un düzeni, "3.5"). Dikkatte iş grubu 16 adaydır, iş parçacığı bir aday ve baştır; anahtarlar ve değerler 16'lık döşemelerle paylaşılan belleğe gelir, softmax yürüyen en büyükle tek geçişlidir.
- **Aynılık.** Toplamlar sabit sıradadır, indirgemeler sabit ağaçtadır: aynı sahne, kamera ve ağırlık aynı puanı verir. Çıktı GPU'da kalır; okunması isteğe bağlıdır.
- **Eşlik** (`tetra-viewer --infer <bölünme> <dışa yazım> [--runs n]`; 1.200 test görüşü). Temel modelde ve iki yüzlü modelde aday kümeleri her görüşte PyTorch'unkidir. Öznitelik farkı en çok 8,5·10⁻³ (yüz düzleminin uzaklığının logaritması, sıfıra yakın uzaklıkta), puan farkı en çok 2,0·10⁻⁴ ve 2,8·10⁻⁴. Hiçbir basamağın eşiğinde iki yanda farklı listelenen yüz yoktur; K73'ün doğrulukları aynıdır.
- **Süre** (ölçüm makinesi, RTX 3060, Vulkan, GPU boşken; görüş başına art arda 5 sorgunun ortancası). GPU geçişi zaman damgalarıyla, ortanca / %95 / en uzun: temel modelde şehirde 0,38 / 0,45 / 0,57 ms, karışıkta 0,40 / 0,97 / 1,53; iki yüzlü modelde 0,45 / 0,71 / 0,98 ve 0,54 / 2,08 / 3,61. Gidiş-dönüş (kameranın yüklenmesi, geçiş, sayının, adayların ve puanların okunması) ortancada 0,54–0,74 ms.
- **Aday sayısıyla büyür** (iki yüzlü model). 100'den az adayda 0,36–0,37 ms, 100–199'da 0,44, 200–399'da 0,56, 400–999'da 0,74–1,12, 1.000–2.999'da 2,07 ms. 400'den çok adayda dikkat katman başına 0,12–0,27 ms ile geçişin yarısıdır.
- **Yazılışlar.** Aday başına bir iş parçacığı: GPU geçişi ortancada 22–23 ms. Aday başına iş grubu: 0,45–0,55 ms, 400 ve üstü adayda 6,5 ms; dikkatin anahtar döşemeleriyle 3,8 ms. Dört adaylık satırlar ve 16 adaylık dikkat büyük görüşte farkı açtı ("3.2"); satırlar T3.4h3'te 16 adaylıktır.

### 3.1 Görüntüleyicide (T3.4c2)

T3.4c2 Görünüm panelinde "Modelin listesi" katmanını kurdu. T3.4e1 onu "Yapay zekâ görüşü" panelinin model görüşü kipine taşıdı (`yapay-zeka-gorusu.md`; K81): `--model <dışa yazım>` panelin açılıştaki modelidir, `--ai-view model` kipi açar. Yalnız tek dünyalı sahnede çizilir.

- **Yüzler.** Katman açıkken çekirdek iş parçacığı sahnenin yüzlerini kaydın sırasıyla verir (`infer::scene_faces_of`, `draw::Fill::model`): her nesnenin temsili, yüzleri sırayla, her yüzün tutulan üçgenleri sırayla, görüntüleme koordinatında. Eğitim verisinin aynı sahnedeki yüzleriyle bit bit aynıdır (`tests/dataset.rs`).
- **Kare.** Sorgu karenin kodlayıcısına girer: kipin kamerası (tet kamerası; `yapay-zeka-gorusu.md` "3.") ve panelin eşiği; ikisi değişmedikçe yinelenmez. Listenin maskesi GPU'da yazılır (`mark`, 64 adaylık iş gruplarıyla); kip yüzlerin üçgenlerini maskeyle süzerek, opak ve derinlik testiyle çizer (`vs_model`). Çizim için CPU'ya bir şey okunmaz; satırın sayıları beklemeden okunur.
- **Görüntü.** city-1'in ilk eğitim görüşünden (göz (0; 0,087; 0), −140,9°, −20°, 60°) modelin listesi tet kamerasının görünen hücreleriyle gözle aynıdır. Serbest kameranın küpü uzaktan gören bakışında (eğitimin dışında) tabanı ve kutuların bir kısmını listeler, çatıların çoğunu listelemez.
- **Ölçüm** (`--shot <png> --no-vsync --time-frames n`): n karenin aralıkları, sonra n karede modelin geçişi zaman damgasıyla, her karede beklenerek. İki yüzlü model, aynı eğitim gözü, 300 kare, GPU boşken: model katmanıyla kare aralığı ortancada 0,56 ms (%95 0,64), yalnız yüzeylerle 0,52 ms; modelin geçişi 0,46 ms (en uzun 0,47). Kipin ölçümü `yapay-zeka-gorusu.md` "9."dadır.

### 3.2 Akış şehrinde (T3.4d'nin ön ölçümü)

T3.6'nın 6.400 bloklu şehri (ayrık, zeminli, tohum 1, zarf w = 0,01), akış yolu (570 kare; `akis-ve-pop-in.md` "3."). Kayıt `--export-labels <kayıt> 6400 --path stream`, dizileri `--record-arrays <kayıt> <dizin>`. Temel model (32 karışık sahne), eğitim eşiği (0,923).

- **Doğruluk taşınır** (`--infer <diziler> <dışa yazım> --all`). 38.406 yüz; görüş başına 3.077 aday, ~42 görünen yüz. İlk basamağın eşiğinde ortalama %99,3, en kötü %5 %91,7, liste adayların %1,9'u; ikinci basamağın eşiğinde (0,653) %99,8 ve %96,8, liste %7,0. 100 kutuluk şehirlerde eğitilen model, sokak düzeyinde büyük şehre taşınır.
- **Süre.** Aday başına iş grubuyla geçiş ortancada 135 ms'ydi (dikkat katman başına 36 ms); 16 adaylık dikkat bloğuyla 44 ms; dört adaylık satır bloklarıyla eğitim GPU'yu paylaşırken 12,0 ms, GPU boşken 7,7 ms (%95 11,2, en uzun 12,9). 60 Hz'de bir kareden kısadır: akışın 2–4 karede bir sorgu bütçesine sığar.
- **İki yüzlü model büyük şehirde.** Adaylar görüş başına 9.281'dir (üç katı); geçiş ortancada 52 ms, en uzun 92 (dikkat katman başına 16 ms). İlk basamağın eşiğinde (0,395) doğruluk %89,1 / %55,1'e düşer; üçüncününkinde (0,0046) %99,6 / %95,1, liste adayların %5,9'u. Akış ölçümleri temel modelledir.
- **Eşikle nesne kümesi kapıyı geçmez** (`--model-sets`, `--simulate-stream --model`; M<d>+8: T<d>+8'in zamanlaması, kümeler modelden). 0,923'te yanlış nesneler küçük bütçeyi doldurur (sokakta 1×'te pop-in %12,5) ve kaçanlar %0,13 bırakır; eşik düşünce (0,739, 0,5) liste kare başına 38'den 115 ve 209 nesneye çıkar, küçük bütçe daha çok dolar.
- **Beklenen alanla sıralama** (`--weighted`, eşik 0,05). Nesnenin ağırlığı adaylarının puanı ile ekran kutusu payının çarpımlarının toplamıdır: modelin kendi ölçüsü, öğretmenin pikselleri değil. Bant 16, gecikme 2 karede en iyi Z'ye göre pop-in azalması: binaların yanında 1×'te %39, 3× ve üstünde %91–100; dönüşte 1–3×'te %59–77; köşede 3–8×'te %54–65; sokakta çoğu bütçede Z'den kötü (−%239 ile +%21). V8 bu hücrelerde %96–100'dür: kapı (V8'in kazancının yarısı) bölümlerin ve bütçelerin bir kısmında tutar. Yön K82'dir (T3.4d).

### 3.3 Akış kapısı (T3.4d1, T3.4d2)

K82'nin ilk iki adımı, "3.2"nin kaydı, pikselleri ve temel modeli (sorgu ortancada 7,9 ms). Kapı (K70; K91 ile kalktı): bant 16, gecikme 2; V8'in en iyi Z'ye göre azalmasının %20'yi geçtiği her bölüm ve bütçede modelin politikası bu azalmanın en az yarısını verir. Bu hücreler sokakta 10, öbür bölümlerde 11'dir (43).

- **Politikalar** (`stream::Policy`). M<d>+8+Z0: modelin listesi, kalan bellek Z0'ın sırasıyla; M<d>+8+Z2: kalan bellek Z2'nin nesneleriyle; M<d>+8+Z2+Z0: önce Z2'nin, sonra kalanlar uzaklıkla. d = 2, 4 (kapının sorgu aralığı).
- **Ağırlıklar** (`--model-sets … --weight`, `infer::Weight`). Yüzün puanı s, kutusunun ekran payı b: alan Σ s·b (`--weighted`, "3.2"), olasılık (1 − Π(1 − s)) · en büyük b, tepe en büyük s · en büyük b.

| Politika | Eşik (nesne / kare) | Ağırlık | Sokak | Köşe | Binaların yanı | Dönüş | Toplam |
|---|---|---|---:|---:|---:|---:|---:|
| M2+8 | 0,05 (520) | alan | 0 | 4 | 9 | 4 | 17 |
| M2+8+Z0 | 0,05 | alan | 0 | 6 | 9 | 4 | 19 |
| M2+8+Z0 | 0,05 | tepe | 0 | 6 | 10 | 4 | 20 |
| M2+8+Z0 | 0,653 (150) | tepe | 0 | 5 | 10 | 10 | 25 |
| M2+8+Z2 | 0,923 (38) | tepe, alan, olasılık | 8 | 6 | 8 | 4 | 26 |
| M2+8+Z2 | 0,97 (25) | tepe | 9 | 6 | 8 | 4 | 27 |
| M2+8+Z2+Z0 | 0,8 (88) | tepe | 7 | 3 | 11 | 9 | 30 |
| M2+8+Z2+Z0 | 0,923 | tepe | 8 | 10 | 9 | 7 | 34 |
| M2+8+Z2+Z0 | 0,97 | tepe | 9 | 10 | 8 | 4 | 31 |

- **Okuma.** Ağırlığın biçimi az değiştirir (aynı eşikte ve doldurmada ±1 hücre). Kararı listenin boyu ve doldurma verir: eşik 0,05'te liste bütçeyi doldurur, Z'ye yer kalmaz; kısa liste ve Z2 sokağı taşır (Z2 sokakta en iyi Z'dir), Z0 büyük bütçelerde dönüşü (en iyi Z orada Z0'dır). İkisi sırayla en iyisidir: ilk basamağın eşiğinde 34 / 43.
- **Düşen hücreler** (M2+8+Z2+Z0, 0,923). En küçük bütçeler: sokakta 1× (−%40) ve 1,5× (%21), köşede 1× (%0). En büyükler: binaların yanında 24× ve 32× (%40, %48), dönüşte 12–32× (%27–46). Büyük bütçede en iyi Z'nin pop-in'i %0,004–0,16'ya iner; V8'in yarısı mutlak olarak çok küçüktür.
- **Kapı tutmaz.** Hiçbir biçim sokakta, köşede ve dönüşte bütün hücreleri tutmaz (binaların yanını M2+8+Z2+Z0 0,8'de tutar). Görevin durması işledi: S57.

### 3.4 Büyük şehir ve yol tahmini (T3.4d3, T3.4d4)

K83'ün ölçümü: "3.3"ün en iyi biçimi (tepe ağırlığı, ilk basamağın eşiği 0,923) 25.600 blokta ve tahmin edilen pozlarla. 25.600 blokun kaydı ve pikselleri T3.6'nınkilerdir (`akis-ve-pop-in.md` "4."). Kapı "3.3"tekidir; 25.600 blokta hücreler 44'tür (sokakta da 11).

- **Doğruluk taşınır** (`--record-arrays`, `--infer … --all`). 153.606 yüz; görüş başına 12.700 aday (6.400 blokta 3.077), ~59 görünen yüz. İlk basamağın eşiğinde ortalama %99,7, en kötü %5 %98,7; liste adayların %0,9'u, kare başına 71 nesne. İkincinin eşiğinde %99,8 / %99,3.
- **Süre taşınmaz.** GPU boşken geçiş ortancada 95,7 ms, %95 115,6, en uzun 130,2. Dikkat katman başına 29 ms, üç katmanda geçişin %91'i: aday 4,1 katına çıkınca dikkat 15 katına çıkar. Kapının süre koşulu (her 2–4 karede bir cevap, 33–67 ms) tutmaz; sorgu ancak 8 karede bir (133 ms) cevaba sığar.
- **Z1 ile doldurma** (T3.4d1'in "en iyi Z başka çıkarsa"sı; `stream::Policy`). Binaların yanında en iyi Z Z1'dir. M<d>+8+Z1+Z0 kalan belleği önce frustumun nesneleriyle (geçen karede gizlenenler dahil), sonra uzaklıkla doldurur. M8+8'li satırlar sorgunun 25.600 blokta yettiği aralıktır, kapının dışındadır.
- **Yol tahmini** (`--model-sets … --predict <d>`, `stream::predicted_cameras`). M<d>+8'de p pozunun görüşü d + 8 kare önce, s karesinde başlar. p, s − 1 ve s pozlarından sabit hızla (göz ve iki açı) tahmin edilir; bölümün ilk karesinden öncekiler ilk karedir (kamera orada durmuş). Yükleyici bilinen yolda koşar. Dosya tahminin d'sini yazar, benzetim yalnız o d'nin politikalarını koşar.

**Tahminin hatası** (iki şehirde aynı: yol ve hız aynı). Ortanca her bölümde 0'dır; sokakta ve binaların yanında bakış hatası yoktur.

| d (ufuk, kare) | Göz (birim): %95, en büyük | Köşede bakış (°): %95, en büyük | Dönüşte bakış (°): %95, en büyük |
|---|---:|---:|---:|
| 2 (10) | 0–2,25, 2,5 | 24, 30 | 42, 60 |
| 4 (12) | 0–2,75, 3 | 30, 36 | 54, 72 |
| 8 (16) | 0–3,75, 4 | 42, 48 | 78, 96 |

Göz hatası bölümün başındadır (kamera durmuş sayılır, kare başına 0,25 birim). Köşede bakış hatası dönüşün başında ve sonundadır (3°/kare), dönüşte bölümün başındadır (6°/kare). Akış yolunda hareket parça parça sabittir; hata yalnız değiştiği yerdedir.

**Kapının tuttuğu hücreler** (sokak, köşe, binaların yanı, dönüş; toplam):

| Politika | Pozlar | 6.400 blok | 25.600 blok |
|---|---|---|---|
| M2+8+Z2+Z0 | bilinen | 8, 10, 9, 7: 34 / 43 | 8, 8, 0, 1: 17 / 44 |
| M2+8+Z2+Z0 | tahmin | 8, 10, 9, 6: 33 | 8, 8, 0, 1: 17 |
| M4+8+Z2+Z0 | bilinen | 8, 10, 10, 4: 32 | 8, 8, 0, 1: 17 |
| M4+8+Z2+Z0 | tahmin | 8, 10, 10, 3: 31 | 8, 8, 0, 0: 16 |
| M8+8+Z2+Z0 | bilinen | 8, 9, 6, 1: 24 | 8, 9, 0, 0: 17 |
| M8+8+Z2+Z0 | tahmin | 8, 7, 7, 1: 23 | 8, 8, 0, 0: 16 |
| M2+8+Z1+Z0 | bilinen | 0, 0, 11, 4: 15 | 0, 2, 4, 1: 7 |
| M2+8+Z1+Z0 | tahmin | 0, 0, 11, 2: 13 | 0, 2, 4, 1: 7 |
| M4+8+Z1+Z0 | bilinen | 0, 0, 11, 4: 15 | 0, 0, 4, 1: 5 |

- **Tahmin kapıya az dokunur.** En çok bir hücre kaybettirir, dönüşte: bölümün başında dönüş ufuk kadar geç görülür. Daha düzensiz bir yolda tahminin değeri ölçülmedi.
- **25.600 blokta düşenler** (M2+8+Z2+Z0, bilinen pozlar). Sokakta 1–2× (−%688, −%376, −%122) ve köşede 1–2× (−%31, −%54, %49): "3.2"deki gibi listenin yanlış nesneleri küçük bütçeyi doldurur. Binaların yanında bütün bütçeler (−%451 ile %25): en iyi Z (çoğunda Z1) %0,001–0,11 pop-in verir. Dönüşte 1,5–32× (−%27 ile %33); yalnız 1× tutar (%66).
- **Sorgu aralığı 25.600 blokta az değiştirir:** M2, M4 ve M8+8+Z2+Z0 bilinen pozlarla 17 / 44.
- **Hiçbir doldurma her bölümde iyi değildir.** Z1'li doldurma binaların yanında 6.400 blokta bütün hücreleri, 25.600 blokta 4 / 11'i tutar; sokakta ve köşede Z2'li doldurmanın gerisindedir.
- **Kapı tutmaz** (K70): hücrelerde iki şehirde de, sürede 25.600 blokta. T3.4d bu kayıtla kapandı; akış kapısı için nesne düzeyinde ayrı bir model eğitilir (K84, T3.4f).

### 3.5 Yerel dikkat (T3.4h)

K90'ın yüz modeli: aday kendisine ve ekran kutusu kendisininkiyle iki eksende 10⁻⁴'ten çok örtüşen adaylara bakar (K88, K93). T3.4a'nın verisi, 30 tur, 4 kat, sahne grupları. Modeller git'in dışındaki `models/temel-yerel-32` (eğitim eşikleri, pencere için) ve `models/iki-yuzlu-yerel-32` (K79 eşikleri).

- **Eğitim.** `visibility.py --local --local-margin 1e-4 --folds 4 --groups`; iki yüzlüde `--two-sided --max-pairs 16000000` de. Temel 2.862 s, iki yüzlü 8.776 s (katlarla). Son kayıp 0,1047 ve 0,0725 (dikkatli: 0,1031 ve 0,0855). `--max-pairs` dolgulu çiftleri (görüş × aday²) bütçeyi aşan yığını parçalar, gradyanlar adımdan önce toplanır; kayıp bütün yığının ağırlığınadır (parçalı ve bütün yığının gradyan farkı 1,8·10⁻⁷). Gerekçesi: maskeli dikkat ve yanında koşan ikinci bir PyTorch işi GPU'yu 4,5 saat kilitledi (sürücü bağlam değiştirirken hata yazdı); eğitimin tek başına da taşıp taşmayacağı ayrılmadı.
- **Pay** (K93). İlk yerel modellerde (paysız) kenarı paylaşan yüzlerin tam değen kutuları yuvarlamayla komşu sayılıyor ya da sayılmıyordu. Kutular göreli 10⁻⁶ oynatılınca maskenin çiftlerinin %2'si çevrilir, puan 0,93'e dek değişir (%99'luk dilim 0,1–0,18). Payla çevrilen çiftler 390.152'den 278'e (iki yüzlü) ve 123.874'ten 26'ya (temel) iner; puan değişiminin %99'luk dilimi ~10⁻⁵'tir (dikkatli modellerde en çok 1,8·10⁻⁵), en büyüğü 0,17 ve 0,10.

**Doğruluk** (test, eşik K79'la; temelde karışık cisimler süzgecin tavanında, K80, iki model için de):

| Model | Basamak | Eşik | Şehir: ortalama / en kötü %5 | Karışık | Dikkatli model (şehir; karışık) |
|---|---|---:|---|---|---|
| İki yüzlü | %90 / %75 | 0,453 | %99,63 / %96,14 | %99,01 / %85,03 | %99,7 / %96,1; %99,3 / %88,3 |
| İki yüzlü | %95 / %85 | 0,0935 | %99,93 / %98,78 | %99,64 / %93,26 | %99,9 / %98,2; %99,7 / %95,0 |
| İki yüzlü | %99 / %95 | 0,0010 | %100,00 / %99,97 | %99,98 / %99,62 | %99,99 / %99,8; %99,95 / %98,9 |
| Temel, yalnız şehir | %90 / %75 | 0,933 | %96,67 / %76,79 | – | %95,54 / %74,38 (tutmaz) |
| Temel, yalnız şehir | %95 / %85 | 0,753 | %98,55 / %85,89 | – | %98,08 / %85,73 |
| Temel, yalnız şehir | %99 / %95 | 0,204 | %99,69 / %95,08 | – | %99,82 / %97,57 |

- Üçüncü basamağın listesi iki yüzlüde adayların %30 ve %52'sidir (dikkatli %25 ve %44). Temelin satırları türe göre seçilen eşiklerdir; iki türü birlikte isteyen K79'la temel modelin eşiği yoktur.
- **Büyük şehirlere taşınma.** İki yüzlü model K79 eşikleriyle akış şehirlerinde üç basamağı tutar: 6.400 blokta %99,57 / %93,37, %99,99 / %99,96, %100 / %100 (liste %1,5, %4,8, %29); 25.600 blokta %99,59 / %95,03, %99,99 / %99,88, %100 / %100 (%1,2, %9,9, %66). Dikkatli iki yüzlü 6.400 blokta %89,1 / %55,1, %95,7 / %75,9, %99,6 / %95,1'di ("3.2").
- Temel modelin eğitim eşiği (0,917) taşınmaz: 6.400 blokta %86,40 / %39,46, 25.600 blokta %83,61 / %39,53. Sıralaması iyidir: eşik 0,1'de %99,92 / %99,77 (liste %4,5) ve %99,88 / %98,73 (%3,2); 0,05'te %99,94 / %99,79 ve %99,94 / %99,67. Dikkatli temel 0,923'te %99,3 / %91,7 ve %99,7 / %98,7'ydi. Eşiğin büyük şehre ölçeği T3.4j'nin işidir.
- **Eşlik** (`--infer`, 1.200 test görüşü). Aday kümeleri iki modelde de her görüşte PyTorch'unkidir. Temelde hiçbir basamakta farklı listelenen yüz yoktur, puan farkı en çok 6,2·10⁻⁴. İki yüzlüde ikinci basamakta şehirde bir yüz iki yanda farklıdır (eşiğe 10⁻³'ten yakın), puan farkı en çok 1,1·10⁻² (dikkatlide 2,8·10⁻⁴). Kaynağı payın sınırında kalan birkaç çiftin kararıdır: PyTorch kutuyu f64'te hesaplayıp f32'ye çevirir, WGSL f32'de hesaplar.

**Süre** (GPU boşken; görüş başına 5 sorgunun ortancası, ms; satırlar T3.4h3'ün çekirdek adımlarıdır, ağırlıktan bağımsızdır):

| Model, şehir | Dört satır | 16 satır | Devrik ağırlık | Taban sıralaması | Paylı model, son derleme | Dikkatli model |
|---|---:|---:|---:|---:|---:|---:|
| Temel, 6.400 | 3,31 | 2,81 | 2,65 | 2,58 | 2,54 | 6,89 (eski 7,7) |
| Temel, 25.600 | 14,88 | 12,09 | 11,59 | 10,80 | 10,86 | 89,93 (eski 95,7) |
| İki yüzlü, 6.400 | 11,06 | – | 8,88 | 8,49 | 8,46 | 49,30 |
| İki yüzlü, 25.600 | 59,98 | – | 48,60 | 42,85 | 42,09 | – |

- **Süre koşulu tutar** (K92): 25.600 blokta temel model 10,86 ms ≤ 48; 6.400'den büyüme 4,0 kat < 12. Test görüşlerinde sorgu ortancada 0,79–0,85 ms (dikkatli 0,36–0,46): az adayda gönderimlerin bekleme bedeli baskındır.
- **Çekirdek adımları.** Satırlar 16 adaylık bloklardadır, ağırlıklar yüklenirken devrik kopyalanır (komşu iş parçacıkları komşu ağırlıkları okur); her satırın toplamı aynı sıradadır, eşlik satırları adım adım değişmedi. Yerel dikkatin sırası 1.024 adaya dek her anahtarın öncekileri saymasıyla, ötesinde kararlı taban sıralamasıyla (dört geçişte beşer bit) kurulur; ikisi aynı sırayı verir. Taban sıralamasının gönderimleri boşken de bekleme bedeli öder: sayma küçük sahnede ~0,04 ms kazandırır, 3–4 bin adayda 0,11 ms kaybettirir.
- **Bellek.** Dikkatin parça tamponu aday başına 2.560 bayttır ve aygıtın bağlama sınırının aldığı aday sayısıyla kurulur (RTX 3060'ta 838.860; `--infer` de kartın sınırını ister); fazlasını isteyen sorgu reddedilir, satır ve `--infer` söyler. 25.600 blokta (153.606 yüz) 393 MB.
- **Gönderim sınırı** (T3.4n). Bir gönderim boyut başına en çok 65.535 iş grubu alır; wgpu sınırı aşan dolaylı gönderimi hata vermeden atlar. Hiçbir gönderim aday başına iş grubu değildir; en küçük blok 16 adaydır, sorgu en çok 1.048.560 aday alır, fazlası reddedilir. Yüz başına gönderim (öznitelikler) 4.194.240 yüze dek sığar; ötesi sınanmadı.
- **Pencere** (`yapay-zeka-gorusu.md` "9.3"). 6.400 blokta gezinirken kare temel modelle 2,9 ms, iki yüzlüyle 8,3 ms (%99: 4,9 ve 15,3; dikkatli modellerde 19,3 ve 127,6).

## 4. Açık noktalar

- **Akış kapısı** (T3.4d; K82, K83): ön ölçüm "3.2"de, dört adım "3.3" ve "3.4"te. En iyi biçim 6.400 blokta kapının 43 hücresinin 34'ünü (tahminle 33), 25.600 blokta 44'ün 17'sini tutar; 25.600 blokta sorgu (96 ms) 2–4 kareye sığmaz. T3.4d bu kayıtla kapandı (`arsiv/gorevler/T3.4d.md`); yön K84: nesne düzeyinde akış modeli (T3.4f). Büyük şehirle eğitilen nesne modeli kapıyı 6.400 blokta tutar (43 / 43), 25.600 blokta tutmaz (36 / 44; `akis-modeli.md` "14."). K91 ile akış kapısı ve akış modeli kalktı; yüz modelinin kabulü doğruluktur, oturumlu eğitimi T3.4j'dir (K87).
- **İki yüzlü adayların bedeli.** Karışık cisimlerin yarığını çözer (K80), şehirde adayları 2,5–3 katına çıkarır; büyük şehirde ilk basamağın eşiği taşınmaz ("3.2").
- **Dikkatin süresi.** Bütün adaylara bakan dikkat aday sayısının karesiyle büyür (25.600 blokta 96 ms). Yerel dikkatle (K88, K90) temel model 25.600 blokta 10,86 ms, iki yüzlü 42,09 ms ("3.5"); hızlandırma yolları `docs/fikirler.md`'dedir.
- **Yerel dikkatin eşliği** ("3.5"). İki yüzlü paylı modelde bir yüz iki yanda farklı listelenir: payın sınırındaki birkaç çiftin kararı PyTorch'un f64'ten çevrilen ve WGSL'in f32 kutularında ayrılır. T3.4j2'de kutular iki yanda bit bit aynı hesaplanır oldu (`oturumlu-egitim.md` "8."); oturum modelleri onunla eğitilir (K95).
- **Kaydın boyu.** Metin kayıtlar dizilerin ~18 katıdır; eğitim dizileri okur.
- **Gözün yakını.** Göz yüzeyin önünde durunca kare tek yüzle dolabilir; payı ölçülmedi.
