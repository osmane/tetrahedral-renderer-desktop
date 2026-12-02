# Ölçüm tabanı: masaüstünün dayandığı sayılar

Tür S (K3, K7). Masaüstünün ölçüm tabanı: makine ve yöntem, görüşün işçilerle süreleri, bellek ve sahne boyu, beklenenler. Her sayının yanında türü yazılıdır: **ölçüldü** (masaüstünde, anılan görevde ya da belgede), **hesap** (ölçülenden oranla) ya da **tahmin** (ölçülmedi). Adım, yükleme, çizim karesi ve GPU belleği `kabuk.md` "10."da, büyük şehrin sınırları `buyuk-sehir.md`'dedir.

## 1. Makine ve yöntem

- **Makine** (K3). Ryzen 5 8600G (6 çekirdek, 12 iş parçacığı), 32 GB, RTX 3060.
- **Derleme.** Süreler release derlemenin süreleridir (K3).
- **Sahneler.** Şehir: parsel başına bir kutu; ayrık, zeminli ya da gömülü; zemin tek parça ya da karolu. Ayrık, zeminli düzen ayrık şehrin altına değmeyen bir zemin koyar (`sehir-zemini.md`, K55).
- **Sahne boyu** (K7). İlk evrelerde 10–20 bin üçgen: kutu başına 12 üçgenle ~800–1.600 kutuluk şehir (hesap; zemin ayrıca). Görüşün ve iş parçacığının ölçümleri çoğunlukla 200 kutudadır (~2.400 üçgen).

## 3. Bugünkü süreler

| İş | Süre | Derleme | Kaynak |
|---|---|---|---|
| Görüş, 200 kutu, yukarıdan, tek parça zeminli ve gömülü; 1 / 10 işçi | 0,98–1,30 / 0,70–1,13 s | Masaüstü | T1.4 (`arsiv/gorevler/T1.4.md`) |

- **Kare bütçesi.** Çekirdek karesinin bütçesi 50 ms'dir (20 kare/s): adımlar ve tek kameranın görüşü. Çizim karesi ayrıdır, bütçesi 16,7 ms'dir (60 kare/s; K7). Bütçeyi bugün büyük görüş aşar (B-2).
- Adımın, toplu yüklemenin ve çizim karesinin masaüstü süreleri `kabuk.md` "10."dadır; görüşün sonraki görevlerden sonraki süreleri "4."tedir.

## 4. İş parçacığı ölçümü

Kamera görüşünün kamaları ağı yalnız okur.

Masaüstünde, görüntüleyicinin işçilerinde (T1.1b, T1.1c; `--measure-core`, 2026-11-13, Dengeli güç planı; her evre üç görüşün en iyisi, bir saniyeyi aşan görüşte tek görüş). Kamalar ve düzenlemeler işçilerdedir; hızlanmalar tek işçiye göredir:

| Görüş | Tek işçi | Kamalar: 2 / 4 / 6 / 10 / 12 işçi | Düzenlemeler: 10 işçi | 10 işçide görüş | Görüş: 6 / 10 / 12 işçi | 10 işçide düzenlemelerin payı |
|---|---|---|---|---|---|---|
| Ayrık 200, köşe | 270 ms | 1,20 / 2,37 / 3,68 / 6,19 / 6,64 | 5,8 | 67,7 ms | 3,05 / 3,99 / 4,26 | %23 |
| Ayrık 200, sokak | 19,5 ms | 1,21 / 2,49 / 3,90 / 5,57 / 6,18 | 5,0 | 4,0 ms | 3,47 / 4,92 / 5,24 | %8 |
| Zeminli 200, köşe | 71,2 ms | 1,33 / 2,39 / 3,38 / 5,81 / 6,28 | 2,8 | 18,4 ms | 2,80 / 3,88 / 3,92 | %30 |
| Zeminli 200, sokak | 40,7 ms | 1,21 / 2,35 / 3,43 / 5,39 / 6,73 | 1,1 | 26,9 ms | 1,41 / 1,51 / 1,53 | %80 |
| Gömülü 200, köşe | 77,1 ms | 1,16 / 2,34 / 4,13 / 5,52 / 6,23 | 3,2 | 21,8 ms | 3,02 / 3,54 / 4,23 | %26 |
| Ayrık 800, köşe | 2,55 s | 1,28 / 2,65 / 3,89 / 6,63 / 7,37 | 5,9 | 479 ms | 3,39 / 5,33 / 5,76 | %14 |
| Ayrık 1.600, çatı | 393 ms | 1,26 / 2,48 / 3,80 / 6,46 / 7,11 | 5,0 | 68,8 ms | 3,58 / 5,71 / 6,18 | %4 |
| Ayrık 1.600, sokak | 823 ms | 1,23 / 2,47 / 3,64 / 6,27 / 6,96 | 4,4 | 138 ms | 3,57 / 5,96 / 6,60 | %2 |
| Ayrık 1.600, köşe | 9,43 s | 1,33 / 2,64 / 3,94 / 6,67 / 7,47 | 6,3 | 1,65 s | 3,64 / 5,73 / 6,33 | %8 |

