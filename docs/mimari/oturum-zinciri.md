# Oturumlu eğitimin zinciri (T3.4j)

Tür T (T3.4j, T3.4l; K87, K95, K98, K100, K105, K106). Oturum başına bir satır ve oturumun ölçümleri: süre, basamaklar, eşlik, önceki modelle karşılaştırma (K98). Tasarım, komutlar ve süre tahmini `oturumlu-egitim.md`'dedir; düzeni `docs/kurallar.md` "6."dadır, görevin kaydı `arsiv/gorevler/T3.4j.md`'dedir. Zincir K87 ile kapandı ("Zincirin sonucu"); kapasite tanısı T3.4l'dir. Model tek komutla yeniden üretilmez, zincir buradan oynatılır.

Ölçüm makinesi (K3), RTX 3060, Vulkan. Puanların dökümleri git'in dışındaki `data/scores/`'ta, koşuların günlükleri `data/logs/`'tadır.

| Oturum | Devam | Veri (karma) | Tur | Tahmin / bütçe / ölçülen | Eşik | Not |
|---|---|---|---:|---|---:|---|
| 0 | – | T3.4a | – | – | 0,453 | `iki-yuzlu-yerel-32`; yanında `temel-yerel-32` (0,917) |
| 1 | sıfırdan | `train` `1dd256791b2cffc8`, `fresh` `17508a6cdcc46c27` | 30 | 3.519 / 3.834 / 3.490 s (−%0,8) | 0,583 | `yuz-o1`; eşlik tutar; belirgin iyileşme (K100) |
| 2 | `yuz-o1` | `train` `e79f940f72ecb93d`, `fresh` `65358184a0e419f9` | 10 | 1.166 / 1.215 / 1.150 s (−%1,4) | 0,348 | `yuz-o2`; eşlik tutar; belirgin iyileşme yok (+1,07 puan) |
| 3 | `yuz-o2` | `train` `4e9ad6830d0cca2a`, `fresh` `fbb19444ef784646` | 10 | 1.154 / 1.199 / 1.152 s (−%0,2) | 0,605 | `yuz-o3`; eşlik bir yüzle tutmaz (K105); belirgin iyileşme yok (+0,01 puan) |

**Oturum 0** (WGSL, `--infer --all`; ilk basamağın eşiği; ortalama / en kötü %5; liste / aday; GPU geçişi ortanca / %95 ms, GPU boşken):

| Hücre | İki yüzlü yerel | Liste | Aday | GPU ms | Temel yerel | Liste | GPU ms |
|---|---|---:|---:|---|---|---:|---|
| `city100` | %99,50 / %94,00 | 0,274 | 236 | 0,87 / 1,18 | %94,24 / %52,96 | 0,410 | 0,80 / 1,03 |
| `city300` | %98,48 / %85,22 | 0,252 | 666 | 1,14 / 1,76 | %91,80 / %31,32 | 0,304 | 0,96 / 1,30 |
| `city500` | %97,66 / %77,26 | 0,219 | 1.147 | 1,33 / 2,42 | %90,61 / %30,16 | 0,256 | 1,10 / 1,54 |
| `city1600` | %92,73 / %42,96 | 0,146 | 3.364 | 2,15 / 7,39 | %85,73 / %16,89 | 0,154 | 1,35 / 4,10 |
| `clutter` | %99,02 / %90,42 | 0,212 | 572 | 1,16 / 1,72 | %95,24 / %67,53 | 0,296 | 0,92 / 1,29 |
| `city6400` (puanlama) | %99,95 / %99,19 | 0,023 | 8.828 | 4,38 / 23,9 | %93,66 / %59,62 | 0,011 | 1,68 / 6,71 |
| `city25600` (puanlama) | %99,99 / %99,87 | 0,047 | 43.073 | 55,9 / 188 | %88,22 / %37,61 | 0,006 | 13,3 / 35,6 |
| `clutter200` (puanlama) | %97,59 / %83,22 | 0,160 | 3.290 | 2,17 / 7,69 | %90,92 / %57,19 | 0,184 | 1,42 / 4,13 |

