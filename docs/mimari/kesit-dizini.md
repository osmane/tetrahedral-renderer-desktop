# Kesit dizini: görüşün kamalarının kesitleri

Tür S (K4, K7, K9, K10, K22, K27). Görüşün her kaması, budamada kullanacağı kesitleri bulmak için adayların bütün üçgenlerine bakıyordu. Bu belge kurulumun ölçümünü (T1.10a), dizini (T1.10b), budamayı (T1.10c) ve önce ve sonra ölçümü (T1.10d) yazar. Görevi T1.10'du (`arsiv/gorevler/T1.10.md`). Burada kamanın yalnız kesitleri bulması yazılır.

## 1. Bugünkü yol

- **Kesit** (`rust/tetra/src/visibility/wedge.rs` `section`, `add_sections`). Kama düzlemi Π gözden ve silüet kenarı s'den geçer. Bir aday üçgenin köşelerinin Π'ye göre yanları (`Sides`, kesin `orient3d`) karışıksa ya da iki köşesi Π'deyse üçgen Π'yi bir doğru parçasında keser. Parçanın uçları Π'deki yönlerdir (`WedgeDir`). Kama aralığıyla (lo, hi) kırpılır; s boyunca giden parça atılır.
- **Kurulum.** Tek ağda her kama bütün adayların bütün üçgenlerine bakar (`trace_as`). Hücreli görüşte aynı iş her hücrenin adaylarıyla yapılır (`trace_cells`). İş, kama sayısı ile aday üçgen sayısının çarpımıdır.
- **Budama** (`Flood::free`). Bir demet, (lo, hi) aralığına bir kesit düşmüyorsa ileri gitmez. Her sorguda bütün kesitler doğrusal taranır.

## 2. Ölçüm (T1.10a)