- **Mantıksal işlemciler çift çift dolar.** 2, 4 ve 6 işçi kamaları 1,1–1,3, 2,2–2,7 ve 3,1–4,1 kat hızlandırır; 12 işçi 5,4–7,5 kat. Aynı çekirdeğin iki mantıksal işlemcisi birlikte ~1,2 kat verir: Windows bu planda iş parçacıklarını önce aynı çekirdeğin iki mantıksal işlemcisine koyuyor (tahmin; çekirdek park etme). Her görüşte yeniden açılan iş parçacıkları da aynı oranları verdi: havuzdan gelmez.
- **6 işçinin oranı koşudan koşuya** ayrık 200'ün köşesinde 3,48–3,85, zeminli 200'ün köşesinde 3,38–3,95'tir (yedi koşu). T1.1'in eşiği (3,5 kat) varsayılan 10 işçide okundu (K15).
- **Düzenlemeler** 10 işçide 1,1–6,3 kat hızlanır. Bir yüzün düzenlemesi bölünmez: zeminli sokakta 68 izli zeminin düzenlemesi tek işçide 21,5 ms sürer ve görüşün %80'idir. En çok kesilen yüz önce alınır (`ArrangementJob::weight`).
- **Kalan tek iş parçacığı.** 10 işçide taşkın ile bağ, etiket ve halka birlikte görüşün %6–39'udur; en büyüğü ayrık 200'ün köşesidir (5,7 + 20,8 ms). Çok hücreli görüşlerde "taşkın" süresi işçilerle uzar (ayrık 200 köşe 1,9 → 5,7 ms, 1.600 köşe 21 → 62 ms): görüş başında bir önceki görüşün işçilerde ayrılmış hücreleri bırakılır (tahmin).
- **Tek işçi değişmedi.** Değişiklikten önceki ikiliyle aynı gün, aynı yöntemle (`--measure-core 200 --view-threads 1`), dönüşümlü altı tur: 200 kutunun dokuz görüşü ortancalarda −%2,9 ile +%3,0, ortalamalarda −%0,9 ile +%3,4 arasında. Aynı oturumda çok işçili görüşlerden sonra alınan tek işçili görüş %3–7 uzun olabilir (T1.1b'de zeminli sokak 39,5 → 42 ms).

- **Yukarıdan göz** (T1.4, T1.5; 2026-11-14). Ölçümün dördüncü gözü küpün 7. köşesidir ve merkeze bakar: iki eksen düzeninde de şehrin üstündedir. Köşe gözü şehrin altındadır; zeminli ve gömülü şehirde zemin şehri örter. 200 kutuda 1 / 10 işçi (dönüşümlü üç turun ortancası): ayrık 180 / 44 ms; zeminli 370 / 158 ms; gömülü 345 / 145 ms. Tek işçide zamanın ~%60'ı kamalardır; 10 işçide kamalar ~35 ms, düzenlemeler 42–57 ms, tek iş parçacıklı bağ, etiket ve halka 52–78 ms'dir. T1.5'ten önce aynı gün zeminli 856 / 626, gömülü 880 / 681 ms; T1.4'ten önce tek işçide 10,6 ve 15,9 s'ydi (`docs/bulgular/B-2.md`, `docs/mimari/gorus-duzenlemesi.md` "7.").
- **T1.4'ten sonra düzenlemeler kısaldı** (dönüşümlü beş tur, 10 işçi, ortanca): `--measure-core 200`'ün köşe, çatı ve sokak gözlerindeki dokuz görüşünden sekizi %4–60 kısaldı; zeminli sokak 27,3 → 10,8 ms (düzenlemesi 21,2 → 5,3 ms). Ayrık sokak 3,7 → 4,0 ms'dir: turların değerleri örtüşür (3,6–4,1 ve 3,5–4,2 ms) ve değişikliğin dokunduğu düzenleme evresi 0,3 ms'dir; aynı göz 1.600 kutuda 138,0 → 136,2 ms'dir (K7; `arsiv/gorevler/T1.4.md`). Yukarıdaki tablo T1.1'in ölçümüdür.
- **T1.5'ten sonra öbür görüşler değişmedi** (dönüşümlü üç tur, ortanca): köşe, çatı ve sokak gözlerinin dokuz görüşü 1 ve 10 işçide önceki sürenin %91–104'üdür; hücreleri %1–21 azaldı (`arsiv/gorevler/T1.5.md`).

- **T1.9'dan sonra** (koni taşıyan taşkın, kapıda devir; 2026-11-15; `konili-taskin.md` "9."). Tek ağda gizli adayların yarısından çoğu elenen görüşler 10 işçide %9–80 kısalır (1.600 kutunun çatısı 71,7 → 14,3 ms), elemenin olmadığı görüşler en çok +%5 uzar. Hücreli görüş küp köşelerinde değişmez, öbür görüşlerde T1.6'nınkinin 1,3–2,5 kat altındadır; 1.600 kutuda tek ağınkinin 0,9–1,2, hücre içi çatıda 4,6–6,0 katıdır.
- **T1.11'den sonra** (örtü, görüşün işçilerinde; 2026-11-15; `ortme.md` "4.", "5."). `--measure-core`'un 15 görüşünde 10 işçide: çatı gözleri %14–45, ayrık ve zeminli yukarı %3–5 kısalır; elemesiz gözler +0,0…+3,5 ms (en çok +%3) uzar; gömülü çatı +0,3 ms, gömülü yukarı +2,2 ms uzar. Zardan geçen görüşün ölçümünde (`the_views_through_the_membranes_measured`; önce T1.9c, sonra T1.11c, üçün en iyisi) 1.600 kutunun çatı gözlerinde hücreli görüş %65–88 kısalır (2 × 2 çatı içi 569 → 73 ms, 3 × 2 çatı içi 715 → 89 ms), tek ağın aynı gözleri %63–71 (116 → 43 ms); küp köşesinde %5–7. 49 kutuda fark gürültü içindedir (2–14 ms).
- **T1.10'dan sonra** (kesit dizini ve budama; 2026-11-15; `kesit-dizini.md` "3."–"5."). `--measure-core` (200, 800, 1.600 kutu; önce T1.10a'nın ikilisi, sonra T1.10c'ninki, arka arkaya): 10 işçide 1.600 köşe 1.640 → 919 ms (−%44; tek işçide 9,78 → 4,20 s), 800 köşe 483 → 294 ms (−%39), 1.600 sokak 145 → 109 ms (−%25), 800 sokak 46 → 36 ms; 200 kutunun 12 görüşü %0–23 kısalır (ayrık köşe 62 → 51 ms, gömülü yukarı 164 → 142 ms). Kamalar evresi 10 işçide 1.600 köşede 1.306 → 564 ms. Hiçbir görüş uzamaz (en çok +0,4 ms, 800 kutunun 2 ms'lik çatı görüşünde tek işçide). Zardan geçen görüşte (`the_views_through_the_membranes_measured`, üçün en iyisi, 10 işçi) 1.600 kutunun küp köşesinde hücreli görüş 876 → 470 ms (2 × 2) ve 981 → 532 ms (3 × 2), tek ağ 962 → 473 ms; 3 × 2'de köşe yanındaki çatı 137 → 87 ms; öbür görüşler ±3 ms içindedir.

