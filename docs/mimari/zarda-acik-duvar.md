# Zardan geçen görüşte açık duvarlar (B-14)

Tür S (K4, K9, K10, K20, K43; T1.24, uygulandı). Zardan geçen görüşün (`docs/mimari/sahne-hucreleri.md` "6.") açık nesneli hücrelerde, yani zarflı kipte, alınması. Tek ağdaki açık duvarın kuralı "1."de özetlenir; burada zardan geçiş yazılır. "tahmin" yazan sayılar ölçülmedi.

## 1. Dayanak

- **Ret** (T1.24b'ye kadar). Zardan geçen taşkın, açık nesne tutan hücreyi reddediyordu (`SectorFlood::flood_with`, `kamera-gecersiz`). Zarflı kipte tutulan her nesnenin kabuğu ağa açık nesne olarak girer: hücreli standart sahnede görüş hiçbir gözden alınamaz (B-14).
- **Tek ağda açık duvar yereldir.** Her işaretli yüz, açık nesneninki de, duvardır (K26). Açık yüzde "yan" yereldir: bir olay noktasının çevresindeki tetler açık duvarlarla dilimlere ayrılır, görüş yanında kalabildiği tetleri taşır. Kapalı yüzeyde dilim tek, kural ortak bölgedir.
- **Zardan geçiş bölgeyi taşır.** Hücreler arası hâl genel bölge numarasıdır (`sahne-hucreleri.md` "6.3"): kapının adayları, kamanın devri ve hayaleti, tanık ışınının ortak bölgeleri. Açık duvarın iki yanı aynı bölgededir; duvarı geçmeyi bölge söylemez.

## 2. Ön deney (T1.24a)

### 2.1 İlk deney (2026-11-16)

Ret geçici olarak kaldırıldı (kod değişmedi). Standart sahnenin küçük boyu (gömülü 49 kutu, zarf w = 0,1, y yukarı), 2×2 ve 3×2 hücre, ölçümün dört gözü; kâhin T1.7c'ninki (`rust/tetra-viewer/tests/sectors.rs` `check_view`: görünen parçaların çizgileri f32 bitleriyle, görünen hücrelerin alanı, izler, GPU kâhininin çizim verisi).

- **Sonuç.** 8 görüşün 7'si tek dünyanınki. 3×2'de çatı gözünden hücreli görüş 4 parçayı fazladan görür, hepsi içten (23 parça, 4 içten; tek dünyada 19, 0): yarığın bandında kutuların iç duvarları.
- **O günkü okuma.** Fazla adaylardan (kapı tutucudur) çelişen bileşenler doğar; onlara tanık ışını karar verir ve tanık açık duvarı geçmeyi görmez ("2.2" doğruladı).

### 2.2 Genişletilmiş deney (2026-11-25)

Ret yine geçici olarak kaldırıldı; geçici test depoya girmedi. Çekirdeğin hücreli görüş düzeneği (`rust/tetra/tests/sector_view.rs` `check`) zarfla, durmadan sayarak koştu: tek dünyanın görünen her yüzü aynı bölgeyle aday mı, görünür silüetleri bulundu mu, ortak silüetlerin kamaları, görünen parçalar (`same_parts`), göz başına 120 rastgele parçada ilk kesilme (tek ağın `sight`'ı açık nesneli ağda açık kuralı koşar).

- **Sahneler.** Gömülü 49 kutu (z yukarı) 1×1, 2×2 ve 3×2'de; küçük genel sahne (24 + 2 gövde, yoğunluk 1, tohum 1; 13 gövde yarıklı) 2×2 ve 3×2'de. 38 görüş.
- **Gözler (şehir).** Hücrenin içinde, zarın ve hücre köşesinin yakınında çatılar; küp köşesi; ortadaki kutunun kabuğunun zeminin üstündeki açık sınır köşesi; yarığın bandı (kutunun yan yüzünden ve zeminden w/2 uzakta asılı bir kutunun köşesi: yarığa bakar); iki zarın kesişimine kaldırılmış kutunun çatı köşesi (göz dört hücrede).
- **Gözler (genel sahne).** Küpün iki köşesi, levhanın köşesi, üç yarıklı gövdenin kendi köşesi ve kabuğunun açık sınır köşesi.

**Ret kalkınca** (bugünkü kod):

| Sahne, bölme | Görüş | Parçalar farklı | Kama farklı | Tanık aynı (/120) | Çakışma, çözülemeyen |
|---|---|---|---|---|---|
| Şehir 1×1 | 6 | 0 | 2 / 726 (1 görüş) | 7–69 | 0–1, 0–1 |
| Şehir 2×2 | 7 | 0 | 2 / 921 (1 görüş) | 7–91 | 0–12, 0–2 |
| Şehir 3×2 | 7 | 0 | 27 / 1.271 (2 görüş) | 22–104 | 7–18, 1–15 |
| Genel 2×2 | 9 | 1 | 76 / 1.707 (5 görüş) | 59–107 | 0–14, 0–5 |
| Genel 3×2 | 9 | 1 | 76 / 1.678 (5 görüş) | 59–107 | 0–14, 0–6 |

- **Tanık ışını** tek hücrede de tutmaz: kabuğu geçmek bölgeyi değiştirmez, `first_cut` kesmez.
- **Kama** tek hücrede de farklıdır: hücreli kamada açık kurallar kapalıdır (`trace_cells`'te `open: false`, `front_open: false`). Açık ön parçalı kamanın s'deki ön bölgesi (`Run::front`) tek dünyada boş, hücrede doludur; açık duvar kanadı kesmez.
- **Çakışmalar** hücrelerde doğar (tek dünyada 0): fazla adayların kamaları yanlış etiketler. Genel sahnenin iki görüşünde tanık bir yüzü fazladan görünür sayar.
- **Etkilenmeyen:** tek dünyanın görünen her yüzü aynı bölgeyle adaydır, görünür silüetlerin hepsi bulunur (38 görüşte); taşkın, kapı, adayların birleşmesi ve hayalet hata vermez.

**"4."ün iki değişikliğiyle** (geçici prototip): 38 görüşün hepsinde parçalar aynı; karşılaştırılan 6.303 kamanın hepsi aynı; tanık 120 / 120 aynı; çakışma ve çözülemeyen 0. Hücrelerin tanık sayısı şehirde 0, genel sahnede 0–5 (tek dünyada 0–1). Görüntüleyicide "2.1"in sahnesi (y yukarı, 2×2 ve 3×2, dört göz, 1 ve 3 iş parçacığı) `check_view` ile 16 görüşün 16'sında tek dünyanınki; 3×2'nin çatı gözü dahil.

## 3. Kapalı nesne varsayımının yerleri

| Birim | Kod | Açık duvarda | Durum |
|---|---|---|---|
| Ret | `SectorFlood::flood_with` | Kalkar | Değişir |
| Hücrenin taşkını | `CameraView` (hücre başına) | Tek ağın kuralı: duvar adaydır, görülen yan geometriktir | Değişmez; sınandı |
| Kapı | `SectorFlood` (zara değen tetler) | İşaretli yüzde durur, bölgeye bakmaz | Değişmez; tamdır ("4.") |
| Adayların birleşmesi | `flood_with` (yüz kimliği, bölge) | Duvarın iki yanı aynı bölgededir | Değişmez; çelişki yok ("2.2") |
| Silüet | ev ağında `CameraView` | Açık sınır kenarı her gözden silüettir | Değişmez |
| Kama | `wedge.rs` `trace_cells` | Hücre başına açık kurallar: açık duvar kanadı keser, açık ön parça s'de denetlenir | **Değişir** ("4.") |
| Hayalet | `wedge.rs` | İşaretlere ve bölgelere bakmaz; canlanmadaki bölge karşılaştırması tutarlılık denetimidir | Değişmez; tamdır ("4.") |
| Tanık ışını | `SectorFlood::first_cut` | Dilim kuralı, zardan bölge taşıyarak | **Değişir** ("4.") |
| Düzenleme, bağ | `parts.rs` `link` (ev başına) | Açık sahipte iki kanat ancak aynı yandan görülüyorsa birleşir | Değişmez |
| Örtü | `CoverJob` (hücre kaynakları) | Tek ağda açık duvarla koşar | Değişmez; sınandı ("2.2") |

## 4. Tasarım

- **Ret kalkar.** Derin göz reddi sürer.
- **Kama, hücre başına açık kurallar.** Tek ağın kaması açık duvarı iki yerde okur: Π'deki kenarda kanadı kesen açık duvar (`open_arcs`) ve s'de açık ön parçanın denetimi (ön yana dönen ışının ilk duvarı ön parça mı). Hücreli kamada:
  - `open`, hücrenin ağının açık nesnesi varsa açıktır.
  - `front_open` ön parçanın evdeki sahiplerinden okunur. Kabuk onu tutan her hücrede aynıdır, açıklık da.
  - Ön parça her hücrede yüz kimliğiyle bulunur (`facets[c]`): s başka bir hücrenin alt kutusunda da geçilir, yerel yüz numarası hücreye özgüdür.
  - Açık ön parçada s'den önce budama yapılmaz (`one_side`), tek ağdaki gibi.
  - Olay yereldir: olayı içeren hücrenin ağı karar verir, devir hâli değişmez.
- **Tanık ışını, dilim kuralı.** Her hücrenin kapalı parçasında tek ağın açık kuralı (`open_sight`) koşar: parça parça yanında kalınan tetler (sahip kümesi ve nokta olayındaki dilim, `slices_at`) taşınır. Hücreler arası hâl, kalan tetlerin bölgeleridir (genel numaralar). Sonraki hücre ilk parçasının bu bölgelerdeki tetleriyle başlar; hiçbiri yoksa ağ tutarsızdır (`yuruyus-tutarsiz`).
  - *Zardaki olay önceki hücrenindir* ("6.1"). Önceki hücre, t_out'taki nokta olayını kendi ağında, olaydan sonraki ilk parçasıyla birlikte çözer; yürüyüşü bunun için t_out'un kesin ötesine kadar sürer. Sonraki hücre t_in'deki olayı atlar.
  - *Dayanak.* Zarın üstündeki bir noktaya keyfi yakın noktaları içeren her nesne kapalı alt kutuya değer, iki hücrenin ağında da vardır. Olay noktasının çevresindeki tetler, dilimleri ve iki yandaki bölgeler iki ağda aynıdır.
  - *Genel konumda* ışın zarı bir tetin içinde ya da işaretsiz bir yüzde geçer: orada dilim tektir, bölge hâli yeter.
  - *Sıfır ölçülü durum.* Zarı yüz ya da kenar boyunca geçen parçada kalan tetler açık duvarın yalnız bir yanında olabilir; bölge yanı söylemez. Tanık o ışını kararsız sayar, sonraki yönü dener.
  - *Açık nesnesiz sahnede* bugünkü yol koşar: her olay noktası tek dilimdir, kural ortak bölgelerdir (kaynak "2."ün eşdeğerliği). `sector_view.rs` ve sabit dosyalar değişmez.
- **Kapı tamdır.** Tamlığın dayanağı ("6.4") işaretli yüzde durmaktır, bölge değildir. Görünür bir noktaya giden genel konumdaki ışın açık duvarın içinden geçmez (kaynak "3." Tamlık). Önceki hücrenin taşkını giriş noktasını içeren tete ulaşır, kapı o noktanın tetini başlatır.
- **Hayalet tamdır.** Hayalet işaretlere ve bölgelere bakmaz. Giriş zarlarının ötesinde zarı geçtiği noktayı içeren kesit hücresinde canlanır; oradan sonrası ağın kuralıdır. Hücreye kadar olan duvarlara önceki hücreler karar verir.
  - Canlanmadaki bölge karşılaştırması bir tutarlılık denetimidir. Açık duvarın iki yanı aynı bölgededir, denetim duvar yüzünden yanlış ret vermez.
  - Kabul de yanlış olamaz: demetin durup durmadığına bölge değil önceki hücrenin işaretleri karar verir.
- **Temsilin aynılığı.** Nesnenin kabuğu onu tutan her hücrede tek dünyanınkidir (T1.14'ün kâhini, `tests/sectors.rs`).
  - Görüşün yürüyüşleri alt kutuyla sınırlıdır: taşkın alt kutuda, kama çıkış zarında devreder, tanık kapalı parçada ve zardaki olayın hemen ötesinde.
  - Kapalı alt kutuya değen her yüzey hücrenin kendi nesnesinindir. Kapanıştan gelen nesnenin alt kutu dışındaki temsili bu yüzden okunmaz (`docs/mimari/zarf-birimi.md` "6." 3). Ayrı sınaması yoktur; "2.2"nin eşitliği dolaylı kanıttır.

## 5. Kâhin ve kabul

- **Kâhin** tek dünyanın görüşüdür (K20). Çekirdekte `sector_view.rs`'in `check`'i bozulmadan: görünen her yüz aynı bölgeyle aday, görünür silüetler bulunur, ortak kamalar aynı, parçalar aynı, 120 parçada ilk kesilme tek ağınki, görüş 1, 2, 6 ve 12 iş parçacığında aynı, ağlar değişmez.
- **Sahneler ve gözler** "2.2"ninkiler, artı tek zarın üstündeki göz (göz iki hücrede).
- **Görüntüleyicide** `check_view` (GPU kâhini dahil): "2.1"in sahnesi, 2×2 ve 3×2, dört göz. B-14'ün testi (`the_sunk_city_in_cells_holds_part_of_it_and_sees_what_the_single_world_sees`) görüşün tek dünyanınki olduğunu sınar.
- **Değişmeyenler.** Kapalı sahnede görüş bugünküdür: `sector_view.rs`'in testleri, `kamera.txt`, `sehir-gorus.txt`.
- **Pencerede** hücreli standart sahnede ölçümün dört gözü görüş verir; GPU kâhini sınır dışında 0.
- **Hız eşiği yok.** Hücreli zarflı görüşün süresi tek dünyanınkiyle birlikte ölçülüp yazılır (200 kutu).

## 6. Aşamalar

- **T1.24b Çekirdek** (uygulandı). Ret kalkar; hücreli kamada açık kurallar; tanık ışınının dilim kuralı (`SectorFlood::first_cut`, açık nesneli sahnede). Sınama "5."in çekirdek satırı (`sector_view.rs` `the_view_through_the_membranes_carries_open_walls`, 40 görüş) ve görüntüleyicide B-14'ün testi; kapalı sahnenin testleri ve sabit dosyalar değişmez.
- **T1.24c Pencere ve ölçüm** (yapıldı; aşağıda). B-14 kapandı.

**Pencere ve süre** (2026-11-25; ölçüldü, bir koşu). `tetra-viewer --city 200 --layout sunk --gap e0.1 --cells <n> --measured-eye <göz> --compare --shot`: standart sahne, pencerenin o günkü yükleme sırası (yarık sonra, B-11; T1.29'dan önce), varsayılan işçiler; bir görüş.

| Göz | Tek dünya ms | 4 hücre ms | 12 hücre ms |
|---|---|---|---|
| Köşe | 4,1 | 12,6 | 22,0 |
| Çatı | 3,4 | 4,4 | 9,4 |
| Sokak | 4,2 | 6,9 | 11,9 |
| Yukarı | 65,7 | 96,9 | 121,6 |

- **Aynı görüş.** 12 görüşte görünen parça, halka, görünen hücre ve iz sayıları tek dünyanınki; GPU kâhini her gözde sınır dışında 0 piksel.
- **Süre.** 4 hücrede tek dünyanın 1,3–3,1, 12 hücrede 1,9–5,4 katı. Pay hayalet demetler ve devirlerdedir: yukarı gözünde 4 hücrede 4.654 hayalet, 5.198 devir; 12 hücrede 12.722 ve 14.293. Hız eşiği yoktu (K43).

## 7. Açık noktalar

1. Sıfır ölçülü durum ("4." Tanık ışını): kararsız ışının sıklığı ölçülmedi; tanık yönleri 24–39 bitliktir.
2. Kapanıştan gelen nesnenin okunmadığının doğrudan sınaması yok ("4." Temsilin aynılığı).
