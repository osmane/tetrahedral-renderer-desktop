# Seçtiğini okuyan modelin ölçümleri (T3.4r)

Tür T (T3.4r, T3.4s1, T3.4u1; K113–K122, K125). Notlu biçimin ön koşuları, eğitimleri ve büyük sahnelerdeki ölçümleri. Modelin yapısı ve aracı `okuyan-model.md`'dedir; bölüm numaraları o belgenin "9."unun numaralarıdır, iki belgede "9.x"e verilen atıf bu belgenindir. Notsuz ilk biçimin ölçümleri ("9.1"–"9.3") `arsiv/gorevler/T3.4r1-notsuz.md`'dedir.

## 9. Ölçümler

Ölçüm makinesi K3, RTX 3060. Kabul ölçümü K73'ün basamaklarıdır, taze sahnelerde seçilen eşiklerle; kararlar "9.6"dan bu yana en olasıdır (K121), önceki satırlar çekilen kararladır. PyTorch'un süresi bilgidir (T3.4r2).

### 9.4 Notlu biçimin ön koşuları

Oturum 1'in sahneleri; 4 tur, turda hücre başına 2.000 görüş (eğitim 185–225 s); `--cap 0.75`; kart paylaşılırken (`--memory 0.6 --pairs 16000000`; kartta 5,5–5,8 GB). Kararlar çekilir; sayılar test görüşlerinindir (hücre başına 600; 2026-11-30). Günlükler `data/logs/okuyan-not-on-*.log`, modeller `data/reader/not-on-*` (git dışında). Kabul ölçümü değildir.

| Koşu | Hücre | Okunan üçgen | Okunan alan: ortalama | En kötü %5 |
|---|---|---:|---:|---:|
| Ödül kuralı, iş ağırlığı 0 | `city100` | %75,0 | %100,0 | %100,0 |
| Ödül kuralı, iş ağırlığı 0 | `clutter` | %75,0 | %92,4 | %60,8 |
| Ödül kuralı, ondan devam, iş ağırlığı 0,3 | `city100` | %75,0 | %100,0 | %100,0 |
| Ödül kuralı, ondan devam, iş ağırlığı 0,3 | `clutter` | %75,0 | %92,3 | %60,7 |
| Getiri kuralı, iş ağırlığı 0 | `city100` | %75,0 | %95,8 | %64,9 |
| Getiri kuralı, iş ağırlığı 0 | `clutter` | %75,0 | %90,1 | %37,3 |
| Getiri kuralı, iş ağırlığı ikinci turdan 0,3 | `city100` | %58,4 | %89,6 | %34,6 |
| Getiri kuralı, iş ağırlığı ikinci turdan 0,3 | `clutter` | %47,1 | %80,9 | %10,7 |

**İlk geçişte isteğin olasılığı** (test; git dışındaki `data/scripts/reader_rank.py <depo kökü> <model.pt>`). "En olası yarı": üçgenlerin en olası yarısı okunsa bulunacak görünür alan.

| Koşu | Hücre | Görünen yüzün üçgeninde | Gizli yüzün üçgeninde | En olası yarı |
|---|---|---:|---:|---:|
| Ödül kuralı, iş ağırlığı 0 | `city100` | ortanca 1,000 | ortanca 1,000 | %72,1 |
| Ödül kuralı, iş ağırlığı 0 | `clutter` | ortanca 1,000 | ortanca 1,000 | %81,7 |
| Getiri kuralı, iş ağırlığı 0,3 | `city100` | ortalama 0,76 | ortalama 0,58 | %78,4 |
| Getiri kuralı, iş ağırlığı 0,3 | `clutter` | ortalama 0,59 | ortalama 0,45 | %84,6 |

- **Tavanın kesimi değişti.** İlk denemede tavanı aşan istek dizinin sırasıyla kesiliyordu: model ikinci turda her şeyi istedi, dizinin son çeyreği hiç okunmadı (şehirde okunan alan %78; 3. turda durduruldu). Kesim modelin kendi sırasına çevrildi ("4.").
- **Ödül kuralı yapışır.** İstekler yalnız verilen kararın olasılığıyla eğitilince her üçgenin olasılığı 1'e gitti; görünen ile gizli ayrışmadı, iş ağırlığı 0,3 gelince okuma %75'te kaldı. Şehirdeki %100 seçme değildir: model tavana dek okur. Kural değişti ("6.").
- **Getiri kuralıyla iş terimi çalışır.** Okuma şehirde %58'e, karışık sahnede %47'ye iner; olasılıklar görünen ve gizli üçgende ayrışmaya başlar.
- **Seçim henüz zayıftır.** En olası yarı, rastgele bir yarının bulacağından (şehirde ~%75: yüz iki üçgendir) az iyidir; okunan alan basamakların çok altındadır. 4 kısa tur (2.000 adım) notsuz biçimin ilk eğitimlerinin sekizde biridir; karar uzun eğitimle verilir ("11.").
- **İş ağırlığı 0'da ayırt etmeye neden yoktur:** okumak bedavadır, model tavana dek ister. Seçmeyi iş ağırlığı öğretir.
- **Koşu 8 üçgen olunca** (`--run 8`; not iki katı, iş ağırlığı 0,3) şehirde en olası yarı %78,4'ten %88,1'e çıkar, okunan alan %91,2'dir (%55,3 okuyarak); karışık sahnede değişmez (%82,7; okunan alan %79,2). Koşu 16'da kaldı.
- **Çekilen ve en olası karar** iş ağırlığı 0'da aynıdır (şehir %95,8 / %94,6; karışık %90,1 / %92,3). İş ağırlığı 0,3'te en olası karar karışık sahnede daha az okur ve daha az bulur (%29,8 okuyup %73,0).
- **Süre.** Bir tur (4.000 görüş) tavana dek okurken 47–52 s'dir: karışık sahne 40–45 s, şehir 7 s.

### 9.5 Notlu biçimin uzun eğitimi

Model `not-w03-s1` (2026-11-30): tek eğitim, baştan, 20 tur; iş ağırlığı ilk 2 turda 0'dan 0,3'e çıkar; tohum 1, üç oturumun sahneleri, turda hücre başına 10.800 görüş, `--cap 0.75`, koşu 16. Kullanıcının isteğiyle kartın belleğinin %80'i (`--memory 0.8 --pairs 24000000`): eğitim 66 dakika, kartta tutulan en çok 8,6 GB (ayrılan ~3 GB). Tur tavana dek okurken 274 s, sonra ~185 s. Günlükler `data/logs/okuyan-not-w03-s1*.log`, model `data/reader/not-w03-s1` (git dışında). Kararlar çekilir.

**Okuma.** "Okunan alan" doğruluğun tavanıdır. Eğitim satırı 1.200 görüşlük örnektir.

