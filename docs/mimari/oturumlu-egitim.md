# Yüz modelinin oturumlu eğitimi (T3.4j)

Tür S (T3.4j; K87, K91, K95–K100). Yüz modeli oturumdan oturuma silinmeden eğitilir; her oturumun verisi yenidir. Düzen, kabul ve bölünme `arsiv/gorevler/T3.4j.md`'de ve `docs/kurallar.md` "6."dadır; burada tasarım ve ölçümler durur; oturumların zinciri `oturum-zinciri.md`'dedir. Bugün "1."–"6." (T3.4j1: veri ve süre tahmini) ve "7."–"9." (T3.4j2: süzgeç, kutuların eşliği, eğitim aracı) uygulandı; oturumlar eğitilip ölçüldü (T3.4j3 ve sonrası).

## 1. Kümeler, hücreler, tohumlar

Kod `rust/tetra-viewer/src/dataset.rs` (`Cell`, `Set`, `SessionPlan`).

- **Hücre** bir tür ve boydur; adı sahnelerinin adının başıdır, puanlar onunla ayrılır: `city<kutu>` (ayrık, zeminli şehir), `clutter` (32 küçük cisimli karışık sahne), `clutter<cisim>` (başka sayı).
- **Kümeler** (K87). Zarf w = 0,01.

| Küme | Hücreler | Hücre başına sahne | Poz | Diziler |
|---|---|---|---:|---|
| Oturum k (1–899) | `city100`, `city300`, `city500`, `city1600`, `clutter` | şehir 8, karışık 32; son çeyrek taze | 600 | `train`, `fresh` |
| Test (sabit) | aynı beş hücre | 2 | 300 | `test` |
| Puanlama (sabit) | `city6400`, `city25600`, `clutter200` | şehir 1, karışık 2 | 300 | `score` |

- Oturumun 64 sahnesinin 48'i eğitir (28.800 görüş), 16'sı tazedir (9.600): eşik onlarda seçilir. Test 10 sahne, 3.000 görüştür.
- Karışık sahnenin küçük cisimlerinin dörtte biri içbükeydir: 32'de 8, 200'de 50 ("3."). `clutter200` ≈ 9 bin üçgendir (K60).
- **Tohum** = küme × 1.000.000 + hücre × 100 + sıra. Küme oturumun numarasıdır; test 900, puanlama 901. Hücrenin sayısı `Cell::code`'dur: 1–8 (100, 300, 500, 1.600 blok, karışık, 6.400, 25.600 blok, 200 cisim). Örnek: `city1600-1000401`, `clutter-900000502`.
- Hiçbir küme, hücre ya da sahne tohum paylaşmaz. Gerekçe: üretici kutuları tohumdan parsel sırasıyla çeker, aynı tohumlu iki boy aynı kutu dizisiyle başlar (`akis-modeli.md` "12."). T3.4a'nın tohumları (1–32, 101–108, 1001, 1002, 1101, 1102) da kullanılmaz: bugünkü modeller onlarla eğitildi.

## 2. Pozlar

Kod `rust/tetra-viewer/src/labels.rs` (`mix_poses`, `flight_poses`, `far_poses`; `street_poses` ve `roam_poses` eskidir). Hepsi sahnenin tohumundandır; pozlar birbirinden bağımsızdır, dizi yoktur (K99).

| Tür | Şehirde pay | Karışıkta | Göz | Bakış |
|---|---:|---:|---|---|
| Sokak (`ahead`, `side`, `around`) | %40 | – | `akis-modeli.md` "12." | ileri, yana, her yöne |
| Alçak uçuş (`flight`) | %30 | – | şehrin parsellerinin üstünde düzgün; nesnelerin durduğu düzlemden 26–40 birim yukarıda | her yöne, eğim −50° ile −5° |
| Uzaktan (`far`) | %15 | %15 | küpün içinde, sahnenin kutusunun dışında | kutunun orta yarısındaki bir noktaya |
| Gezinti ve rastgele (`roam`, `random`) | %15 | %85 | `model.md` "1." | aynı |