- İki yüzlü model ilk basamağı `city1600`'de tutmaz (en kötü %5 %43): yeni bakış türleri (uzaktan, alçak uçuş) eğitiminde yoktu. İkinci basamakta %97,71 / %75,46, üçüncüde %99,92 / %98,48'dir.
- İlk oturumun karşılaştırılacağı sayı hücrelerin en kötü %5'lerinin en küçüğüdür: %42,96 (K98'in eşit uzunluktaki listesiyle).
- Puanların dökümü git'in dışındaki `data/scores/`'tadır.

**Oturum 1** (`models/yuz-o1`; açıklıkla sınırlanan süzgeç, zor örnekler, 30 tur; WGSL, kendi eşikleri 0,583 / 0,291 / 0,0259; ortalama / en kötü %5; GPU boşken):

| Hücre | İlk basamak | Liste | Aday | GPU ms | İkinci basamak | Üçüncü basamak |
|---|---|---:|---:|---|---|---|
| `city100` | %99,46 / %94,02 | 0,579 | 101 | 0,80 / 1,05 | %99,86 / %98,39 | %99,99 / %99,87 |
| `city300` | %99,39 / %95,63 | 0,535 | 290 | 0,93 / 1,30 | %99,81 / %98,39 | %99,98 / %99,68 |
| `city500` | %99,15 / %92,21 | 0,503 | 496 | 1,10 / 1,52 | %99,61 / %94,50 | %100,00 / %99,91 |
| `city1600` | %99,20 / %95,75 | 0,478 | 1.473 | 1,35 / 4,12 | %99,77 / %98,03 | %99,99 / %99,81 |
| `clutter` | %98,22 / %85,91 | 0,247 | 417 | 1,07 / 1,52 | %99,26 / %91,47 | %99,92 / %98,51 |
| `city6400` (puanlama) | %98,90 / %90,26 | 0,010 | 2.926 | 1,66 / 6,81 | %99,42 / %93,30 | %99,92 / %98,58 |
| `city25600` (puanlama) | %98,85 / %91,90 | 0,005 | 14.326 | 13,4 / 35,7 | %99,46 / %95,20 | %99,88 / %97,83 |
| `clutter200` (puanlama) | %96,08 / %81,34 | 0,172 | 2.366 | 1,76 / 5,39 | %98,41 / %88,04 | %99,71 / %95,68 |

- **Üç basamak sekiz hücrede de tutar** (K59, K73), yalnız puanlayan hücrelerde de: eşik büyük şehre ve çok cisimli sahneye taşınır. Oturum 0'ın modeli ilk basamağı `city1600`'de tutmuyordu (%43).
- **Eşlik tutar** (K95). Sabit testin 3.000 görüşünde aday kümeleri aynıdır, kutuların bitleri 1.666.116 adayın hepsinde aynıdır, üç basamağın listelerinde tek yanda kalan yüz yoktur; puan farkı en çok 1,6·10⁻⁵.
- **Sorgu.** Şehirde adaylar öndeki yüzlerdir: 25.600 blokta GPU geçişi 55,9 / 188 ms'den 13,4 / 35,7 ms'ye iner (`temel-yerel-32` 13,3 / 35,6).
- **Eğitim aracının satırları** (PyTorch, ilk basamak): eğitimde hücrelerin en kötü %5'i %92,6–97,6, taze sahnelerde %78,6–95,5, testte %85,9–95,8. En zayıf hücre üç bölünmede de `clutter`'dır; eğitimle taze arasındaki fark oradadır (%92,6 ve %78,6).

**Oturum 0'a karşı** (K98; `compare.py`). Eşit uzunlukta liste: 4.200 görüşte 1.637.007 yüz; `yuz-o1`'in karşılaştırma eşiği 0,0661.