`rust/tetra-viewer/tests/camera.rs` `the_sections_measured` (2026-11-15, release; `--measure-core`'un şehirleri ve gözleri; görüş kesitlerden sonra, kamalardan sonra ve bütün olarak kesilir, üçünün en iyisi). Kurulumun payı (kesitlere kadar − taşkın) / görüş'tür.

| Görüş | Bakılan üçgen | Kalan kesit | Kama | Görüş 1 / 10 işçi | Kurulumun payı 1 / 10 işçi |
|---|---|---|---|---|---|
| Ayrık 200, köşe | 2.020.800 | 5.764 | 1.200 | 244 / 57 ms | %30 / %21 |
| Ayrık 200, yukarı | 1.490.148 | 4.781 | 1.166 | 220 / 58 ms | %26 / %16 |
| Ayrık 200, sokak | 51.260 | 1.917 | 220 | 21 / 4,1 ms | %23 / %20 |
| Ayrık 200, çatı | 25.080 | 1.069 | 132 | 19 / 5,0 ms | %12 / %11 |
| Zeminli 200, yukarı | 3.111.552 | 9.218 | 1.184 | 457 / 177 ms | %23 / %9 |
| Zeminli 200, çatı | 224.905 | 1.853 | 155 | 24 / 8,1 ms | %31 / %16 |
| Gömülü 200, yukarı | 3.105.018 | 8.461 | 798 | 414 / 164 ms | %23 / %9 |
| Ayrık 1.600, köşe | 135.955.200 | 52.474 | 9.600 | 9,7 / 1,6 s | %51 / %43 |
| Ayrık 1.600, sokak | 3.349.836 | 50.185 | 1.764 | 906 / 147 ms | %32 / %32 |
| Ayrık 1.600, çatı | 98.099 | 3.863 | 263 | 48 / 13 ms | %20 / %10 |

- Zeminli ve gömülü şehrin köşe ve sokak gözlerinde pay %14'e kadardır: koni adayları az bırakır (T1.9).
- **Durma koşulu tutmadı:** kurulum birçok gözde görüşün %10'unun üstündedir. 1.600 kutunun köşesinde görüşün yarısıdır ve bakılan üçgen bir kamada ~14.000'dir; kalan kesit kama başına ~5,5'tir.
- **Oran.** Bakılan üçgenin %0,04–4'ü kesit verir. Kesitin olmadığı üçgeni ucuzca elemek kurulumu küçültür; kesit kararı bugünküdür.

## 3. Dizin (T1.10b)

- **Gösterim** (`rust/tetra/src/visibility/wedge.rs` `SectionIndex`). Görüş başına, adayların üçgenlerinin kutularından bir kutu ağacı (`intersect::Bvh`). Kutu üçgenin köşelerinin ızgara kutusudur; derin köşe çevresindeki birim kutuya büyütülür (`corner_box`): kutu üçgeni içerir. Ağaç görüş başına bir kez, çağıran iş parçacığında kurulur (`PartView::view_with`); kama birimleri onu salt okur, işçiler paylaşır (`WedgeJob`; K4: sonuç atamadan bağımsızdır). `set_index(false)` dizinsiz yoldur: her kama bütün aday üçgenlerine bakar (ölçüm ve kâhin yolu).
- **Sorgu** (`Excluded`). Kama ağacın düğümlerini üç doğrusal biçimle eler. Doğrusal biçimin kutudaki en küçük ve en büyük değeri, katsayılarının işaretlerinin seçtiği köşededir; her soruya tek köşe yeter. İşaret kesindir: önce aralık süzgeci, söyleyemezse tamsayılar (`predicates::deep::BoxForm`).
  - *Düzlem:* n · (x − e). Kutu Π'nin kesin bir yanındaysa üçgenleri Π'yi kesmez.
  - *Aralık:* Π'deki x noktasının yönü m_x = (x − e) × w'dir (`Plane::vertex_dir`), ve plane_det(n, m_x, m) = u · (x − e), u = w × (m × n). Biçimin sıfır kümesi e'den, n × m yönünden ve w'den geçen düzlemdir; Π'yi o yönün doğrusunda keser. Kutu lo'nun kesin önünde ya da hi'nin kesin ötesindeyse Π'deki hiçbir noktasının yönü aralıkta değildir (aralık 180°'den dardır). Tasarımın "Π'nin normali boyunca" düzlemi yerine w boyunca düzlem alındı: biçim yönlerin sırasıyla aynı yüklemdir.
  Elenen düğümün altındaki her kutu da elenir (aynı yarı uzay). Kalan üçgenler bugünkü `section` ile sınanır. Dizin yalnız eler: elediği üçgenin kesiti ya yoktur ya aralığın dışındadır. f64 karar vermez.
- **Sıra.** Bulunan üçgenler (aday, üçgen) sırasına dizilir: kesit listesi dizinsiz yolunkidir, `ViewStats`'ın kesit sayısı aynı kalır, bakılan üçgen sayısı düşer.
- **Hücreli görüş.** Ev başına bir ağaç: evdeki adayların o evin ağındaki üçgenleri (`SectorView::view_with`, `SectorFlood::wedge_with`). Biçimler kama başına bir kez kurulur, her evin ağacında kullanılır. Dalga ve devir değişmez.
- **Gözün düzleminde üçgen.** Göz kutunun içindeyse biçimler orada sıfırdır, kutu elenmez; bugünkü kural uygulanır.
- **Sınanan.** `rust/tetra/tests/camera.rs` `the_index_keeps_every_section`: 8 sahnenin 48 görüşü ve derin gözlerin 10 görüşü; her kama, yalnız kurulumu ve bütünü, dizinle aynı kesitleri aynı sırayla, aynı koşuları ve sayıları verir. Bakılan üçgen 126.820'den 7.698'e iner. Gözün iki yüz düzleminde durduğu sahnede (`wedges_in_degenerate_planes_equal_the_brute_force`) 96'dan 72'ye. Hücreli görüşte `sector_view.rs` `check` her kamayı iki yolla karşılaştırır: 21 görüşte 16–40 kat az üçgen.
- **Ölçüm** (`the_sections_measured`, 2026-11-15, ~85 s; her görüş dizinsiz ve dizinli, aynı koşuda). Görüş ms ve kurulumun payı, 1 / 10 işçide:

| Görüş | Bakılan üçgen | Dizinsiz görüş | Dizinli görüş | Pay dizinsiz | Pay dizinli |
|---|---|---|---|---|---|
| Ayrık 200, köşe | 2.020.800 → 17.573 | 250 / 65,5 | 193 / 52,5 | %33 / %20 | %9 / %5 |
| Ayrık 200, yukarı | 1.264.740 → 13.051 | 223 / 49,1 | 175 / 46,3 | %26 / %18 | %8 / %6 |
| Ayrık 200, sokak | 51.260 → 4.240 | 23,2 / 4,7 | 22,2 / 4,5 | %22 / %15 | %18 / %12 |
| Zeminli 200, yukarı | 2.643.942 → 25.546 | 422 / 171 | 359 / 170 | %23 / %10 | %9 / %3 |
| Gömülü 200, yukarı | 2.841.822 → 20.416 | 424 / 164 | 333 / 162 | %23 / %10 | %7 / %3 |
| Ayrık 1.600, köşe | 135.955.200 → 154.202 | 10.196 / 1.680 | 4.811 / 944 | %53 / %45 | %4 / %3 |
| Ayrık 1.600, sokak | 3.315.459 → 91.071 | 938 / 157 | 713 / 118 | %32 / %30 | %11 / %10 |

  - Öbür sekiz gözde (çatılar, zeminli ve gömülü köşe ve sokak, 1.600 çatı) bakılan üçgen 9–70 kat düşer, görüş 0,8–23 ms'dir. Görüşün farkı 10 işçide en çok +0,8 ms, 1 işçide +1,4 ms'dir; kamalara kadar olan kısımda ±0,8 ms'nin içindedir, kalanı dizinin dokunmadığı evrelerdedir (kamalar bit düzeyinde aynıdır): gürültüdür.
  - Kalan pay çoğunlukla kesitlerin kendisidir: 1.600 kutunun köşesinde 52.474 kesit, sokağında 50.043.

## 4. Budama (T1.10c)

- **Yol** (`Flood::free`). Demet, (lo, hi) ile kesişen bir kesit yoksa ileri gitmez. Önce son serbest olmayan demeti kesen kesit sınanır (`hit`), sonra kesitler doğrusal taranır. Bir taşkının demetleri komşudur; serbest olmayanların çoğu aynı kesitle kesişir. Önbellek yeterli koşuldur: cevap ondan bağımsızdır, kamalar bit düzeyinde aynıdır (demet ve budama sayıları aynı).
- **Tasarımdaki sıralı arama ölçüldü, alınmadı** (`the_sections_measured`, 2026-11-15). Kesitler başlangıç ucuna göre dizilip (yönler yarı düzlemdedir, sıra tamdır) önek başına en geç biten tutulunca soru ikili aramaya ve tek karşılaştırmaya iner; sonuç aynıdır (deneme kodunda birim testiyle doğrusal taramaya karşı sınandı; kod alınmadı). Ama tek başına 1.600 sokakta görüşü 10 işçide 118 → 152 ms uzattı, kamalar evresi +%30. Demet sınırları çoğu kez kesit uçlarıyla aynı yöndedir. Eşit yönlerin karşılaştırması süzgeçten geçemez, tam sayılara düşer; ikili arama bu karşılaştırmalara her soruda girer, doğrusal tarama ilk kesişen kesitte durur. Önbellekle sıralı arama ve doğrusal tarama gürültü içinde aynıdır (kamalar evresi ±%7, iki yönde): sıralama ve önek dizisi gereksiz kaldı.
- **Ölçüm** (aynı ölçüm, 2026-11-15; önce T1.10b'nin koşusu). Kamalar evresi (kamalara kadar − kesitlere kadar) ve görüş, dizinli yol, 1 / 10 işçide, ms:

| Görüş | Kamalar evresi önce | Kamalar evresi sonra | Görüş önce | Görüş sonra |
|---|---|---|---|---|
| Ayrık 200, köşe | 106,5 / 17,3 | 92,5 / 16,6 | 193 / 52,5 | 179 / 51,0 |
| Ayrık 200, yukarı | 103,2 / 16,3 | 89,9 / 13,6 | 175 / 46,3 | 167 / 47,4 |
| Zeminli 200, yukarı | 146,4 / 25,4 | 114,6 / 19,1 | 359 / 170 | 327 / 163 |
| Gömülü 200, yukarı | 153,0 / 24,6 | 100,3 / 14,2 | 333 / 162 | 281 / 146 |
| Ayrık 1.600, köşe | 4.030 / 624 | 3.723 / 579 | 4.811 / 944 | 4.558 / 932 |
| Ayrık 1.600, sokak | 601 / 88,8 | 587 / 92,2 | 713 / 118 | 723 / 118 |

  - Çatılarda ve 200 kutunun köşe ve sokak gözlerinde kamalar evresi 0,1–3 ms kısalır. Görüşün uzadığı satırlarda (en çok +10 ms, 1.600 sokak 1 işçi; 10 işçide en çok +1,1 ms) fark kamalardan sonraki evrelerdedir: gürültüdür.

## 5. Kabul ve ölçüm (T1.10d)

- **Aynı görüş.** Görüş bit düzeyinde aynıdır: `kamera.txt` ve `sehir-gorus.txt`'nin bütün sütunları 1, 2, 6, 12 işçide, `camera.rs` ve `sector_view.rs` yeşil; sabit dosya değişmedi. Dizinli ve dizinsiz kama aynı kesitleri verir ("3." Sınanan); demet ve budama sayıları T1.10c'den önceki ile aynıdır.
- **Süre** (K27: eşik yok; 2026-11-15). Önce T1.10a'nın ikilisi (`ac7759e`), sonra T1.10c'ninki, ayrı hedef klasörlerde derlenip arka arkaya koşuldu. Sayılar `olcum-tabani.md` "4."tedir: 10 işçide `--measure-core`'un 1.600 köşesi 1.640 → 919 ms, 800 köşesi 483 → 294 ms, 1.600 sokağı 145 → 109 ms; zardan geçen görüşte 1.600 küp köşesi 876 → 470 ms (2 × 2). Hiçbir görüş gürültünün ötesinde uzamadı.
- **Kalan.** 1.600 kutunun köşesinde 10 işçide görüşün ~%60'ı kamaların taşkınıdır (564 ms, 3,2 milyon demet); kurulum %3'tür. Demet sayısını azaltan bir iş görevsizdir.