| Hücre | Sahneler | Okunan üçgen | Okunan alan: ortalama | En kötü %5 | En olası kararla: ortalama | En kötü %5 |
|---|---|---:|---:|---:|---:|---:|
| `city100` | eğitim | %15,4 | %99,7 | %95,5 | %99,9 | %98,6 |
| `city100` | taze | %15,4 | %99,2 | %86,3 | %99,2 | %85,9 |
| `city100` | test | %15,3 | %99,7 | %95,3 | %99,7 | %95,0 |
| `clutter` | eğitim | %26,3 | %93,8 | %58,3 | %98,0 | %73,3 |
| `clutter` | taze | %26,0 | %87,0 | %17,0 | %90,1 | %15,9 |
| `clutter` | test | %28,2 | %89,9 | %28,5 | %94,2 | %47,4 |

**Bakış türüne göre** (test; okunan üçgen / okunan alan).

| Hücre | Sokak | Alçak uçuş | Uzaktan | Gezinti | Rastgele |
|---|---|---|---|---|---|
| `city100` | %5,7 / %99,7 | %14,5 / %99,7 | %44,8 / %99,8 | %12,0 / %99,7 | %14,2 / %98,9 |
| `clutter` | – | – | %64,1 / %93,3 | %13,6 / %90,0 | %30,1 / %88,6 |

**İlk geçişte isteğin olasılığı** (test; `reader_rank.py`).

| Hücre | Görünen yüzün üçgeninde | Gizli yüzün üçgeninde | En olası yarı |
|---|---:|---:|---:|
| `city100` | ortalama 0,95 | ortalama 0,07 | %100,0 |
| `clutter` | ortalama 0,69 | ortalama 0,25 | %98,7 (en kötü %5 %91,0) |

**Puan kafası, okunan yüzlerde** (test). "Listede kalan" görüşün okunan görünür alanının o eşikte listelenen payıdır.

| Hücre | Eşik | Listede kalan: ortalama | En kötü %5 | Liste | Okunan yüz | Görünen yüz |
|---|---:|---:|---:|---:|---:|---:|
| `city100` | 0,1 | %99,68 | %94,44 | 83,9 | 106,3 | 59,7 |
| `city100` | 0,01 | %100,00 | %99,91 | 96,1 | 106,3 | 59,7 |
| `clutter` | 0,1 | %96,44 | %62,17 | 276,8 | 597,9 | 116,7 |
| `clutter` | 0,01 | %99,02 | %82,78 | 464,5 | 597,9 | 116,7 |

- **Basamaklar tutmaz.** İki hücre birlikte, taze sahnelerde hiçbir basamak okunan her yüz listelense bile tutmaz; tutmayan karışık sahnedir. Eşik gevşetilmedi.
- **Şehir tek başına ilk basamağı tutar** (tanı; yalnız şehrin taze sahnelerinde seçilen eşik 0,106): testte doğru alan %99,35, en kötü %5 %91,64; liste 83,5 yüz (görünen 59,7). İkinci basamak taze sahnelerin en kötü %5'iyle tutmaz.
- **Not yer bulmayı öğretir.** Şehirde model üçgenlerin %15'ini okuyup görünür alanın %99,7'sini bulur. Uzak bakış tavana dayanmaz: %45 okuyup %99,8 (notsuz biçimde %74 okuyup %84,5). Karışık sahnenin gezinti bakışında %14 okuyup %90 (notsuz biçimde %18 okuyup %81).
- **Karışık sahnede ezber var.** Okunan alan eğitim sahnelerinde %93,8, taze sahnelerde %87,0'dır; en kötü %5 %58 ve %17. Notsuz biçimde fark yoktu. Şehirde fark yalnız en kötü %5'tedir.
- **Model tek okumayla bitirir.** Tur sayısı her yerde 1,00'dır: bitirme kararı eğitimin 3.–4. turunda "hep bitir"e oturdu. Sonraki turların istekleri (notun yeniden isteği, okunan yüzün isteği) o andan sonra eğitilmedi; okunan yüzler gövdeden bir kez geçer.
- **En kötü görüşler yakın bakışlardır** (taze, karışık; git dışındaki `data/scripts/reader_area.py`). En kötü %5'in 720 görüşünde model üçgenlerin %12'sini okur ve alanın %17'sini bulur; görünen yüz ortancası 16'dır (bütün görüşlerde ortalama 108), bu yüzler ekranın yarısını örter; 471'i gezinti, 247'si rastgele bakıştır. Az sayıda büyük yüzün ekranı doldurduğu görüşte model az ister ve büyük yüzü kaçırır.
- **Zorluk sahneye değil bakışa bağlıdır** (karışık; `data/scripts/reader_hard.py`). Görüşlerin okunan alanındaki değişkenliğin eğitim sahnelerinde %0,6'sı, taze sahnelerde %3,7'si sahneler arasıdır; eğitim sahnelerinin ortalamaları %91,4–%95,6'dır. Kaçan alanın yarısını görüşlerin en kötü %10'u taşır ve bu görüşler bütün sahnelerden gelir.
- **Eğitim bittiğinde doymamıştı.** Son beş turda eğitim görüşlerinde kayıp şehirde 0,216'dan 0,168'e, karışık sahnede 0,318'den 0,293'e iner; karışık sahnede okunan alan %92,8'den %93,7'ye çıkar. Öğrenme hızı son turda sıfıra iner (tek döngü).
- **Sıra iyidir, düzey düşüktür** (karışık). Taze sahnelerde üçgenlerin en olası %30'u okunsa alanın %96,1'i (en kötü %5 %68,0), yarısı okunsa %98,8'i (%87,0) bulunur. Model aynı payı (%26) okurken en kötü %5 %16'dır: kötü görüşte bütün olasılıklar düşüktür, sıra yine doğrudur.
- **Bitirme kapatılınca** (taze; `data/scripts/reader_rounds.py`; sonraki turlar eğitilmemiş hâliyle). Karışık sahnede en olası kararla okunan alan %90,1'den %97,2'ye, en kötü %5 %15,9'dan %64,0'a çıkar; okuma %25,9'dan %45,1'e, tur 3,6'ya. Şehirde en kötü %5 %85,9'dan %92,8'e çıkar (okuma %15,7'den %22,4'e). Çekilen kararla karışık sahnede %99,2 / %92,3, okuma %64. Puan kafası sonraki turlarda eğitilmediği için listeler bozulur.

### 9.6 Zor görüşlerle eğitim (K119, K121)

Model `zor-w03-s1` (2026-11-30): "9.5"in düzeni (baştan, 20 tur, iş ağırlığı ilk 2 turda 0'dan 0,3'e, tohum 1, `--cap 0.75`, koşu 16), yeni bitirme kuralıyla (`--explore 0.25`). Tur 21.600 görüştür: oturum 1–3'ten hücre başına 4.320 (`--views 4320`) ve zor havuzdan 12.960 (`--hard-share 0.6`). Kart 10 GB'ye dek (`--memory 0.83 --pairs 24000000`): eğitim 9.619 s (2 sa 40 dk), tur 407–539 s, PyTorch'un tuttuğu en çok 9,9 GB. Günlükler `data/logs/okuyan-havuz-o456.log`, `okuyan-zor-w03-s1.log`; model ve havuz `data/reader/zor-w03-s1`, `data/reader/havuz-o456` (git dışında). Kararlar en olasıdır.