- **Alçak uçuş.** En yüksek kutu 25 birimdir; göz her çatının üstündedir.
- **Uzaktan.** Göz, yüzlerinden 0,02 içeri çekilmiş küpte düzgündür; kutunun her yanda en büyük kenarının 0,2'si kadar büyütülmüşünün içine düşen atılır. Şehirde nesnelerin durduğu düzlemin altına da inmez. Sahne küpün yarısını kaplar (K57): en uzak göz küpün yüzündedir, sahnenin ortasından kabaca bir buçuk sahne boyu.
- **Yerleştirme.** Kayıt bir gözü öncekinden adımla yürütür ve yüzeyin önünde durdurur. Uçuşun ve uzaktan bakışın her pozu, sokağın ve gezintinin ilk pozu yerine doğrudan konur: yapılışlarıyla cisimlerin dışındadırlar (çatıların üstü, kutunun dışı, kavşak). Konan göz bir cismin içindeyse ret sayılır (`inside_an_object`).
- **Dizilerde** pozun türü `view_kind`'dadır ("4.").

## 3. İçbükey cisimler

Kod `rust/tetra/src/scenes/concave.rs`, `clutter.rs` (`clutter_scene_with`, `concave_bodies`); çekirdektedir (K6).

- **Şekiller** sırayla: L (`ell`, 20 üçgen), U (`gutter`, 28), üç basamaklı merdiven (`stairs`, 28), delikli çerçeve (`frame`, 32), on kenarlı halka (`ring`, 80). Kapalı, dışa dönük, kendini kesmez; çerçeve ve halkanın içinden delik geçer. Boyları öbür küçük cisimlerinkidir (ölçek s'de yarıçapı s olan top kadar).
- **Hangi cisimler.** İçbükeyler küçük cisimlerin sırasına ve yerini aldıkları dört şekle eşit dağılır: 32'de 8 için 0, 5, 10, 15, 16, 21, 26, 31 (her şekilden ikisi gider). Öbür cisimlerin adları değişmez.
- **Aynılık** (K4, K10). İçbükeysiz sahne bugünkü sahnedir, bit bit: `clutter_scene` aynı kodu sıfır içbükeyle çağırır. İçbükeyli sahne aynı tohumun başka bir sahnesidir.
- **Çekirdek kabul eder.** 32 cisimli, 8 içbükeyli üç sahne w = 0,01'de yerleşir: ağ dışı nesne yok, genel denetim (L2) temiz, ağ özeti başka iş parçacığında aynı (`rust/tetra/tests/clutter.rs`).

## 4. Kayıt ve diziler

- **Kayıt sürüm 3'tür** (`etiket-kaydi.md` "2."): `object` satırı nesnenin temsilinin açık olup olmadığını söyler (çekirdeğin `Surface::is_open`'ı), `scene` satırı içbükey cisim sayısını (`c8`). Okuyucu sürüm 2'yi de okur.
- **Yeni diziler** (`model.md` "1.1"): `face_open` (yüzün nesnesi açık mı) ve `view_kind` (pozun türü). Öbür diziler değişmedi.
- **Açıklık neden.** Göz cisimlerin dışındayken kapalı bir yüzeyin arka yüzü görünmez; arkasından görünen her yüz açık bir nesnenindir (yarıklı kabuk). Aday süzgeci buna dayanır (K96; T3.4j2).

## 5. Küçük deneme (T3.4j1)

Ölçüm makinesi (K3), release, 10 işçi. Oturum 1'in beş hücresinden ikişer sahne, 120'şer poz (1.200 görüş); karışık sahnede ayrıca 8'er sahne, içbükeyli ve içbükeysiz (960'ar görüş).

- **Sağlık.** Başarısız görüş, reddedilen nesne ya da adım, çözülemeyen hücreli kare yok. Cismin içine adım karışıkta sahne başına 2–5 (gezinti, eskisi gibi).
- **Aynılık** (K4). `tests/dataset.rs`'in küçük oturumu 1 ve 3 işçide bayt bayt aynı kayıt ve dizi verir. Denemenin `city100`, `city300` ve `clutter` kayıtları (altı sahne) 1 ve 10 işçide bayt bayt aynıdır.
- **Eski veri değişmedi** (K10). T3.4a'nın planı yeniden üretildi (44 sahne, 98 s): 14 dosyanın hepsi eskisiyle bayt bayt aynıdır; dizinin karması iki yeni diziyle değişir (`model.md` "1.1").