- **T1.25'ten sonra** (2026-11-16; `gorus-evreleri.md` "9."). Standart sahnenin yukarı görüşü 10 işçide 128,8 → 55,7 ms, tek işçide 267,7 → 195,5 ms (`--measure-core 200`, dönüşümlü üç tur); 800 ve 1.600 kutuda 1.201 → 260 ve 4.109 → 566 ms. Taşkının silüetleri, düzenlemeler, büyük yüzün okuyan parçaları, bağ ve halkalar işçilerdedir.

Zarfın kabuk kurması masaüstünde ölçüldü: çok kabuklu karede 6 iş parçacığında 4,5–4,9 kat (`zarf-compute.md` "6."). Başka hiçbir işin iş parçacığı ölçümü yoktur.

## 5. Bellek ve sahne boyu

- **Hedef** (K7). Nihai hedef 25 milyon üçgen ve ötesidir; bu bölümün hesapları onun içindir. İlk evrelerin sahnesi 10–20 bin üçgendir ("1.").
- **Tepe bellek** (ölçüldü; `buyuk-sehir.md` "4.", "5."). Ayrık şehirde kutu başına ~17 KB (üçgen başına ~1,4 KB), standart sahnede ~46 KB.
- **32 GB'lık makine** (hesap; `buyuk-sehir.md` "5."). 24 GB'lık bütçeye ~1,4 milyon ayrık kutu, ~17 milyon üçgen sığar.
- **Yükleme süresi** (ölçüldü ve tahmin). Ayrık 102.400 kutu (1,2 milyon üçgen) 89,6 s'de yüklenir ve süre doğrusaldan hızlı büyür (B-17); bütçeye sığan boya varmadan yükleme saatler sürer (tahmin; `buyuk-sehir.md` "5.").