**Havuz.** Oturum 4–6'nın iki hücresi (18 şehir, 72 karışık eğitim sahnesi; 54.000 görüş) `not-w03-s1` ile puanlandı (137 s; ortalama okunan alan %93,07). En zor 13.500 görüş görünür alanının en çok %95,44'ünü okur, havuzda ortalama %74,55'ini. 13.252'si karışık (gezinti 7.209, rastgele 5.852, uzak 191), 248'i şehirdir (sokak 105, uçuş 57, gezinti 29, rastgele 56, uzak 1). Turda bir havuz görüşü 0,96 kez gösterilir; şehrin turdaki görüşü 10.800'den 4.558'e iner.

**Okuma** (en olası karar; eğitim ve havuz satırları 1.200 görüşlük örnektir; son sütun "9.5"in en olası kararla sayısı).

| Hücre | Sahneler | Okunan üçgen | Okunan alan: ortalama | En kötü %5 | Tur | "9.5" |
|---|---|---:|---:|---:|---:|---|
| `city100` | eğitim | %16,3 | %99,67 | %94,10 | 1,00 | %99,9 / %98,6 |
| `city100` | taze | %16,3 | %99,18 | %86,19 | 1,00 | %99,2 / %85,9 |
| `city100` | test | %16,2 | %99,42 | %90,15 | 1,00 | %99,7 / %95,0 |
| `clutter` | eğitim | %28,0 | %97,44 | %68,97 | 1,32 | %98,0 / %73,3 |
| `clutter` | taze | %27,5 | %90,95 | %15,95 | 1,27 | %90,1 / %15,9 |
| `clutter` | test | %28,4 | %92,75 | %27,64 | 1,27 | %94,2 / %47,4 |
| `clutter` | havuz | %16,5 | %98,58 | %83,32 | 1,19 | – |

- **Basamaklar tutmaz.** Taze sahnelerde hiçbir basamak okunan her yüz listelense bile tutmaz; tutmayan karışık sahnedir. Eşik gevşetilmedi.
- **Bitirme kuralı çöküşü önler.** Tur sayısı eğitim boyunca 1,4–1,6, ölçümde 1,27'dir; uzak bakışta 2,1–2,4 (eski kuralda her yerde 1,00).
- **Zor havuz ezberlenir.** Havuzun görüşleri %98,6 okunur (onları görmemiş puanlayanda %74,6). Görmediği sahnelerde karışık sahnenin en kötü %5'i değişmez (taze %16), testte kötüleşir (%47 → %28). Zor görüşleri sık göstermek zor bakışı genelleştirmedi.
- **En zayıf bakış karışık sahnenin gezintisidir** (taze): %11,0 okuyup %85,59 bulur. Uzak bakış %72,7 okuyup %99,29, rastgele %27,9 okuyup %93,37.
- **Şehir.** Turdaki görüşü yarıdan aza inince tazede gerilemez (%99,18); testin en kötü %5'i %95,0'dan %90,2'ye iner.
- **Çekilen kararla** (test, bilgi): şehir %99,61 / %95,25 (tur 1,16), karışık %92,06 / %32,48 (tur 1,42).
- **Puan kafası, okunan yüzlerde** (test). Eşik 0,1'de listede kalan okunan görünür alan şehirde %99,89 / %97,89 (liste 91,9; görünen 59,7), karışık sahnede %96,95 / %64,43 (liste 321,9; görünen 116,7); 0,01'de karışık %99,58 / %91,91 (liste 493,0).
- **Ayrılmayan.** Bitirme kuralının ve zor görüşlerin katkısı bu eğitimde ayrılmaz (K119).

### 9.7 Büyük sahneler ve cevap süresi (K122)

Model `zor-w03-s1`, eğitimi bittikten sonra (2026-11-30). Bütün hücreler: 100, 300, 500 ve 1.600 bloklu şehirler, 32 ve 200 cisimli karışık sahneler. Eşikler bütün hücrelerin taze sahnelerinde (oturum 1–3; `clutter200` için oturum 7), test sabit testin beş hücresi ve puanlama kümesinin `clutter200`'üdür. En olası karar; puanlamayla aynı anda, kartın %42'siyle; rapor 16,5 dk. Günlükler `data/logs/okuyan-zor-w03-s1-buyuk.log`, `-sure.log`, `okuyan-havuz-buyuk.log`.