| Hücre | En kötü %5: önceki | yeni | Fark (puan) | Liste, yüz / görüş: önceki | yeni | Görünen yüz / görüş | Yeni, hücrenin kendi uzunluğunda |
|---|---:|---:|---:|---:|---:|---:|---:|
| `city100` | %94,00 | %99,44 | +5,44 | 64,7 | 70,0 | 59,7 | %98,54 |
| `city300` | %85,22 | %99,48 | +14,26 | 167,8 | 194,6 | 161,6 | %98,04 |
| `city500` | %77,26 | %99,70 | +22,44 | 250,8 | 315,2 | 258,9 | %92,25 |
| `city1600` | %42,96 | %99,58 | +56,62 | 491,4 | 900,9 | 715,5 | %79,26 |
| `clutter` | %90,42 | %96,45 | +6,03 | 121,1 | 188,1 | 116,7 | %89,71 |
| `city6400` | %99,19 | %96,94 | −2,25 | 207,1 | 53,9 | 31,9 | %99,98 |
| `city25600` | %99,87 | %96,89 | −2,98 | 2.005,7 | 169,2 | 49,0 | %100,00 |
| `clutter200` | %83,22 | %94,23 | +11,01 | 526,3 | 947,9 | 516,1 | %86,27 |

- **Kuralın harfiyle belirgin iyileşme yok.** En kötü %5'lerin en küçüğü %42,96'dan %94,23'e çıkar (+51,27 puan; 2 isteniyor). İki puanlama şehri 2,25 ve 2,98 puan düşer; 1 puana izin var.
- **Düşüşün nedeni listenin hücrelere dağılımıdır.** Önceki model (iki yüzlü süzgeç) 25.600 blokta görüş başına 2.006 yüz listeler, görünen 49'dur (kesinlik %2); 6.400 blokta 207'ye karşı 32 (%13,5). Listesinin %41'i bu iki şehirdedir. Yeni model aynı toplamla orada 169 ve 54 yüz listeler, kalanını önceki modelin zayıf olduğu hücrelere harcar.
- **Hücrenin kendi uzunluğuyla** (tanı; K98'in ölçüsü tek eşiktir) yeni modelin listesi her hücrede öncekininki kadardır: iki şehirde %99,98 ve %100,00'dır. Bu ölçüyle en küçük %42,96'dan %79,26'ya çıkar, en büyük düşüş 0,71 puandır (`clutter`).
- **Örneklem gürültüsü** (hücrenin görüşleri yerine koyarak yeniden çekildi, 2.000 çekim): farkın sapması 0,9–2,5 puandır. İki şehirdeki düşüş gürültü değildir: çekimlerin %89'unda ve %99,9'unda 1 puanı aşar.
- **Karar** (K100). Oturum belirgin iyileşme sayılır: karşılaştırılan iki modelin aday süzgeci ayrıdır, düşüş önceki modelin iki şehirdeki uzun listesindendir. İstisna yalnız bu karşılaştırmanındır; kural değişmez, sonraki oturumlarda aynen uygulanır.

**Zor örnekler** (K96; sabit test ve puanlama, her model kendi eşiğinde). Puanlayanın (`iki-yuzlu-yerel-32`) en zor bulduğu %5'lik görüşlerde kaçan alan:

| Hücre | Puanlayan | `yuz-o1` | | Hücre | Puanlayan | `yuz-o1` |
|---|---:|---:|---|---|---:|---:|
| `city100` | %6,0 | %1,1 | | `clutter` | %9,6 | %6,4 |
| `city300` | %14,8 | %0,6 | | `city6400` | %0,8 | %3,3 |
| `city500` | %22,7 | %0,2 | | `city25600` | %0,1 | %2,9 |
| `city1600` | %57,0 | %0,4 | | `clutter200` | %16,8 | %9,8 |

- Puanlayanın %10'dan çok kaçırdığı 208 görüşün 12'sinde yeni model de %10'dan çok kaçırır (`clutter200` 9, `clutter` 2, `city300` 1). İki büyük şehirde puanlayanın zor görüşü yoktur (listesi uzundur); yeni modelin oradaki payı kendi kısa listesinindir.
- Eğitim görüşlerinde (puanlayanın ağırlık verdiği 28.800 görüş; yeni model onlarla eğitildi) puanlayanın en zor %5'inde kaçan alan hücrelere göre %4,1–59,0'dan %0,1–1,5'e iner; %10'dan çok kaçırdığı 1.332 görüşün 8'inde yeni model de %10'dan çok kaçırır.
- Seçimin tek başına etkisi ayrılmaz: aynı eğitimde süzgeç, veri ve bakış türleri de değişti (K96).

**Pencerede** (`--measure-frame <blok> --layout apart-floor --gap e0.01 --model models/yuz-o1 --ai-view model`; gezinme evresinin yürüyüşü, bir koşu; `yapay-zeka-gorusu.md` "9.3"ün ölçümü):

| Şehir | Yürüyüşün kareleri | Kare ms: ortanca / %95 / %99 | Modelin geçişi ms: ortanca / %95 | Aday: ortanca / en çok | Kesin görüş ms: ortanca / %95 |
|---|---:|---|---|---|---|
| 100 | 2.393 | 1,20 / 1,64 / 1,89 | 1,04 / 1,41 | 24 / 303 | 0,37 / 1,66 |
| 1.600 | 2.183 | 1,30 / 1,82 / 2,24 | 1,14 / 1,53 | 399 / 4.803 | 2,73 / 13,30 |
| 6.400 | 698 | 4,40 / 5,21 / 5,98 | 4,21 / 4,88 | 4.305 / 19.209 | 0,12 / 27,77 |

- Adaylar ve süre `temel-yerel-32`'ninkidir (6.400 blokta 2,91 / 4,63 / 4,93 ms, ortanca 2.840 adayla; göz her koşuda başka yerde durur); iki yüzlü yerel model 8,32 / 14,23 / 15,32 ms'ydi.
- Pencere sahnenin yerini modelin planından yazar: `clutter-1000501` (32 cisim, 8 içbükey) "eğitim sahnesi"dir; o sahnenin bir eğitim görüşünde 1.395 aday, liste 194, doğru alan %98,04.

**Piksel altı görünen alan** (ölçüm; oturum 1'in verisi, 38.400 görüş; 1920 × 1080'de bir piksel ekranın 4,8·10⁻⁷'sidir):

| Hücre | Piksel altı yüzü olan görüş | Görünen yüzlerde payı | 1/16 pikselin altı | Görünen alanda payı | Puanın ortancası (taze) | Listelenen (ilk basamak) | Öbür görünen yüzler: ortanca | listelenen |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `city100` | %17 | %0,41 | %0,09 | 6·10⁻⁸ | 0,55 | %47 | 1,00 | %94 |
| `city300` | %34 | %0,85 | %0,18 | 3·10⁻⁷ | 0,57 | %48 | 1,00 | %93 |
| `city500` | %41 | %1,13 | %0,24 | 7·10⁻⁷ | 0,62 | %53 | 1,00 | %93 |
| `city1600` | %53 | %2,35 | %0,46 | 4·10⁻⁶ | 0,73 | %64 | 1,00 | %94 |
| `clutter` | %51 | %2,99 | %0,91 | 9·10⁻⁷ | 0,25 | %19 | 0,98 | %81 |

- Piksel altı yüzler görünen yüzlerin %0,4–3'üdür, görünen alanın milyonda birkaçından azıdır: K73'ün doğruluğunu değiştirmez. Model bu yüzlerde kararsızdır (puanın ortancası 0,25–0,73); kayıptaki ağırlıkları öbür küçük görünen yüzlerinkidir (2 + 100 · alan ≈ 2).
- Etiket ve kayıp değişmedi; değişiklik önerilmiyor (`docs/fikirler.md`).

**Oturum 2** (`models/yuz-o2`, T3.4j4; `yuz-o1`'den 10 tur, puanlayan `yuz-o1`; WGSL, kendi eşikleri 0,348 / 0,0654 / 0,0090; ortalama / en kötü %5; adaylar oturum 1'inkidir):

| Hücre | İlk basamak | Liste | GPU ms | İkinci basamak | Üçüncü basamak |
|---|---|---:|---|---|---|
| `city100` | %99,90 / %98,63 | 0,642 | 0,80 / 1,06 | %99,98 / %99,63 | %100,00 / %99,99 |
| `city300` | %99,88 / %98,67 | 0,611 | 0,96 / 1,30 | %99,99 / %99,87 | %100,00 / %100,00 |
| `city500` | %99,87 / %98,60 | 0,576 | 1,09 / 1,51 | %99,99 / %99,91 | %100,00 / %99,98 |
| `city1600` | %99,82 / %98,14 | 0,542 | 1,35 / 4,05 | %99,98 / %99,71 | %100,00 / %99,99 |
| `clutter` | %99,35 / %92,74 | 0,313 | 1,07 / 1,50 | %99,88 / %97,90 | %99,99 / %99,85 |
| `city6400` | %99,72 / %96,91 | 0,013 | 1,64 / 6,81 | %99,94 / %98,96 | %99,99 / %99,84 |
| `city25600` | %99,73 / %96,88 | 0,007 | 13,7 / 35,8 | %99,93 / %98,69 | %100,00 / %99,93 |
| `clutter200` | %98,79 / %91,43 | 0,258 | 1,76 / 5,37 | %99,81 / %97,73 | %99,97 / %99,39 |

- Üç basamak sekiz hücrede tutar; eşlik tutar (aday kümeleri ve kutuların bitleri aynı, tek yanda kalan yüz yok, puan farkı en çok 1,2·10⁻⁵).
- **Süre.** Tur 114–118 s (ortalama 115 s); uyarı yok. Duvar saati 21,8 dk. Sonraki oturumun katsayıları 0,986 katıdır: a = 4,42 ns, b = 0,424 ms.
- **Eğitim aracının satırları** (PyTorch, ilk basamak): en kötü %5 eğitimde %96,5–99,1, tazede %85,9–98,7, testte %92,7–98,7; en zayıf hücre üçünde de `clutter`. Eşik inince liste uzadı (testte `clutter`'da adayların 0,247'sinden 0,313'üne); eşiği yine `clutter`'ın taze sahneleri bağlar, şehir hücreleri kenardan uzaktır (`oturumlu-egitim.md` "13.").

**Oturum 1'e karşı** (K98; eşit uzunlukta liste 4.200 görüşte 1.038.664 yüz, `yuz-o2`'nin karşılaştırma eşiği 0,613; sapma `noise.py`'nin 2.000 çekimidir):

| Hücre | En kötü %5: önceki | yeni | Fark (puan) | Farkın sapması |
|---|---:|---:|---:|---:|
| `city100` | %94,02 | %95,23 | +1,22 | 1,20 |
| `city300` | %95,63 | %97,13 | +1,49 | 0,68 |
| `city500` | %92,21 | %96,91 | +4,70 | 3,33 |
| `city1600` | %95,75 | %95,91 | +0,16 | 0,98 |
| `clutter` | %85,91 | %86,66 | +0,75 | 2,65 |
| `city6400` | %90,26 | %93,44 | +3,18 | 1,11 |
| `city25600` | %91,90 | %92,74 | +0,83 | 1,82 |
| `clutter200` | %81,34 | %82,41 | +1,07 | 1,55 |

- **Belirgin iyileşme yok.** En kötü %5'lerin en küçüğü (`clutter200`) +1,07 puan artar (2 isteniyor); hiçbir hücre düşmez. Bütün hücreler yükselir, ama en zayıf hücrenin artışı gürültünün içindedir. Kural "bir oturum daha"dır (K87); oturum 3 `yuz-o2`'den sürer (kötüleşme yok).
- **Zor örnekler.** Puanlayanın en zor %5'inde kaçan alan sabit test ve puanlamada %4,3–18,7'den %0,8–6,8'e, eğitim görüşlerinde %5,5–37,8'den %0,4–0,9'a iner. Puanlayanın %10'dan çok kaçırdığı 83 sabit görüşün 12'sinde yeni model de kaçırır (`clutter200` 7, `clutter` 4, `city25600` 1); eğitimde 1.046'nın 15'inde.

**Oturum 3** (`models/yuz-o3`, T3.4j5; `yuz-o2`'den 10 tur, puanlayan `yuz-o2`; WGSL, kendi eşikleri 0,605 / 0,305 / 0,0757; ortalama / en kötü %5):

| Hücre | İlk basamak | Liste | GPU ms | İkinci basamak | Üçüncü basamak |
|---|---|---:|---|---|---|
| `city100` | %99,39 / %92,95 | 0,568 | 0,80 / 1,00 | %99,81 / %97,21 | %99,98 / %99,55 |
| `city300` | %99,40 / %95,94 | 0,522 | 0,92 / 1,30 | %99,81 / %98,28 | %99,99 / %99,80 |
| `city500` | %99,07 / %92,57 | 0,485 | 1,10 / 1,51 | %99,65 / %95,15 | %99,99 / %99,82 |
| `city1600` | %99,05 / %95,09 | 0,448 | 1,35 / 4,08 | %99,72 / %97,46 | %99,93 / %98,74 |
| `clutter` | %97,62 / %79,26 | 0,232 | 1,05 / 1,50 | %99,11 / %91,50 | %99,84 / %97,46 |
| `city6400` | %99,25 / %92,73 | 0,009 | 1,65 / 6,80 | %99,65 / %95,46 | %99,95 / %99,15 |
| `city25600` | %99,28 / %93,51 | 0,003 | 13,3 / 35,9 | %99,77 / %96,99 | %99,91 / %98,33 |
| `clutter200` | %95,75 / %77,53 | 0,162 | 1,75 / 5,37 | %98,45 / %89,34 | %99,77 / %97,23 |

- Üç basamak sekiz hücrede tutar. Eşik yeniden yükseldi (0,348 → 0,605), liste kısaldı; eşiği yine `clutter`'ın taze sahneleri bağlar.
- **Eşlik bir yüzle tutmaz** (K95, K105). Aday kümeleri ve kutuların bitleri aynıdır. İlk basamakta `city1600`'de bir yüzün puanı PyTorch'ta eşiğin 6,3·10⁻⁷ üstünde, GPU'da 6,3·10⁻⁷ altındadır (iki yanın farkı 1,25·10⁻⁶; bütün adaylarda en çok 1,7·10⁻⁵). `oturumlu-egitim.md` "8."in kalan riskidir. Testin puanları eşiğin çevresinde birim başına ~6·10⁵ yoğunluktadır, iki yanın farkı ortalama ~3·10⁻⁷: basamak başına ~0,2 yüz beklenir (tahmin); oturum 1 ve 2'de 0'dı.
- **Süre.** Tur 114–116 s; uyarı yok. Puanlayanın geçişi 85 s; veri 25,3 dk.
- **Eğitim aracının satırları** (PyTorch, ilk basamak): en kötü %5 eğitimde %89,7–96,7, tazede %79,3–95,8, testte %79,3–95,9. Aynı eşikte `clutter`'ın eğitim görüşleri %89,7, taze görüşleri %79,3'tür; şehirlerde fark 0–3 puandır.

**Oturum 2'ye karşı** (K98; eşit uzunlukta liste 4.200 görüşte 1.280.465 yüz, `yuz-o3`'ün karşılaştırma eşiği 0,243):

| Hücre | En kötü %5: önceki | yeni | Fark (puan) | Farkın sapması |
|---|---:|---:|---:|---:|
| `city100` | %98,63 | %98,39 | −0,24 | 0,26 |
| `city300` | %98,67 | %98,84 | +0,16 | 0,30 |
| `city500` | %98,60 | %95,41 | −3,20 | 3,38 |
| `city1600` | %98,14 | %97,87 | −0,26 | 0,42 |
| `clutter` | %92,74 | %92,88 | +0,14 | 0,81 |
| `city6400` | %96,91 | %96,51 | −0,39 | 0,86 |
| `city25600` | %96,88 | %97,31 | +0,43 | 0,35 |
| `clutter200` | %91,43 | %91,45 | +0,01 | 1,24 |

- **Belirgin iyileşme yok.** En kötü %5'lerin en küçüğü (`clutter200`) +0,01 puan; `city500` 3,20 puan düşer (sapması 3,38: birkaç zor görüş; çekimlerin %64'ünde düşüş 1 puanı aşar). Önceki model (`yuz-o2`) kendi eşiğinde uzun listelidir: karşılaştırma bütün hücrelerde %91–99'luk bölgededir.

**Zincirin sonucu** (K87, K105, K106). İki oturum üst üste (2 ve 3) belirgin iyileşme yok: bugünkü altyapı yanlış sayılır, T3.4j kapanır.

- Oturum 1 büyük sıçramadır (açıklıkla sınırlanan süzgeç, yeni bakış türleri, yeni veri): en kötü %5'lerin en küçüğü %42,96'dan %94,23'e. Oturum 2 bütün hücreleri yükseltir (+0,16 ile +4,70), en zayıf hücreyi +1,07; oturum 3 gürültünün içinde düzdür.
- **En iyi model `yuz-o2`'dir:** eşliği tutar, oturum 1'i her hücrede geçer, oturum 3 onu geçmez. Sonraki işlerin modeli odur (K105).
- **Sınır karışık cisimlerdedir** (`clutter`, `clutter200`; şehirler %95–99). Karışıkta eğitimle taze sahneler arasında 10 puan vardır, şehirde 0–3. Sınırın kapasite mi (model küçük) bilgi mi (öznitelikler yetmez) olduğu ayrılmadı; yeni altyapıdan önce tek değişkenli tanı yapılır (T3.4l, K106).

## Kapasite tanısı (T3.4l, K106)

`models/yuz-5-katman-o1`: `yuz-o1`'in verisi, tohumu ve tarifi (oturum 1, sıfırdan, 30 tur, aynı zor örnekler), yalnız 5 katman (3 yerine) ve çift bütçesi 9,6 milyon. 172.929 parametre (`yuz-o1` 105.985). Eğitim 5.363 s (öngörü 5.741 s); son kayıp 0,0994 (`yuz-o1` 0,1206). Eşikler 0,312 / 0,160 / 0,0297. Eşlik tutar: aday kümeleri ve kutular aynı, tek yanda kalan yüz yok, puan farkı en çok 1,5·10⁻⁵.

**`yuz-o1`'e karşı, aynı uzunlukta liste** (K98; her bölünme kendi içinde, `compare.py`):

| Hücre | Eğitim görüşleri | Taze görüşler | Test ve puanlama | Farkın sapması (test) |
|---|---:|---:|---:|---:|
| `city100` | +0,29 | +1,00 | +1,39 | 1,78 |
| `city300` | −0,11 | −2,06 | +0,34 | 0,71 |
| `city500` | +1,06 | −0,39 | +0,06 | 0,89 |
| `city1600` | +1,17 | +0,26 | −0,42 | 0,83 |
| `clutter` | +0,66 | −1,50 | −5,54 | 4,49 |
| `city6400` | – | – | +3,72 | 1,31 |
| `city25600` | – | – | +3,84 | 1,49 |
| `clutter200` | – | – | −13,26 | 4,44 |

- Sayılar en kötü %5'in farkıdır (puan). Testte en küçük en kötü %5 %81,34'ten %68,07'ye düşer (`clutter200`; 2.000 çekimin hepsinde 1 puandan çok). `yuz-o2`'ye karşı da `clutter` −7,34, `clutter200` −7,23.
- Kendi eşiklerinde üçüncü basamak `clutter`'da (%99,69 / %94,48) ve `clutter200`'de (%99,63 / %94,67) tutmaz; öbür hücrelerde üç basamak tutar.
- **Sorgu** (GPU boşken, ortanca / %95): 25.600 blokta 21,4 / 58,4 ms (3 katman 13,3 / 35,9), 6.400 blokta 2,50 / 11,1 ms. K92'nin 48 ms'i ortancada tutar.

**Okuma.** Kayıp %18 düşer, ama aynı uzunlukta listeler eğitim görüşlerinde de ancak 0–1 puan iyileşir; taze ve test sahnelerinde karışık cisimler kötüleşir, kötüleşme cisim çoğaldıkça büyür (`clutter200`). Şehirler yerinde kalır, büyük puanlama şehirleri 4 puan iyileşir. Sınır kapasite değildir: model büyüdükçe karışık sahneleri ezberler. Sınır karışık sahnelerde sahneden sahneye genellemededir (veri çeşitliliği ya da öznitelikler). Yeni altyapının seçimi kullanıcınındır (K106).

## Çeşitlilik tanısı (T3.4m, K107)

Yalnız karışık cisimler, sıfırdan, `yuz-o1`'in tarifi (açıklıkla süzgeç, yerel dikkat, 30 tur), zor örneksiz. Aynı görüş sayısıyla iki veri: **A** 32 sahne × 600 poz (`data/diversity/a`, oturum numarası 801), **B** 96 sahne × 200 poz (802); ikisinde de eğitim 14.400, taze 4.800 görüş. Her kol iki tohumla (1, 2): `models/cesitlilik-a`, `-b`, `-a-t2`, `-b-t2`. Tur ~33 s, eğitim 977–998 s. Sınama sabit testin ve puanlamanın karışık sahneleridir (`data/diversity/fixed`; kayıtları sabit sahnelerinkiyle bayt bayt aynı). Dört modelde de eşlik tutar.

**Aynı uzunlukta liste** (K98; önceki model kendi eşiğinde; en kötü %5'in farkı, puan):

| Tohum | Önceki → yeni | `clutter` | `clutter200` |
|---|---|---:|---:|
| 1 | A → B | −2,75 | −4,90 |
| 1 | B → A | +0,33 | +2,88 |
| 2 | A → B | +3,86 | −9,06 |
| 2 | B → A | −0,80 | +10,04 |
| 1 → 2 | A → A | −1,61 | −0,75 |
| 1 → 2 | B → B | −0,34 | +1,61 |

- Eşikler tohuma göre çok oynar (A 0,061 ve 0,626, B 0,584 ve 0,430); karşılaştırma bu yüzden aynı uzunluktaki listeyledir.
- Kendi eşiklerinde eğitim ile taze görüşler arasındaki fark dört modelde de 10–15 puandır (eğitim %95–99,7, taze %82–89).

**Okuma.** Sabit görüş sayısında sahneleri üç katına çıkarıp pozları üçte birine indirmek zayıf hücreleri iyileştirmez. `clutter200`'de (eğitimdekinin altı katı cisim) iki tohumda da kötüleştirir, `clutter`'da tohuma göre iki yöne oynar. Aynı kolun iki tohumu en kötü %5'te 1,6 puana kadar ayrılır: K98'in 2 puanlık eşiğine yakındır, oturumların karşılaştırması tek eğitimlidir. T3.4l'yle birlikte: kapasite de sahne çeşitliliği de sınır değildir; kalan açıklama özniteliklerdir (bilgi). Yeni altyapı kullanıcıya soruldu (S75); kararı K110–K112'dir.