## 6. Masaüstünde beklenen

| Kaldıraç | Beklenen | Tür |
|---|---|---|
| Çok gövdeli kare, 6 çekirdek | 2–3 kat | Tahmin (`paralellik.md` "3.") |
| Toplu yükleme, 6 çekirdek | 3–4 kat | Tahmin |
| Tek gövdenin tek adımı | Çok çekirdekten kazanç yok | Tahmin (yapısal) |

## 7. Ölçülmeyenler

Masaüstünün öbür ölçümleri `kabuk.md` "10."da (T0.2) ve `zarf-compute.md`'dedir (zarflı adımın içi, compute shader'ın gidiş-dönüşü, kabuk kurmanın iş parçacıkları). `kabuk.md`'dekiler: yerel görüntüleyicinin çekirdeği doğrudan çağırışı, 10–20 bin üçgenlik şehirde adım, yükleme ve görüş, çizim verisinin doldurulması ve yüklenmesi, çizim karesi, wgpu'da geçen süre, ilk evrelerin sahnesinde GPU belleği.

- Kesişim düzenlemesinin ve ağ yazımının iş parçacığı kazancı (`paralellik.md`); kabuğun kurulmasınınki ölçüldü (`zarf-compute.md` "6.").
- 10–20 bin üçgenlik sahnede görüşün iş parçacığı kazancı: ölçülen 200 kutudur ("4.").
- 4 GB'ın üstündeki sahnede süreler: masaüstünde en büyük ölçüm 102.400 kutudur (1,2 milyon üçgen, 1,8 GB; `buyuk-sehir.md` "4.").
- Büyük ağın çizimi: çizim verisi bugün her değişiklikte bütün ağ için doldurulur ve yüklenir; kısmi ve artımlı çizim Faz 2'nin işidir (`kabuk.md` "6.").
- Büyük sahnede GPU belleği: 1.600 kutuda ağın kenarları ve yüzeyler üçgen başına 83 bayttır (`kabuk.md` "10.2"); büyük sahnenin bütçesi Faz 2'de yazılır (K7).