**Okuma** (test; son iki sütun taze sahnelerin ve eşik 0,1'de okunan görünür alanın listede kalan payının, testte).

| Hücre | Üçgen | Okunan üçgen | Okunan alan: ortalama | En kötü %5 | Taze | Listede kalan |
|---|---:|---:|---:|---:|---|---:|
| `city100` | 1.212 | %16,2 | %99,42 | %90,15 | %99,18 / %86,19 | %99,89 |
| `city300` | 3.612 | %21,0 | %88,15 | %32,08 | %85,45 / %19,74 | %87,69 |
| `city500` | 6.012 | %21,5 | %89,92 | %28,98 | %88,42 / %28,31 | %86,43 |
| `city1600` | 19.212 | %25,1 | %80,97 | %15,73 | %76,73 / %6,82 | %47,43 |
| `clutter` | 2.700–5.200 | %28,4 | %92,75 | %27,64 | %90,95 / %15,95 | %96,95 |
| `clutter200` | 17.000–20.500 | %26,2 | %91,87 | %35,19 | %90,98 / %38,84 | %85,86 |

- **Basamaklar hiçbir hücrede tutmaz.** Model büyük şehri hiç görmedi.
- **Büyük şehirde az okur.** 1.600 blokta sokak bakışında üçgenlerin %16'sını okuyup görünür alanın %79'unu bulur; 100 blokta %6 okuyup %99,5'ini. Uzak bakış tavana yakın okur (%73) ve %90 bulur. Çekilen kararla daha çok okur ve bulur (1.600 blok %86,8).
- **Okuduğunu yanlış puanlar.** Eşik 0,1'de okunan görünür alanın 1.600 blokta %47'si listededir (100 blokta %99,9); 0,01'de %80.
- **200 cisimli karışık sahne gördüğüne yakındır.** En kötü %5'i 32 cisimli sahneninkinden iyidir; listede kalan pay %86.

**Cevap süresi** (PyTorch 2.0.1, RTX 3060, tek görüş, en olası karar; sabit test, hücre başına 60 görüş, kart boşken; `data/scripts/reader_time.py`). Not sahne yüklenirken bir kez yazılır; sorgu notu yazılmış görüşündür.

| Hücre | Notun vektörü | Not ms | Sorgu ms: ortanca | %95 | En çok | Uzak bakış ortancası | Okunan üçgen |
|---|---:|---:|---:|---:|---:|---:|---:|
| `city100` | 76 | 1,0 | 7,2 | 8,0 | 10,4 | 7,1 | %16 |
| `city300` | 226 | 0,9 | 7,3 | 8,5 | 13,6 | 8,5 | %22 |
| `city500` | 376 | 0,9 | 7,4 | 16,6 | 29,6 | 12,9 | %22 |
| `city1600` | 1.201 | 1,5 | 13,2 | 47,9 | 87,4 | 46,5 | %25 |
| `clutter` | 170 | 1,2 | 7,5 | 14,1 | 25,2 | 13,0 | %29 |
| `clutter200` | 1.094 | 1,8 | 14,2 | 92,2 | 98,2 | 91,5 | %26 |

- ~7 ms'lik taban PyTorch'un tur başına yüküdür (çekirdek çağrıları, eşzamanlamalar); sahneyle büyüyen kısım okunan kayıtların ve notun dikkatidir. Uzak bakışta model binlerce yüz okur (1.600 blokta en çok 7.399 kayıt). WGSL'in süresi T3.4r2'dedir.

**Eğitim adımı** (tek görüş, `--cap 0.75`, sabit testin 4'er görüşü; ileri ve geri). Maskesiz dikkatte PyTorch çiftlerin ağırlıklarını tutmayan çekirdeği seçer:

| Hücre | Bakış | Maskesiz: ms / GB | Maskeli: ms / GB | Kayıt en çok |
|---|---|---|---|---:|
| `city1600` | uzak | 1.666 / 0,40 | kart taşar | 8.757 |
| `city1600` | sokak | 529 / 0,35 | 140 / 3,56 | 7.607 |
| `city1600` | uçuş | 201 / – | 87 / 1,81 | 2.839 |
| `city500` | uzak | 195 / 0,14 | 93 / 1,12 | 2.713 |

**Havuz** (K122). `zor-w03-s1` oturum 1–3'ün büyük şehirlerini (hücre başına 18 eğitim sahnesi) ve oturum 7'nin 9 `clutter200` eğitim sahnesini cevapladı: 37.800 görüş 1.177 s'de, okunan alan %85,45, eşik 0,1'de doğru alan %65,76. Sahne başına en çok 50 görüş: alçak uçuşun ve uzak bakışın en zor 16'şar görüşü, kalanı sahnenin öbür en zor görüşleri. Havuz 3.150 görüştür: her büyük şehir hücresinden 900 (alçak uçuş 288, uzak 288, sokak 231–254, gezinti 44–69, rastgele 19–30), `clutter200`'den 450 (uzak 144, gezinti 137, rastgele 169; alçak uçuş yoktur). Havuzda okunan alan %70,8, doğru alan %34,7; görüşler görünür alanının en az %5,04'ünü kaçırır. `zor-w03-s1`'in havuzunun 13.252 karışık görüşüyle birleşir; 248 küçük şehir görüşü çıkar (`data/scripts/pool_merge.py`; 16.402 görüş).

### 9.8 Büyük sahnelerle eğitim (K122)

Model `buyuk-w03-s1` (2026-11-30; "11.4"ün düzeni): `zor-w03-s1`'den devam, 8 tur, iş ağırlığı 0,3. Tur 21.600 görüş: 32 cisimli karışık sahneden 8.640 olağan görüş, havuzdan 12.960 (karışık 10.471; 300, 500 ve 1.600 bloktan 711'er; `clutter200` 356; bir havuz görüşü turda 0,79 kez); küçük şehir eğitimde yok. Eğitim 8.213 s (2 sa 17 dk), tur 941–1.271 s; turun yarısını 1.600 bloklu şehir ve `clutter200` tutar. PyTorch'un tuttuğu en çok 10,0 GB; taşan yığın olmadı. Günlükler `data/logs/okuyan-buyuk-w03-s1.log`, `-sure.log`; model `data/reader/buyuk-w03-s1`.

**Okuma** (en olası karar; test, taze; "9.7" önceki modelin testi; son sütun eşik 0,1'de okunan görünür alanın listede kalan payı, testte).

| Hücre | Okunan üçgen | Test: okunan alan / en kötü %5 | Taze | "9.7" test | Listede kalan |
|---|---:|---|---|---|---:|
| `city100` | %14,2 | %89,57 / %34,52 | %88,28 / %29,32 | %99,42 / %90,15 | %89,89 |
| `city300` | %14,5 | %96,82 / %68,42 | %96,38 / %65,00 | %88,15 / %32,08 | %97,65 |
| `city500` | %13,9 | %97,32 / %75,66 | %95,99 / %58,21 | %89,92 / %28,98 | %97,27 |
| `city1600` | %12,9 | %95,06 / %51,51 | %95,50 / %58,90 | %80,97 / %15,73 | %98,03 |
| `clutter` | %27,4 | %94,86 / %43,79 | %92,10 / %22,36 | %92,75 / %27,64 | %96,78 |
| `clutter200` | %28,5 | %94,36 / %47,36 | %93,97 / %50,50 | %91,87 / %35,19 | %96,59 |

- **Basamaklar tutmaz.** Taze sahnelerde okunan her yüz listelense bile tutmaz; hiçbir hücrede taze sahnelerin en kötü %5'i okumada %75'e varmaz (en çok `city300` %65). Eşik gevşetilmedi.
- **Büyük sahneler belirgin iyileşir.** 1.600 blokta okunan alan %81'den %95'e, en kötü %5 %16'dan %52'ye çıkarken okunan pay %25'ten %13'e iner. Puan kafası okuduğunu doğru puanlar: eşik 0,1'de listede kalan pay %47'den %98'e.
- **32 cisimli karışık sahne de iyileşir** (test %92,8 / %27,6 → %94,9 / %43,8), turdaki olağan görüşü iki katına çıkınca.
- **Küçük şehir geriler.** Eğitimden çıkınca sokak bakışında üçgenlerin %1,5'ini okur (önce %5,9) ve görünür alanın %76,7'sini bulur (taze); uçuş, uzak ve gezinti %94–99'da kalır. Büyük şehirde öğrenilen seyrek okuma küçük sahneye taşınır.
- **Havuz öğrenilir.** Havuzun 300 ve 500 bloklu görüşleri %99,5, 1.600 bloklu %98,1 okunur; `clutter200`'ün havuzu %86,2'de kalır (en kötü %5 %10,9).
- **Tur sayısı** şehirlerde 1,00'dır: model şehirde ilk okumadan sonra hep bitirir; karışık sahnelerde 1,2–1,3.

**Cevap süresi** (PyTorch, tek görüş, en olası karar; "9.7"nin yöntemiyle; ortanca / %95 / uzak bakış ortancası, ms).

| Hücre | `buyuk-w03-s1` | "9.7" (`zor-w03-s1`) |
|---|---|---|
| `city100` | 7,0 / 7,5 / 7,0 | 7,2 / 8,0 / 7,1 |
| `city300` | 7,0 / 8,1 / 8,0 | 7,3 / 8,5 / 8,5 |
| `city500` | 7,2 / 9,7 / 9,5 | 7,4 / 16,6 / 12,9 |
| `city1600` | 8,8 / 28,9 / 28,8 | 13,2 / 47,9 / 46,5 |
| `clutter` | 7,5 / 14,6 / 14,1 | 7,5 / 14,1 / 13,0 |
| `clutter200` | 14,7 / 97,0 / 94,2 | 14,2 / 92,2 / 91,5 |

- Büyük şehirde sorgu az okudukça kısalır; `clutter200`'ün uzak bakışı tavana yakın okur (~8.300 kayıt) ve en uzun sorgudur.

### 9.9 İş ağırlığı 0,1 (K113, K122)

Model `buyuk-w01-s1` (2026-11-30; "11.5"): "11.4"ün düzeni, aynı başlangıçtan (`zor-w03-s1`), iş ağırlığı 0,1. Eğitim 9.166 s (2 sa 33 dk), tur 1.058–1.342 s; PyTorch'un tuttuğu en çok 9,9 GB, taşan yığın olmadı. Günlükler `data/logs/okuyan-buyuk-w01-s1.log`, `-sure.log`; model `data/reader/buyuk-w01-s1`.

**Okuma** (en olası karar; "9.8" iş ağırlığı 0,3'ün testi; son sütun eşik 0,1'de okunan görünür alanın listede kalan payı, testte, ortalama / en kötü %5; ayraç içinde 0,3'ünki).

| Hücre | Okunan üçgen | Test: okunan alan / en kötü %5 | Taze | "9.8" test | Listede kalan |
|---|---:|---|---|---|---|
| `city100` | %16,2 | %95,61 / %54,23 | %96,20 / %60,10 | %89,57 / %34,52 | %84,6 / %11,4 (%89,9 / %23,5) |
| `city300` | %17,1 | %98,85 / %83,84 | %98,66 / %80,49 | %96,82 / %68,42 | %96,4 / %61,4 (%97,7 / %74,0) |
| `city500` | %16,6 | %98,68 / %81,60 | %98,71 / %80,18 | %97,32 / %75,66 | %95,4 / %60,7 (%97,3 / %75,1) |
| `city1600` | %15,8 | %98,22 / %76,42 | %96,98 / %63,56 | %95,06 / %51,51 | %97,2 / %65,2 (%98,0 / %76,5) |
| `clutter` | %37,4 | %98,19 / %74,63 | %96,54 / %49,71 | %94,86 / %43,79 | %96,8 / %66,0 (%96,8 / %60,2) |
| `clutter200` | %37,0 | %98,25 / %76,42 | %98,24 / %79,21 | %94,36 / %47,36 | %96,7 / %68,5 (%96,6 / %67,7) |

- **İş ağırlığı inince her hücre iyileşir.** Testte dört hücrede okunan alanın en kötü %5'i %75'i aşar; taze sahnelerde üçü (300, 500 blok, `clutter200`). Okunan pay şehirlerde %13–14'ten %16–17'ye, karışık sahnelerde %27–28'den %37'ye çıkar.
- **Basamaklar tutmaz, hücre tek başına da tutmaz.** Eşik taze sahnelerin iki sahnelik gruplarının %95'inde tutmalıdır. Okuma yetse de puan kafası okunanın bir kısmını listelemez: eşik 0,1'de okunan görünür alanın en kötü %5'te %61–69'u listededir; şehirlerde 0,3'lü modelden azdır (okunan yüzler çoğaldı). 32 cisimli sahnenin ve 1.600 bloklu şehrin taze sahnelerinde okuma da yetmez.
- **Küçük şehir kısmen döner** (test %89,6 → %95,6), eğitimde yine yoktur.
- **Tur sayısı** şehirlerde 1,00, karışık sahnelerde 1,47.

**Cevap süresi** (PyTorch, tek görüş, en olası karar; ortanca / %95 / uzak bakış ortancası, ms; ayraç içinde 0,3'ünki): `city100` 7,1 / 8,2 / 7,3; `city300` 7,1 / 8,3 / 8,0; `city500` 7,3 / 10,2 / 10,1; `city1600` 10,0 / 31,7 / 29,8 (8,8 / 28,9 / 28,8); `clutter` 9,2 / 13,5 / 8,4 (7,5 / 14,6 / 14,1); `clutter200` 23,2 / 61,7 / 51,0 (14,7 / 97,0 / 94,2).

### 9.10 İş ağırlığı 0,03 (K113, K122)

Model `buyuk-w003-s1` (2026-11-30; "11.5"): "11.4"ün düzeni, aynı başlangıçtan, iş ağırlığı 0,03. Eğitim 11.302 s (3 sa 8 dk), tur 1.326–1.507 s; PyTorch'un tuttuğu en çok 10,0 GB, taşan yığın olmadı. Günlük `data/logs/okuyan-buyuk-w003-s1.log`, model `data/reader/buyuk-w003-s1`.

**Okuma** (en olası karar; "9.9" iş ağırlığı 0,1'in testi; son sütun eşik 0,1'de okunan görünür alanın listede kalan payı, testte).

| Hücre | Okunan üçgen | Test: okunan alan / en kötü %5 | Taze | "9.9" test | Listede kalan |
|---|---:|---|---|---|---|
| `city100` | %19,8 | %98,74 / %79,27 | %98,33 / %75,63 | %95,61 / %54,23 | %88,0 / %19,5 |
| `city300` | %20,3 | %99,54 / %92,48 | %99,33 / %88,70 | %98,85 / %83,84 | %97,4 / %69,7 |
| `city500` | %19,4 | %99,63 / %94,32 | %99,12 / %84,86 | %98,68 / %81,60 | %95,5 / %63,6 |
| `city1600` | %18,0 | %98,26 / %73,14 | %98,02 / %71,51 | %98,22 / %76,42 | %97,1 / %66,1 |
| `clutter` | %45,2 | %99,05 / %85,78 | %98,36 / %71,51 | %98,19 / %74,63 | %96,8 / %68,8 |
| `clutter200` | %43,1 | %99,35 / %91,74 | %98,99 / %86,70 | %98,25 / %76,42 | %95,6 / %54,4 |

**İlk basamak, hücre tek başına** (tanı; eşik hücrenin taze sahnelerinde, iki sahnelik grupların %95'inde; ortalama / en kötü %5).

| Hücre | Eşik | Taze | Test | Liste (test) | Görünen yüz |
|---|---:|---|---|---:|---:|
| `city300` | 0,0106 | %98,70 / %82,55 | %99,16 / %87,46 | 309,3 | 161,6 |
| `city500` | 0,0016 | %99,05 / %84,23 | %99,58 / %93,95 | 529,8 | 258,9 |
| `clutter200` | 0,0263 | %98,02 / %78,27 | %98,19 / %77,24 | 2.837,3 | 516,1 |

- **İlk basamak üç hücrede tek başına tutar;** bütün hücreler birlikte tutmaz. 1.600 bloklu şehrin ve 32 cisimli sahnenin taze sahnelerinde okumanın en kötü %5'i %71,5'tir, küçük şehrinki %75,6. Eşik gevşetilmedi.
- **Listeler uzundur.** Eşikler düşüktür (0,002–0,026): puan kafası görüş içinde iyi sıralar, görüşler arasında aynı ölçekte değildir. Liste şehirde görünen yüzlerin ~2 katı, `clutter200`'de 5,5 katıdır.
- **1.600 bloklu şehir 0,1'den 0,03'e iyileşmez** (test en kötü %5 %76,4 → %73,1); okunan pay %15,8'den %18,0'a çıkar.
- **Küçük şehir** eğitimde yokken %79,3'e döner. **Tur sayısı** şehirlerde 1,00–1,10, karışık sahnelerde 1,45–1,63.

### 9.11 Cevap süresi ve sorgunun işi (K122)

Kullanıcının isteği (2026-11-30): duvar saatinin yanında başka ölçüler. Dört model ("9.6"–"9.10"), sabit test ve puanlama kümesinin `clutter200`'ü, hücre başına 60 görüş, en olası karar, kart boşken (`data/scripts/reader_time.py`, `reader_work.py`; günlük `data/logs/okuyan-olcum-sure-is.log`).

- **Tek görüş, duvar saati** (PyTorch; sorgu notu yazılmış görüşündür). Küçük sahnede ~8 ms'lik taban PyTorch'un tur başına çağrı ve bekleme yüküdür.
- **Birlikte cevap** (hücrenin 600 test görüşü aracın parçalarında, `evaluate`; görüş başına). Küçük sahnede yük görüşlere bölünür; büyük sahnede parça dolguyla ve maskeli dikkatle şişer, ortalama uzak bakışların ağırlığını taşır.
- **İş sayımı.** Sorgunun yaptığından sayılan çarpma-toplamalar (işlem başına 2): geçiş başına gövdedeki vektörler (kamera, not, açılan ince vektörler, okunan yüzler), katman başına izdüşümler (8·N·d²), bütün çiftlerin dikkati (4·N²·d), ileri besleme (4·N·d·ff); kafalar, kayıtlar. Makineden ve yükünden bağımsızdır.
- **Kaba WGSL süresi.** İş sayısı bölü `yuz-o2`'nin WGSL'de ulaştığı hız: 6.400 blokta sorgu başına 0,78 milyar işlem 1,64 ms'de (saniyede 0,47 trilyon), 25.600 blokta 4,53 milyar 13,4 ms'de (0,34 trilyon; aday ve komşu sayıları `dikkat-tanisi.md`'den). Aralığın iki ucu bu iki hızdır. PyTorch 2.0.1'in profil aracı çekirdek sürelerini birden çok saydı; kullanılmadı.

`buyuk-w003-s1` (ms ya da milyar işlem; ortanca / %95):

| Hücre | Tek görüş ms | Birlikte ms | İş, milyar | Dikkatin payı | Kaba WGSL ms | Not, milyar |
|---|---|---:|---|---:|---|---:|
| `city100` | 8,7 / 13,4 | 0,77 | 0,19 / 0,58 | %29 | 0,4–0,6 / 1,2–1,7 | 0,12 |
| `city300` | 8,4 / 14,0 | 3,33 | 0,76 / 3,66 | %57 | 1,6–2,3 / 7,7–10,8 | 0,35 |
| `city500` | 9,2 / 15,1 | 9,82 | 1,46 / 6,03 | %68 | 3,1–4,3 / 12,7–17,8 | 0,57 |
| `city1600` | 12,1 / 35,2 | 25,24 | 9,08 / 48,13 | %85 | 19–27 / 102–142 | 1,83 |
| `clutter` | 10,7 / 16,3 | 8,46 | 2,78 / 5,22 | %66 | 5,9–8,2 / 11–15 | 0,26 |
| `clutter200` | 44,7 / 68,5 | 57,72 | 55,27 / 103,23 | %91 | 117–164 / 218–306 | 1,67 |

**İş ağırlığına göre, 1.600 blok** (iş ortanca / %95, milyar; kaba WGSL ortancası ms): `zor-w03-s1` 12,1 / 85,4 (26–36); 0,3 6,5 / 45,2 (14–19); 0,1 8,0 / 47,3 (17–24); 0,03 9,1 / 48,1 (19–27). `clutter200`: 15,0 / 181,9; 15,9 / 181,7; 27,4 / 102,6; 55,3 / 103,2.

- **Büyük sahnede iş dikkatindir.** 1.600 blokta işin %85'i, `clutter200`'de %91'i okunan yüzler arasındaki bütün çiftlerin dikkatidir; uzak bakışta model binlerce yüz okur (en çok ~6.400–9.600 vektör bir geçişte).
- **Kaba WGSL süresi `yuz-o2`'nin gerisindedir.** `yuz-o2` 1.600 blokta 1,35 ms ölçüldü; okuyan modelin işi orada ortanca ~19–27 ms'ye denk gelir. Küçük sahnede (100 blok) ~0,4–0,6 ms. Süreyi okumanın miktarı değil dikkatin biçimi belirler ("10.").
- **Not** sahne yüklenirken bir kez yazılır: 1.600 blokta 1,8 milyar işlem, PyTorch'ta 1,4–1,9 ms.

### 9.12 Dikkatin biçimi (T3.4s1; K125)

**Ön koşular** (2026-11-30; `okuyan-model-olcek.md` "2."). Hepsi `buyuk-w003-s1`'den (`--init`: yeni biçimlerde satırların dikkati, normlar ve ileri besleme ondan, özetler yeni), 3 tur, turda 1.000 olağan (`clutter`) ve 1.500 havuz görüşü, iş ağırlığı 0,03, kart ≤10 GB; taze sahneler oturum 1 ve 7. Test, en olası karar. Tam dikkat eğitilmiş gövdesiyle sürer: karşılaştırmadır, adaylar ona göre geride başlar. Günlükler `data/logs/okuyan-dikkat-on-*.log`.

| Biçim | Tur s | Okunan üçgen: 1.600 / `clutter` | Okunan alanın en kötü %5'i: 100 / 300 / 500 / 1.600 / `clutter` / `clutter200` |
|---|---:|---|---|
| Tam (karşılaştırma) | 173 | %18,0 / %46,3 | %74,0 / %90,5 / %94,0 / %64,0 / %85,9 / %84,6 |
| 64 özet | 32 | %75,0 / %75,0 | %32,2 / %52,5 / %48,8 / %51,4 / %91,6 / %40,8 |
| 256 özet | 46 | %75,0 / %75,0 | %31,8 / %49,4 / %55,3 / %56,6 / %92,6 / %41,0 |
| Doğrusal | 26 | %75,0 / %75,0 | %30,2 / %61,1 / %59,9 / %59,8 / %91,0 / %76,4 |
| 64 özet + kamera | 42 | %16,6 / %44,0 | %65,2 / %79,5 / %51,5 / %51,3 / %60,1 / %54,3 |
| 256 özet + kamera | 58 | %15,3 / %43,0 | %60,3 / %73,2 / %52,3 / %54,4 / %74,2 / %58,0 |

- **Kamerasız yeni biçimler seçmeyi yitirir.** Üçü de her görüşte tavana dek, tek turda okur; puan kafasının eğitimdeki kaybı üçünde aynıdır (karışık sahnede 0,358; tam dikkatte 0,209). Not kameraya göre istek veremez: kamera binlerce satırın içinde seyrelir.
- **Kamera satırı seçmeyi geri getirir.** Okunan pay tam dikkatinkine iner; okunan alan 3 kısa turda henüz geridedir. 256 özet 64'ten belirgin iyi değildir (hücreden hücreye ±5 puan, iki yönde), işi ~1,6 katıdır: 64 özet + kamera seçildi.
- **Denetim** (`reader_check.py --attention summary --summaries 64 --camera`): 87 denetim geçer ("8.").

**Uzun eğitim** `ozet64-w003-s1` (2026-11-30): "11.4"ün düzeni (8 tur, turda 21.600 görüş, havuz 16.402, iş ağırlığı 0,03, tohum 1), `buyuk-w003-s1`'den `--init`. Eğitim 3.561 s (59 dk; tur 373–500 s, 2. ve 3. turlarda kart eşlik koşularıyla paylaşıldı), kartta en çok 3,1 GB (`buyuk-w003-s1`: 3 sa 8 dk, 10,0 GB). Kayıp son tura dek iner: karışık sahnede 0,391 → 0,236 (`buyuk-w003-s1`'in son turu 0,206). Günlük `data/logs/okuyan-ozet64-w003-s1.log`.

**Okuma ve liste** (en olası karar; her hücrede `ozet64-w003-s1` / `buyuk-w003-s1`; son sütun eşik 0,1'de okunan görünür alanın listede kalan payının ortalaması, testte).

| Hücre | Okunan üçgen (test) | Test: okunan alan, ortalama | Test: en kötü %5 | Taze: en kötü %5 | Listede kalan |
|---|---|---|---|---|---|
| `city100` | %20,4 / %19,8 | %96,81 / %98,74 | %57,83 / %79,27 | %73,81 / %75,63 | %93,3 / %88,0 |
| `city300` | %19,0 / %20,3 | %98,02 / %99,54 | %71,56 / %92,48 | %69,68 / %88,70 | %95,6 / %97,4 |
| `city500` | %17,4 / %19,4 | %96,95 / %99,63 | %60,83 / %94,32 | %66,50 / %84,86 | %95,2 / %95,5 |
| `city1600` | %15,8 / %18,0 | %96,25 / %98,26 | %59,86 / %73,14 | %60,65 / %71,51 | %90,1 / %97,1 |
| `clutter` | %44,8 / %45,2 | %98,93 / %99,05 | %84,42 / %85,78 | %70,50 / %71,51 | %97,0 / %96,8 |
| `clutter200` | %42,8 / %43,1 | %97,50 / %99,35 | %61,08 / %91,74 | %66,32 / %86,70 | %94,8 / %95,6 |

- **Durma eşiği aşıldı** (T3.4s): okunan alanın en kötü %5'i testte beş hücrede `buyuk-w003-s1`'inkinin 5 puandan çok altındadır (en çok 500 blokta, 33,5 puan); yalnız 32 cisimli karışık sahne yakındır. Hiçbir basamak tek hücrede de tutmaz.
- **Fark okumadadır.** Puan kafası okuduğunu `buyuk-w003-s1` kadar listeler (1.600 blok dışında); model biraz daha az okur ve görünen alanın bir kısmını hiç okumaz.

**İş ve süre** (`reader_work.py`, `reader_step.py`; sabit test, hücre başına 60 görüş; ortanca / %95, milyar işlem; `ozet64-w003-s1` / `buyuk-w003-s1`).

| Hücre | Sorgunun işi | Dikkatin payı |
|---|---|---|
| `city100` | 0,29 / 0,60 – 0,19 / 0,58 | %16 – %29 |
| `city300` | 0,60 / 1,28 – 0,76 / 3,66 | %18 – %57 |
| `city500` | 0,90 / 2,05 – 1,46 / 6,03 | %19 – %68 |
| `city1600` | 2,42 / 6,47 – 9,08 / 48,13 | %20 – %85 |
| `clutter` | 1,47 / 2,46 – 2,78 / 5,22 | %19 – %66 |
| `clutter200` | 7,91 / 12,38 – 55,27 / 103,23 | %20 – %91 |

- **Karesel terim yoktur:** geçişin işi satır başına sabittir; dikkatin payı her boyda ~%20'dir. 1.600 blokta işin %95'i 7,4 kat azalır.
- **Eğitim adımı, 1.600 blok** (tek görüş, ileri ve geri; sabit testin 4'er görüşü): uzak bakış 59–93 ms (`buyuk-w003-s1` 542–2.048 ms), sokak 48–80 (239–349), alçak uçuş 49–134 (186–986); kartta en çok 0,38 GB.
- **WGSL** (`okuyan-model-cikarim.md` "8."): 4.000 blokta köşeden alçak bakışta sorgu 11,0 ms (198 ms), 6.400 blokta 13,7 ms (443 ms).

**Devam** (K128, K129). `ozet64-w003-s1-d2`: `ozet64-w003-s1`'den aynı düzenle 8 tur daha (`--load`, tohum 2; 3.488 s, kartta 3,2 GB); karışık sahnede kayıp 0,209 (`buyuk-w003-s1` 0,206). Günlük `data/logs/okuyan-ozet64-w003-s1-d2.log`.

| Okunan alanın en kötü %5'i | `city100` | `city300` | `city500` | `city1600` | `clutter` | `clutter200` |
|---|---|---|---|---|---|---|
| Test: `-d2` / ilk / `buyuk-w003-s1` | %57,9 / %57,8 / %79,3 | %74,5 / %71,6 / %92,5 | %73,8 / %60,8 / %94,3 | %69,9 / %59,9 / %73,1 | %82,2 / %84,4 / %85,8 | %78,3 / %61,1 / %91,7 |
| Taze: `-d2` / `buyuk-w003-s1` | %70,1 / %75,6 | %73,7 / %88,7 | %63,3 / %84,9 | %55,3 / %71,5 | %71,7 / %71,5 | %79,8 / %86,7 |
| Okunan üçgen (test) | %20,8 | %18,6 | %16,8 | %15,6 | %44,8 | %43,8 |

- **1.600 blok ve 32 cisimli sahne** 5 puanın içine girer; 100, 300, 500 blok ve 200 cisimli sahne girmez. 200 cisimli sahne ilk basamağı tek başına tutar (eşik 0,005; taze %98,33 / %77,48, test %97,99 / %69,81; liste 3.212 yüz).
- **100 bloklu şehir** eğitimde yoktur (K122): `buyuk-w003-s1` onu önceki eğitimlerinden bilir, özet biçimli model hiç görmedi; ilk eğitimden devama değişmez. K129 ile durma koşuluna girmez.
- **Üçüncü eğitim** `ozet64-w003-s1-d3` (K129; tohum 3, 3.556 s): kayıp iner (karışık sahnede 0,199), şehirler ilerlemez. Testte en kötü %5: 100 blok %62,0, 300 %66,7, 500 %65,5, 1.600 %64,0, 32 cisim %90,1 (`buyuk-w003-s1`'i geçer), 200 cisim %77,8; tazede 1.600 blok %68,7. Durma ölçüsünde en iyisi `-d2`'dir.
- **İş değişmez:** 1.600 blokta ortanca 2,45 milyar işlem (%95 6,40); uzak bakışın eğitim adımı 56–58 ms. WGSL: eşlik okumada 360/360, listede 358/360 (ayrılan iki listede bir yüzün logiti eşiğe 1,3·10⁻⁵ yakın); pencerede 4.000 blokta 11,3 ms, doğru alan %99,63 (okunan 18.367 yüz, tavan); 6.400 blokta 14,6 ms, %99,91.

### 9.13 Boyu taşıyan girdiler (T3.4u1)

`buyuk-w003-s1`, eğitimsiz (`okuyan-model-olcek.md` "6."; git dışındaki `data/scripts/reader_size.py`; günlük `data/logs/okuyan-boy-tanisi.log`). Kayıtlı 1.600 bloklu iki test şehrinin her 5. görüşü (120) ve puanlama kümesinin 6.400 bloklu şehrinin her 5. görüşü (60; hepsi sokak bakışı). Her koşuda bir girdi en büyük eğitim şehrinin (1.600 blok) aralığına çekilir; doğru alan eşik 0,01'de (pencerenin eşiği); en olası karar.

| 6.400 blok, koşu | Okunan üçgen | Tur | Okunan alan / en kötü %5 | Doğru alan / en kötü %5 | Liste / görünen yüz |
|---|---:|---:|---|---|---:|
| Değişmeden | %12,1 | 1,00 | %97,35 / %73,79 | %96,71 / %67,68 | 94,7 |
| Sayımlar sınırda (19.212, 9.606, 1.601) | %12,5 | 1,00 | %98,32 / %74,81 | %98,22 / %74,81 | 99,5 |
| Sıra numaraları ölçekli (× 1/4) | %18,0 | 1,00 | %93,99 / %54,65 | %67,83 / %5,20 | 131,8 |
| Yer 19.212'lik kesitlerle | %12,5 | 1,00 | %94,77 / %58,24 | %94,53 / %58,13 | 98,5 |
| Üçü birden | %19,0 | 1,03 | %97,33 / %77,05 | %85,90 / %13,92 | 139,7 |

- **1.600 blokta her koşu değişmeyenle aynıdır** (kontrol): okunan %18,62, doğru alan %97,54 / %63,64.
- **Sayımlar boyun bir kısmını taşır:** sınıra çekilince doğru alan 1,5 puan artar, okunan pay değişmez.
- **Sıra numaraları ve yer aralık dışı girdi gibi davranmaz:** ölçeklemek ya da sarmak kötüleştirir; model onları göreli konum olarak kullanır.
- **Tavana dek okumayı bu veri sınamaz.** Kayıtlı 6.400 bloklu şehrin görüşleri sokak bakışıdır; model orada %12 okur. Tavana dek okuma pencerede alçak uçuşta görüldü (`okuyan-model-cikarim.md` "6."); o pozların kaydı yoktur, büyük şehrin yeni tet ağı pozları hazırlanmaz (K126).

### 9.14 Özet biçiminin eksiği nerede (T3.4s; eğitimsiz tanı)

Kullanıcının yönü (2026-12-01; K130): şehirde görülen sorun genelleştirilir, model tanılanır. `buyuk-w003-s1`, `ozet64-w003-s1-d2` ve `-d3`; sabit test ve puanlama kümesinin `clutter200`'ü; en olası karar. Günlükler `data/logs/okuyan-tani-istek.log`, `okuyan-tani-bitirme.log`; betikler `data/scripts/reader_rank.py`, `reader_debug.py` (git dışında).

**İlk geçişte isteğin sıralaması** (notun istek olasılıklarıyla üçgenlerin en olası kesri okunsaydı bulunacak görünen alan; en kötü %5; `buyuk-w003-s1` / `-d2`).

| Okunan kesir | `city300` | `city500` | `city1600` | `clutter` | `clutter200` |
|---|---|---|---|---|---|
| 0,10 | %42,9 / %47,0 | %42,2 / %47,7 | %37,4 / %45,2 | %45,7 / %46,5 | %36,4 / %48,0 |
| 0,20 | %66,3 / %69,6 | %66,3 / %70,7 | %59,9 / %67,9 | %65,6 / %66,3 | %58,5 / %65,7 |
| 0,30 | %83,5 / %85,1 | %83,7 / %86,0 | %77,4 / %83,9 | %78,3 / %78,4 | %76,9 / %74,9 |

- **Özet biçimi neyi okuyacağını eskisi kadar iyi, çoğu hücrede daha iyi sıralar.** "64 özet büyük sahnede kaba kalır" varsayımı ilk geçişin sıralaması için tutmaz.

**Okunan miktar ve sürdürme** (`-d2`'nin en kötü %5 görüşleri, her hücrede 30; "sürdürülen": bitirme kararı hiç alınmaz, model yeni bir şey okumayana ya da adımlar bitene dek okur).

| Hücre | Bakış | `-d2`: okunan alan / üçgen | `buyuk-w003-s1`: alan / üçgen | `-d2` sürdürülen: alan / üçgen | `buyuk-w003-s1` sürdürülen: alan / üçgen |
|---|---|---|---|---|---|
| `city300` | 28 sokak | %74,5 / %5,9 | %99,9 / %7,8 | %97,7 / %14,0 | %99,9 / %15,6 |
| `city500` | 24 sokak | %73,8 / %5,1 | %98,9 / %8,2 | %98,1 / %11,6 | %99,9 / %16,7 |
| `city1600` | 24 sokak | %69,9 / %3,3 | %89,6 / %6,4 | %85,7 / %6,3 | %98,4 / %12,8 |
| `clutter` | 24 gezinti | %82,2 / %15,7 | %89,0 / %18,8 | %90,6 / %22,5 | %98,8 / %28,1 |
| `clutter200` | 18 gezinti | %78,3 / %21,3 | %93,7 / %22,2 | %96,5 / %23,7 | %99,5 / %24,5 |

- **Sorun şehre özgü değildir.** Her hücrede en kötü görüşler uzakta çok sayıda küçük görünen yüzün olduğu bakışlardır (şehirde sokak boyunca, karışık sahnede gezinti).
- **Bu görüşlerde model az okur ve ilk geçişte bitirir:** okuduğu üçgen eski modelinkinin yarısı ile beşte dördü arasıdır; iki model de çoğunlukla bir geçişte biter. Bütün görüşlerde okunan pay da biraz düşüktür (1.600 blokta %15,6'ya karşı %18,0).
- **Sürdürülünce açık çoğu hücrede kapanır;** 1.600 blokta kapanmaz (%85,7; eski model %98,4). En büyük sahnede sonraki turların istekleri de daha az isabetlidir.
- **Okuma** (Claude'un; sınanmadı): 64 özet, uzaktaki bir yüzün önünün açık olup olmadığını taşımaya yetmez; model emin olamayınca istemez ve bunun yetmediğini anlamaz. Sahne büyüdükçe belirginleşir.

9.15 ve sonrası `okuyan-model-olcumleri-2.md`'dedir.