**Adaylar ve görüşün süresi** (görüş başına ortalama; süre tet kamerasının sorgusu, ortanca / en uzun):

| Hücre | Aday: önde | açıklıkla | iki yüzlü | En çok (açıklıkla) | Uzaktan bakışta | Görünen yüz | Sorgu ms: sokak | uçuş | uzaktan |
|---|---:|---:|---:|---:|---:|---:|---|---|---|
| `city100` | 102 | 102 | 244 | 303 | 271 | 61 | 2,5 / 6 | 3,3 / 17 | 22 / 41 |
| `city300` | 284 | 284 | 641 | 903 | 841 | 164 | 1,7 / 10 | 13 / 48 | 90 / 148 |
| `city500` | 495 | 495 | 1.137 | 1.503 | 1.395 | 271 | 5,3 / 16 | 18 / 73 | 176 / 272 |
| `city1600` | 1.445 | 1.445 | 3.349 | 4.803 | 4.336 | 676 | 13 / 36 | 48 / 298 | 681 / 1.348 |
| `clutter` (8 sahne) | 283 | 504 | 632 | 1.568 | 1.330 | 114 | – | – | 40 / 74 |

- **Açıklıkla sınırlanan süzgeç görünür yüz düşürmez:** 3.120 görüşün hiçbirinde, hiçbir hücrede (düşen yüz 0, alan 0). Öndeki yüz süzgeci karışıkta görünen alanın %0,3–0,5'ini düşürür (rastgele pozlarda %0,7–1,1). Eğitimsiz tavan sınamasının ön ölçümüdür; sınamanın kendisi ilk oturumun verisindedir (T3.4j2).
- **Şehirde** açık nesne yoktur: adaylar öndeki yüzlere iner (iki yüzlünün %42–44'ü). **Karışıkta** cisimlerin çoğu yarıklı kabuktur: adaylar iki yüzlünün %80'idir.
- **Komşu çiftler** (yerel dikkatin gerçekten baktığı çiftler; K93) bütün çiftlerin şehirde %0,5–15'i, oturumun toplamında %2,5'idir.
- **İçbükey cisimlerin payı.** Karışıkta görüş başına aday çifti içbükeyliyle 4,66·10⁵, içbükeysizle 4,86·10⁵'tir (−%4): içbükeyli sahnenin üçgeni azdır (1.415 ve 1.499). Oturumun eğitim süresine payı −%1'dir (hesap); hedef en çok +%2'ydi. İçbükey sayısı 8 kalır (K97).

**Veri toplamanın süresi** (hesap; denemenin sahne başına sürelerinden, 10 işçi):

| Küme | Sahne × poz | Hesap | Ölçülen | Dizinin karması |
|---|---|---:|---:|---|
| Oturum 1 (64 sahne) | 64 × 600 | ~22 dk | 24,8 dk | `train` `1dd256791b2cffc8`, `fresh` `17508a6cdcc46c27` |
| Oturum 2 (64 sahne) | 64 × 600 | ~22 dk | 25,2 dk | `train` `e79f940f72ecb93d`, `fresh` `65358184a0e419f9` |
| Oturum 3 (64 sahne) | 64 × 600 | ~22 dk | 25,3 dk | `train` `4e9ad6830d0cca2a`, `fresh` `fbb19444ef784646` |
| Test | 10 × 300 | ~2,5 dk | 2,5 dk | `4870dea43e0f72d9` |
| Puanlama | 4 × 300 | – | 7,1 dk | `6d520031e5b7e56b` |

- Oturumun koşusu sırasında derleme ve ölçüm de koştu; sahne başına süreler hesaptakilerdir (`city1600` ~90 s). 78 sahnenin hiçbirinde başarısız görüş, reddedilen nesne ya da çözülemeyen hücre yok. Oturum 3'ün 64 sahnesinde de yok.
- Puanlamada `city25600` 11 s'de yüklenir, 300 sokak görüşü 342 s sürer (ortanca 0,4 s, en uzun 5,1 s); `city6400` 2 s ve 27 s.

- Sürenin %40'ı `city1600`'ün uzaktan bakışlarıdır (görüş başına ~0,7 s). Kayıtlar oturum başına ~3 GB metindir; diziler onlardan yazılır.

## 6. Süre tahmini (K97)

- **Biçim.** Turun süresi = a · dolgulu çift + b · görüş. Dolgulu çift, yığının görüş sayısı × en büyük aday sayısının karesidir (`--max-pairs`'in saydığı).
- **Katsayılar** (ölçüm; T3.4h'nin eğitimleri, T3.4a'nın dizileri, `train_model`'in yığınlarıyla sayıldı): a = 4,51 ns, b = 0,44 ms.

| Eğitim | Görüş | Dolgulu çift / tur | Ölçülen s (30 tur) | Tahmin s | Hata |
|---|---:|---:|---:|---:|---:|
| Temel yerel | 11.866 | 4,25·10⁹ | 730 | 730 | uydurulan |
| İki yüzlü yerel | 11.866 | 1,42·10¹⁰ | 2.074 | 2.074 | uydurulan |
| Temelin dört katı | 4 × ~8.900 | 2,9–3,3·10⁹ | 2.087 | 2.185 | +%4,7 |
| İki yüzlünün dört katı | 4 × ~8.900 | 1,02–1,10·10¹⁰ | 6.212 | 6.222 | +%0,2 |

- **Dolgu pahalıdır.** T3.4h'nin temel eğitiminde dolgulu çift, görüşlerin kendi çiftlerinin (aday²) 6 katıydı: yığınlar karışıktı. Aday sayısına göre kurulan yığınlarda (`--bucket`) dolgu %0,5'tir (ölçüm, 1.600 bloklu şehirli diziler).
- **İlk oturumun tahmini** (hesap; denemenin hücre ve poz türü başına çiftleri K87'nin planına ölçeklendi, yığınlar aday sayısına göre):

| | Çift / tur | Tur s | 30 tur | 10 tur |
|---|---:|---:|---:|---:|
| Eklemesiz (içbükeysiz), açıklıkla | 2,37·10¹⁰ | 119 | 59,7 dk | 19,9 dk |
| Eklemeli, açıklıkla | 2,34·10¹⁰ | 118 | 59,0 dk | 19,7 dk |
| İki yüzlü süzgeç kalırsa | 9,0·10¹⁰ | ~420 | ~3,5 saat | ~70 dk |

- **Bütçe** (ilk oturum): 1,10 × 59,7 = 65,7 dk. Eklemeli tahmin 59,0 dk'dır; zor örneklerin puanlama geçişi WGSL'de 1,8 dk sürdü (28.800 görüş, 106 s; ölçüm): toplam 60,3 dk, bütçenin içinde.
- **Tahmin gerçek veride tutar.** Oturum 1'in verisiyle tek tur (zor örneklerle; 2,36·10¹⁰ dolgulu çift, 25.168 görüş): öngörü 117 s, ölçülen 117 s. Eğitimin dışında kalanlar (öznitelikler 34 s, üç bölünmenin puanlanması ve eşik) ~2,5 dk'dır.
- **İlk oturumun ölçülen süresi.** 30 tur 3.490 s (58,2 dk): aracın öngörüsü 3.519 s (hata −%0,8), bütçe 3.834 s; uyarı yok. Puanlayanın geçişiyle (106 s) 59,9 dk, bütçe 65,7 dk. Tur 113–120 s, ortalaması 116,3 s; 4.–6. turlarda (119–120 s) aynı makinede derleme koştu. Eğitimin dışındaki işlerle (öznitelikler, puanlama, eşik, dışa yazım; 2,5 dk) duvar saati 60,7 dk.
- **Sonraki oturumun katsayıları** bu ölçümle 0,992 katıdır: a = 4,48 ns, b = 0,43 ms (`--time-pair`, `--time-view`).
- **İkinci oturumun tahmini** (veri toplandıktan sonra, puanlayanın dökümünden sayıldı; 10 tur). Turda 2,339·10¹⁰ dolgulu çift, zor örneklerle 27.278 görüş (boş olmayan 28.469'un): 1.165 s (19,4 dk). Eklemesiz 1.184 s; bütçe 1.302 s (21,7 dk). Puanlayanın geçişi 87 s sürdü: `--budget 1215`.
- **Üçüncü oturumun tahmini** (aynı yolla; katsayılar oturum 2'nin ölçümüyle 0,986 katı: 4,42 ns, 0,424 ms). Turda 2,339·10¹⁰ dolgulu çift, zor örneklerle 28.010 görüş (boş olmayan 28.482'nin): 1.153 s. Eklemesiz 1.168 s; bütçe 1.285 s. Puanlayan (`yuz-o2`) 85 s: `--budget 1199`. Puanlayan oturumun görüşlerini öncekinden kolay bulur (zorluğun ortalaması karışıkta 0,035'ten 0,012'ye), zor örneklerin ağırlığı azalır.
- Çiftlerin %44'ü `city1600`'ün uzaktan bakışlarıdır (eğitim görüşlerinin %1,9'u; görüş başına 1,9·10⁷ çift).
- **Yalnız komşu çiftlerde dikkat** çiftleri %2,5'e indirir. Çift başına işi daha pahalıdır (toplama ve dağıtma); kazancı kısa bir koşuyla ölçülür, sonra karar verilir (T3.4j2). İki yüzlü süzgeç kalırsa zorunludur: uzaktan bakış 8.931 adaydır, dolgulu dikkatte ~8·10⁷ çift.

## 7. Aday süzgeci ve tavan sınaması (T3.4j2)

- **Süzgeç** (K96). Aday, frustuma değen ve göze dönük yüzdür; göze dönük olmayan yüz yalnız nesnesi açıksa adaydır (`face_open`). Eğitim aracında `--open`, dışa yazımda `candidates.txt` = `open`; WGSL yüzün açıklığını sahnenin yüz satırından okur. Pencere açıklığı çekirdekten alır (`infer::scene_faces_of`).
- **Tavan sınaması tutar.** İlk oturumun verisinde ve sabit testte (41.400 görüş, 8.503.080 görünen yüz) açıklıkla sınırlanan süzgeç hiçbir görünür yüzü düşürmez; iki yüzlü süzgeçle aynıdır. Öndeki yüz süzgeci eğitimde 102.226 yüz düşürür. Süzgeç benimsendi (K96; K80 kısmen değişti).

| Hücre (eğitim) | Aday: önde | açıklıkla | iki yüzlü |
|---|---:|---:|---:|
| `city100` | 100 | 100 | 235 |
| `city300` | 293 | 293 | 676 |
| `city500` | 464 | 464 | 1.068 |
| `city1600` | 1.408 | 1.408 | 3.225 |
| `clutter` | 274 | 483 | 612 |

## 8. Ekran kutularının eşliği (K95)

Yerel dikkatin komşuluğu kutuların 10⁻⁴'lük payına bakar (K93); kutunun son biti iki yanda ayrılırsa sınırdaki çift bir yanda komşu, öbüründe değildir.

- **Aynı f32 işlemleri yetmedi.** Eğitim aracı öznitelikleri WGSL'in işlemleriyle, f32'de hesaplayınca aday kümeleri aynı kaldı, puan farkı küçüldü; ama kutuların %93'ünün bitleri farklıydı. İki neden ölçüldü:
  - Gölgelendirici derleyicisi çarpıp toplamayı kaynaştırır: iç çarpım `fma(a.z, b.z, fma(a.x, b.x, a.y · b.y))` olarak çıkar (üç öznitelikte %100 bit eşleşmesi).
  - Ekran kartının bölmesi IEEE bölmesi gibi yuvarlanmaz: köşelerin dörtte birinde son bit farklıdır; ters alıp çarpmak da tutmaz (%11 fark).
- **Çözüm.** Kutunun hesabı iki yanda her yerde aynı yuvarlanan işlemlerle yazıldı: kaynaşık çarp-toplalar açıkça (`fma`), bölme yerine ters alma (`recip`: sayının kesri [0,5; 1)'e çekilir, 2,8125 − 1,875 · f ile başlanır, üç Newton adımı; hepsi `fma`). Eğitim aracı `fma`'yı f64'te çarpıp toplayarak taklit eder (f32 çarpımı f64'te tamdır).
- **Sonuç** (`--infer`, ölçüm makinesi, Vulkan). Kutuların bitleri iki yanda aynıdır: T3.4a'nın testinde 148.510 adayın, denemenin taze sahnelerinde 333.778 adayın hiçbirinde fark yok; aday kümeleri her görüşte aynı. Puan farkı en çok 7·10⁻⁶ (eski temel yerel model; önce 6,2·10⁻⁴), yeni öznitelikle eğitilen deneme modelinde 7,5·10⁻⁷.
- **Kalan.** Eşik, seçildiği sahnelerde bir adayın puanına oturur (basamağı tutan en büyük değer): o sahnelerde bir yüz iki yanda ayrı listelenebilir. Eşlik sabit testte aranır; oradaki risk puanı eşiğe ~10⁻⁶'dan yakın bir adaydır.
- Rapor, bitleri farklı kutuları sayar ("boxes on the screen whose bits differ").

## 9. Eğitim aracı (T3.4j2)

`tools/train/visibility.py --session`: veri `<oturum>/train` ve `fresh`, test `--test <dizin>`. Yığınlar aday sayısına göre kurulur, çift bütçesi 16 milyondur; puanlama da çift bütçeli parçalarla koşar.

- **Devam** (`--resume <model.pt>`). Mimari ağırlıklardan okunur; öznitelik ölçekleri değişmez. Öğrenme hızının tepesi sıfırdan 10⁻³, devamda 3·10⁻⁴ (tek döngü).
- **Eşik** taze sahnelerde, sahne gruplarıyla (K79); satırlar eğitim, taze ve test için yazılır.
- **Zor örnekler** (`--hard <döküm> --hard-threshold <eşik>`; K96). Puanlayanın listeleri `tetra-viewer --infer <eğitim dizileri> <puanlayan> --all --dump <dizin>` ile yazılır.
  - Zorluk: puanlayanın eşiğindeki listesinin dışında kalan görünen alanın payı. Görüşün ağırlığı 1 + 3 · zorluk^0,5 (en çok 4).
  - Hücre içinde ağırlıklar, hücrenin turdaki çiftleri (aday² × kopya) değişmeyecek biçimde ölçeklenir; görüş turda kopya sayısı kadar, kesri olasılıkla çıkar.
  - Puanlayanın listelediği gizli adayın kayıptaki ağırlığı 3'tür (öbür gizliler 1).
  - Üç sayı (0,5; 4; 3) seçimdir; küçük planla denenmedi.
- **Plan.** Dışa yazım eğitimin sahnelerini `plan.txt`'ye yazar (eğitim, taze, test; devamda önceki oturumlarınkiler de). Pencere sahnenin eğitimdeki yerini ondan okur; Sahne paneli içbükeyli sahneyi kurar (`yapay-zeka-gorusu.md` "7.").
- **Bellek.** Büyük görüş PyTorch'un önbelleğinde kendi boyunda bloklar bırakır, daha büyüğünün blokları onlara sığmaz: önbellek kartın belleğini aşar (en büyük hücrede kullanılan 2,6 GB, tutulan 13,6 GB). Windows hata vermez, kartın belleğini sisteme taşırır: tur dört katına uzar (`city1600` 305 s). Çare: yığının parçaları büyükten küçüğe koşar ve önbellek kartın %60'ını aşınca geri verilir (`release`); aynı tur 68 s, tutulan en çok 8,7 GB, çift başına 4,55 ns.
- **Süre** (`--budget <s>`; K97). Eğitimden önce turun dolgulu çiftleri sayılır ve süre öngörülür; bütçe aşılır ya da aşılacağı görülürse uyarı yazılır (günlük, `report.json`), eğitim sürer. Denemede (597 görüş, 2 tur) öngörü 6,5 s, ölçülen 6,6 s.
- **Yalnız komşu çiftlerde dikkat yazılmadı.** Ölçüm (ileri ve geri geçiş, aynı ağırlıklar; iki yolun çıktısı 6·10⁻⁷ içinde aynı):

| Görüşler | Aday | Dolgulu çift | Komşu çift | Dolgulu ms | Komşu çiftli ms |
|---|---:|---:|---:|---:|---:|
| `city1600` uzaktan, 1 görüş | 4.803 | 2,3·10⁷ | 1,6·10⁵ | 99 | 65 |
| `city1600` uçuş, 4 görüş | 2.940 | 4,1·10⁷ | 5,9·10⁵ | 172 | 99 |
| `city1600` sokak, 8 görüş | 1.546 | 2,1·10⁷ | 6,3·10⁵ | 91 | 94 |
| `clutter` gezinti, 16 görüş | 712 | 1,1·10⁷ | 4,4·10⁵ | 53 | 71 |
| `city100` sokak, 16 görüş | 117 | 3,1·10⁵ | 3,0·10⁴ | 9 | 20 |

  - Kenar başına iş (toplama, dağıtma) dolgulu dikkatin çift başına işinden pahalıdır: kazanç yalnız en büyük görüşlerde 1,5–1,7 kat, küçüklerde kayıp. Karma bir yol turu en çok ~%17 kısaltırdı (hesap); yazılmadı.

## 10. Komutlar ve sınama

- **Veri** git'in dışındaki `data/`'dadır: `data/fixed` (test ve puanlama), `data/session-<k>`.
- `tetra-viewer --infer <diziler> <dışa yazım> --all --dump <dizin>`: her görüşün adayları ve puanları (WGSL); `--dump-features` öznitelikleri de yazar.
- **İlk oturum** (kök dizinden; önce puanlayan, sonra eğitim):
  - `tetra-viewer --infer data/session-1/train models/iki-yuzlu-yerel-32 --all --runs 1 --dump data/scores/o1-scorer-train`
  - `python -I -X utf8 -u -B tools/train/visibility.py data/session-1 models/yuz-o1 --session --test data/fixed/test --open --local --local-margin 1e-4 --epochs 30 --hard data/scores/o1-scorer-train --hard-threshold 0.45293618738651276 --budget 3834 --export models/yuz-o1` (bütçe 3.940 s, puanlayanın 106 s'si düşülür)
  - Sonra eşlik (`--infer data/fixed/test models/yuz-o1`), dökümler (`--all --dump`, test ve puanlama) ve `tools/train/compare.py`.
- **İkinci oturum** (devam; veri, puanlayan `yuz-o1`, eğitim):
  - `tetra-viewer --export-session data/session-2 2`
  - `tetra-viewer --infer data/session-2/train models/yuz-o1 --all --runs 1 --dump data/scores/o2-scorer-train`
  - `python -I -X utf8 -u -B tools/train/visibility.py data/session-2 models/yuz-o2 --session --test data/fixed/test --open --local --local-margin 1e-4 --epochs 10 --resume models/yuz-o1/model.pt --hard data/scores/o2-scorer-train --hard-threshold 0.5827083280310035 --time-pair 4.48e-9 --time-view 4.3e-4 --budget 1215 --export models/yuz-o2`
  - Sonra eşlik, dökümler (`data/scores/o2-yuz-o2-test`, `-score`) ve `compare.py`: `--previous data/scores/o1-yuz-o1-test data/scores/o1-yuz-o1-score --threshold 0.5827083280310035`.
- `tetra-viewer --export-session <dizin> <k>|test|score [--cells …] [--scenes n] [--poses n] [--concave n] [--view-threads n]`: kayıtlar `<dizin>/records/`'ta, diziler `<dizin>/train` ve `fresh`'te (oturum), `test`'te ya da `score`'da. Sonunda hücre ve poz türü başına sorgu süreleri yazılır.
- **Sınama.** `cargo test --release -p tetra-viewer --test dataset`: kümeler tohum paylaşmaz; küçük oturum (16 kutuluk şehir, 8 cisimli, 2 içbükeyli karışık sahne) 1 ve 3 işçide aynıdır ve K87'nin karışımını verir; gözler cisimlerin dışında, uzak gözler kutunun dışında ve küpün içinde, uçuş çatıların üstündedir; `face_open` çekirdeğin sözüdür ve sürüm 2 kaydının yedeğiyle aynıdır. Çekirdekte `cargo test -p tetra --lib scenes::` ve `--release --test clutter`.

## 11. Oturumların karşılaştırması (K98)

- **Aynı uzunlukta liste.** Önceki model kendi ilk basamak eşiğindedir; yeni modelin eşiği, test ve puanlama görüşlerinin toplamında listesi (listelenen yüz sayısı) öncekininkinden uzun olmayan en düşük değerdir. Tek eşik, bütün hücrelerde.
- **Kural.** Bu listelerle hücrelerin en kötü %5'lerinin en küçüğü en az 2 puan artar, hiçbir hücre 1 puandan çok düşmez.
- **Neden.** Eşik basamağı tutan en büyük değerdir (K79): en zayıf hücreyi her modelde sınıra yakın bırakır. Bugünkü iki yüzlü yerel modelde karışıkta kat dışı %83,5, test %85,0'dır; iyi model kendi eşiğinde yalnız daha kısa listeli görünür.
- Ölçü WGSL çıkarımının puanlarıyla alınır (`--infer --all --dump`); eşit uzunluktaki eşiği bulan ve kuralı okuyan betik `tools/train/compare.py`'dir. Dökümden hesapladığı sayılar `--infer`'in tablosuyla aynıdır (oturum 0).
- **Örnek** (oturum 0'ın iki modeli). Temel yerel model kendi eşiğinde `city1600`'de %16,89'dur; iki yüzlünün listesi kadar uzun listeyle (1.637.007 yüz, eşik 0,216) %46,73'tür, iki yüzlününki %42,96. Kendi eşiğindeki sayı modeli değil eşiği okur.

## 12. Zincir

Zincir, oturum başına satırı ve ölçümleriyle `oturum-zinciri.md`'dedir (oturum 0'dan başlayarak).

## 13. Açık noktalar

- **Şehir hücrelerinde eşiğin payı** (ölçüm, oturum 1; taze sahnelerin WGSL puanları). Taze sahne de test sahnesi de boy başına 2'dir: K79'un grubu tektir. Bugün bağlamaz, kural değişmedi:
  - Eşiği üç basamakta da `clutter` bağlar (28 grup, pay 0,964). Kendi kenarı (taze görüşlerinin basamağı tuttuğu en büyük eşik) 0,64 / 0,43 / 0,059'dur; şehir hücrelerininki 0,98–0,99 / 0,89–0,96 / 0,10–0,65.
  - Seçilen eşikte, şehir hücrelerinin taze görüşlerinden testin boyunda çekilen 200 grubun (her sahnenin 600 pozundan 300'ü; pozlar bağımsızdır, K99) hepsi üç basamağı da tutar.
  - Bir şehir hücresi bağlayan olursa (kenarı `clutter`'ınkine inerse) payın poz gruplarıyla aranması önerilir; kural değişikliğidir, sorulur.
- **Zor örneklerin biçimi** küçük planla denenmedi ("9."); ilk oturum seçilen üç sayıyla (0,5; 4; 3) eğitildi.
- **İkinci oturum** (T3.4j4) hazır, eğitilmedi: veri toplandı (64 sahnede başarısız görüş yok), puanlayanın listeleri yazıldı (`data/scores/o2-scorer-train`). Eğitim (10 tur, ~19 dk; eğitim dışı işlerle ~22 dk) sorulur; komut "10."dadır.
  - Puanlayan `yuz-o1` yeni eğitim sahnelerinde şehir hücrelerinde alanın %0,7–0,9'unu, `clutter`'da %3,5'ini kaçırır; %10'dan çok kaçırdığı görüş şehirlerde 15–22, `clutter`'da 971'dir.
