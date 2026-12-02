# Yerinde taşımanın tasarımı (A; T1.27a)

Tür S (K32, K48; T1.27, bitti). Önerinin kendisi, dayanağı ve ön ölçüm `yerinde-tasima.md` "2." ve "5."tedir; burada tekrarlanmaz. Bu belge önerinin kodun bugünkü yapısına nasıl oturacağını yazar. Sayıların türü yanlarındadır.

## 1. Kapsam: yalnız zarflı kipte, yalnız kabuk

- **Ne taşınır.** Yerinde taşıma yalnız zarflı kipte denenir (yarık açık, zarfla). Yalnız adımdan önce ve sonra kabuğuyla yarıklı (tutulan) taşınan nesneler denenir: ağda kabuğu (açık nesne) vardır. Bugün böyle bir nesnenin kabuğu her adımda çıkar ve yeniden yerleşir (`world/gap.rs` `gap_before`, `gap_after`).
- **Neden yalnız kabuk.**
  - Kazanç oradadır. Standart sahnenin kutuları zemini keser, tutulur ve kabuklarıyla yerleşir. Ön ölçümün tutan adımları (`measured_step`, yayılmış kutular) bunlardır.
  - Tutulan nesne düzenlemenin (`Arrangement`, `Components`) dışındadır. Örtüşmeleri ve temasları raporlanmaz (`gap.rs` modül notu). Yerinde taşıması düzenlemeye, bileşenlere ve örtüşme kümesine dokunmaz.
  - Açık kabuk başka nesneyle bir şey paylaşmaz: köşeleri, kesimleri ve yüzleri yalnız onundur ("2.1" 3 kendiliğinden tutar). Tek istisna soğurduğu sahne noktalarıdır ("3.").
  - Genel sahnenin kapalı gövdelerinde temsil 24 sınamanın 21'inde, 80'in 80'inde değişti ("5.2"). Kapalı temsilin yerinde taşınması düzenlemenin güncellenmesini ister ve kazancı yoktur.
- **Bugünkü yolda kalanlar.** Düzeyli yarık kipi, açık girdi (kip kapalıyken `OPEN_LEVEL`), ikinci deneme (kesilen üçgenler bütün dışarıda), kapalı temsiller, yarığı adımda değişen nesne, kipin değişmesi (`gap.all`).
- **Ayar.** `World::set_in_place(bool)`, yeni dünyada açık; `World::in_place_counts` (`InPlaceCounts`: denenen, taşınan). Kapalıyken bugünkü yol koşar: kâhin bununla karşılaştırır.

## 2. Sınamalar ve sırası

Sırayla; biri tutmazsa bugünkü yol koşar: kabuk çıkar ve `gap_after`'da yerleşir. Ucuz sınamalar öncedir: genel sahnede hemen hepsi tutmaz, kayıp sınamaların süresidir (K48: en çok %5).

1. **Hazırlığın yapısı aynı.** Pozlanmış hazırlık (`prepare_posed`) eskisiyle aynı yapıdadır: köşe sayısı, üçgenler (indisler), girdi üçgenleri ve parça gruplaması aynı; yalnız konumlar farklı. K30'un yıldız köşesi ya da kırılan parça yapıyı değiştirir. Maliyeti nesnenin üçgenleridir.
2. **Kabuğun yapısı aynı.** Yeni pozdaki kabuk bugünkü gibi kurulur (ilk deneme, duvarlar adımdan sonraki pozlarda; `shells_after`'ın kuralı) ve eskisiyle yapı yapı karşılaştırılır: aynı köşe sayısı, aynı üçgenler (indisler), aynı girdi üçgenleri, aynı yüzler ve kesimler (`intersect::ShellParts`'ın yapısal karşılığı). Kafes noktalarının eşlemesi indis indisedir.
   - Kurulan kabuk boşa gitmez. Yerinde taşıma tutmazsa `gap_after` onu yeniden kurmaz; duvarları sırası gelince aynıysa kullanılır (bugün `rebuilt` sınaması aynısını yapar).
3. **Sahne noktası yok.** Kabuğun ağdaki köşelerinden hiçbiri sahne noktası değildir (`Filled::vertex_scene`). Soğurulmuş sahne noktası taşınırsa sahne değişir.
4. **Önce komşular** ("2.1" 4). Yerinde deneme, adımın öbür kabuklarının çıkarmasından sonra koşar: kabuğu değişen komşular (bütün ya da T1.26'dan beri parça parça), durumu değişenler, yeniden denenenler. Taşınan kabuk o toplu işin dışında tutulur; tutmazsa sonra ayrı bir çıkarma birimi olur.
   - T1.26'dan sonra komşunun değişmeyen parçaları ağda kalır. Taşınan kutuya bakan değişen parça zaten çıkar; kalan parçalar yıldızı daraltabilir. Ön ölçümün tutma sayıları bütün çıkarmayla alındı ("5.2"); farkı uygulamanın ölçümü yazar (K50).
5. **Yeni konumlar ızgarada** ("3."). Her taşınan köşenin yeni yeri ızgara noktasıdır. Değilse (ek noktası 16 düzeyden derin) bugünkü yol koşar. Izgaranın altındaki derin ek nokta (`Mesh::deep`) taşınmaz: varsa bugünkü yol.
6. **Yıldız pozitif.** Taşınan köşelere değen her tetin yönelimi yeni konumlarla kesin hesaplanır (bütün taşınan köşeler birlikte yeni yerinde). Hepsi kesin pozitifse ağ yeni pozda geçerlidir ("2.3"). Sıfır ya da negatif tet varsa bugünkü yol koşar.

## 3. Taşınanlar: köşeler ve ek noktalar

- **Taşınan köşeler.** Kabuğun yüzlerinin ağdaki üçgenlerinin köşeleri (`Facet::triangles`): kabuk köşeleri (`Placement::vertices`), kenar ek noktaları (R3) ve yüz ek noktaları (F2). Serbest noktalar (sahne noktaları, kalıntılar, hacim ek noktaları) yerinde kalır.
- **Yeni yerin tanımı: girdi üçgenindeki afin konum.** Kabuğun her noktası bir girdi üçgeninin düzlemindedir. Kabuk köşesi üçgenin orta nokta kafesinin bir noktasıdır (`intersect::enveloped`). Ek noktalar kesin orta noktalardır, bu yüzden afin koordinatları da ikili kesirdir.
  - Yeni yer, eski konumun girdi üçgenindeki afin koordinatlarının (s, t) yeni pozdaki aynı üçgene uygulanmasıdır: p' = A' + s(B' − A') + t(C' − A'). Koordinatlar eski konumlardan kesin hesaplanır.
  - Kabuk köşesinin görüntüsü yeni kabuğun aynı indisli köşesi olmalıdır; sınama 2 bunu da denetler. Ek noktalar için ek bir kayıt gerekmez: kayıt biçimi değişmez, bu yüzden yerinde taşımanın koşmadığı satırlar da değişmez.
  - Bir ek nokta iki üçgenin ortak iç kenarındaysa iki üçgenin görüntüsü aynıdır: ikisi de kenarın uçlarının doğrusal görüntüsüdür.
  - Üçgenin seçimi: noktayı içeren yüz üçgeninin (`Facet::triangles`) ağırlık merkezini içeren girdi üçgeni (`enveloped`'in kuralı).
  - Ön ölçümün vekili bu değildi: rijit görüntüyü en yakın ızgara noktasına yuvarlıyordu ("5.1"). Tanım parça içinde parçalı afindir; yüzleri düz, kesimleri doğru tutar.
- **Izgaraya düşmesi.** Pozlanmış köşeler 2^16'nın katıdır, kafes düzeyi en çok 16'dır. Kafes noktaları ve 16 düzeye kadar orta noktalar tam sayıya düşer. Daha derin bir ek nokta ızgara dışına düşebilir: sınama 5.

## 4. Yazılanlar ve işlem kabı

- **Yeni ağ işlemi** (`OpKind::Move`; işlem kaydında `move`). Plan salt okunurdur: yeni konumlar ve yıldız sınaması (sınama 5, 6). Plan geçersizse ağa dokunmadan hata döner ve bugünkü yol koşar. Yazma yeni ilkellerle yapılır:
  - **Köşe konumu** (`OpWriter::vertex_move`): `Mesh::positions` ve köşenin ipucu. Geri alma günlüğü köşeyi konumuyla not eder (`ag-islemleri.md` "Geri alma günlüğü": köşe notu konumu tutar); katman (`mesh::Layer`) konumu da yazar.
  - **Yüz düzlemi** (`OpWriter::facet_set_plane`): kabuğun yüzlerinin `normal` ve `offset`'i, yeni kabuğun yüzlerininki.
  - **Köşe kaydı**: kabuk köşesinin indisi yapı aynı olduğu için değişmez. Değişirse kayıt yeniden yazılır (T1.26'nın kuralı).
- **Yazılmayanlar.** Tetler, komşuluk, işaretler, sahip kümeleri, kesim kayıtları ve yüzlerin üçgenleri (köşe kimlikleri) aynı kalır. Nesnenin kutusu adımda zaten yeni pozundadır (`set_boxes`).
- **Kapanış.** İşlem kabının bugünkü kapanışı: ipuçları, `op_seq`, işlem kaydı satırı, L1 denetimi (yerinde değişen tetler: taşınan köşelerin yıldızı).
- **Dünyada.** Kabuk yerinde kalır. `Gap::shells` yeni kabuğu, yerleşim (`Placement`) aynı köşe ve yüz kimliklerini tutar. Nesne `gap_after`'ın yapılacakları arasına girmez.
  - Yerleşim değişiklik boyunca kenarda durur (`Gap::moved_in_place`) ve `gap_after`'ın başında geri yazılır. Yerel güncelleme taşınan nesneyi ağdan çıkarır; kabuğu çıkmış nesnenin yerleşimi boştur, yerinde taşınanınki de öyle görünmelidir.
  - Değişiklik bütün olarak geri alınırsa (`gap_abort`) yerinde taşınan kabuk çıkar ve eski pozunda yeniden yerleşir. Ağ yeniden kurulduysa kenardaki yerleşim atılır.
- **Kurma paneli.** Kurma tabandan yeniden kurar, adımların işlemlerini oynatmaz (`World::build`). `move` yalnız işlem kaydına ve son işlem satırına düşer.
- **Ağ yazımının birimi** (T1.22). Yerinde taşıma bir birimdir: kendi havuzu (yeni yuva almaz), katman yolu ve iş parçacıklarında katmanlar aynı işlevi koşar.

## 5. Hücreler ve zardan geçen nesne

- Hücre dünyaları aynı yolu koşar. Zardan geçen nesnenin kabuğu onu tutan her hücrede aynıdır (`zarda-acik-duvar.md` "4."); her hücre kendi ağında yerinde dener. Biri tutar, öbürü tutmazsa iki hücrenin ağı farklı yoldan geçer, kabuk aynıdır.
- Hücreye yeni giren ya da çıkan nesne o hücrede taşınan sayılmaz, eklenir ya da çıkar (bugünkü gibi).
- Görüş: köşe indisleri ve yüz kimlikleri aynı kalır; görüşün kenar anahtarları (`edge_key`) etkilenmez.
- Kâhin tek dünyadır (T1.14).

## 6. Aynı ağ ve sabit dosyalar (K4, K10)

- **Aynı kalanlar.** Temsiller, kabuklar, örtüşmeler, olaylar ve ağ dışı nesneler bugünkü yolunkidir: kabuk saf işlevdir ve tutan sınamada bugünkü yolun kuracağı kabuktur.
- **Değişenler.** Yerinde taşınan adımdan sonra ağın bağlantısı ve konumları bugünkü yolunkinden ayrılır.
- **Sabit dosyalar.** Kapsam yalnız zarflı kip olduğu için yalnız `yarik.txt`'nin zarflı dizilerinin satırları (3e, 4e, 5e, 6e; 40 satır) değişebilir. O dizilerde taşınan nesne yarıklıdır. Öbür dosyalarda yarık kipi yoktur, kayıt biçimi de değişmez.
- **Kuru koşu** (T1.27b2, ölçüldü). Çekirdeğin ve görüntüleyicinin bütün testleri, aynı ağ denetiminin uzun dizileri dahil, yerinde taşıma varsayılan açıkken koşuldu; dosyalar yenilenmedi. Hiçbir satır değişmedi. `yarik.txt`'nin zarflı dizilerinde taşınan nesne genel bir eksen çevresinde döner: pozlanmış yapı değişir, sınama 1 tutmaz.
  - Bugünkü yola bağlı bir beklenti değişti: `tests/gap.rs` `a_shell_that_does_not_change_stays_in_place` (T6.23d) taşınan kutunun kabuğunun her adımda çıkmasını bekliyordu; artık çıkar ya da yerinde taşınır.

## 7. Sınama ve kabul

- **Kâhin** yerinde taşıması kapalı dünyadır. Her adımda temsiller, kabuklar, yarıklı nesneler ve ağ dışı nesneler aynıdır; ağ L2'den geçer; başka iş parçacığında aynıdır.
- **Sahneler.** Standart sahnenin küçük boyu (`measured_step` ve yayılmış kutular: tutan adımlar), geçen kutular (tutmayan adımlar), küçük genel sahne (kayıpsızlık).
- **Bozulma.** `measured_step` zincirinde en küçük q ve q < 0,02 tetler ölçülüp yazılır ("5.3"ün ölçüsü).
- **Hız.** `--measure-envelope 200 --widths 0.1`, önce ve sonra bir koşu (T1.27 "Kabul").

## 8. Aşamalar (T1.27b)

- **b1. Taşıma işlemi ve çekirdeğin sınamaları** (bitti). `inplace::same_structure` (sınama 1, 2), `inplace::shell_moves` (sınama 2, 5; ek noktaların afin yeri), `inplace::move_in_place` (sınama 6; `OpKind::Move`, `OpWriter::vertex_move`, `facet_set_plane`). Birim testi `tests/inplace.rs`: ağın kopyasında küçük adımda kabuk yerinde taşınır, ağ L2'den geçer, yüzler yeni kabuğun düzlemini ve alanını alır, günlük geri alınca ağ bit düzeyinde döner; ters dönen yıldız reddedilir. Standart sahnenin küçük boyunda 25 kutunun 24'ü taşındı, 10'unda ek noktalar da (ölçüldü).
- **b2. Dünyaya bağlama ve kuru koşu** (bitti). `World::in_place_trials` (sınama 1–3, 5) ve `gap_before`'da öbür kabuklardan sonra taşıma (4, 6); `UnitPart::Move`. Kâhin `tests/inplace.rs`: standart sahnenin küçük boyunda küçük adımlar (20 kabuk taşındı), geçen kutular (25 denemenin 7'si), küçük genel sahne (denenmedi); her adımda temsiller, yarıklılar, ağ dışı nesneler ve ağda yüzü olan nesneler kapalı dünyanınki, L2. Kurulan kabuk tutmayan denemede `gap_after`'da yeniden kurulur (tutmayan deneme o kadar pahalıdır; ölçüm yazar).
- **b3. Ölçüm ve kabul** (bitti; "9."). Tutmayan denemenin kurduğu kabuk `gap_after`'da kullanılır (`Gap::prebuilt`): duvarları aynıysa yeniden kurulmaz.

## 9. Ölçüm (T1.27b3, 2026-11-25)

- **Yöntem.** `--measure-envelope 200 --widths 0.1`, release, makine boşta. "Önce" dünya bağlantısından önceki commit'tir (`8a535c7`, ayrı çalışma ağacında derlendi), "sonra" son koddur.
- **Hangi koşu.** Beş koşu alındı. Kabulün çifti, aynı koşullarda arka arkaya alınan son ikisidir (önce ve sonra, son kod).
  - İlk "önce" koşusu ile kabuğun yeniden kullanımından önceki ilk "sonra" koşusu birbirinden dakikalarca uzaktı.
  - Bir "sonra" koşusu 16 dakikalık test kümesinin hemen ardından geldi. Kodun dokunmadığı satırlar da yavaşladı (genel sahnenin yüklemesi 856'dan 920 ms'ye, tek gövdenin bütün evreleri %20–25): okunmadı.
- **Gürültü.** Aynı koşuda aynı büyüklüğün iki ölçüsü ayrışabilir. Genel sahnenin tek gövde adımı ana tabloda +%0,3, hücre tablosunun tek dünya satırında +%8'dir. Adım koşudan koşuya ±%10 oynar (`yerinde-tasima.md` "5.5").

**Kabulün satırları** (ms, ortanca; ölçüldü):

| Satır | Önce | Sonra | Değişim | Eşik (K48) |
|---|---|---|---|---|
| Standart sahne, tek kutunun adımı (ana tablo, tek dünya) | 2,04 | 0,29 | 7,0 kat kısa | en az 3 kat: tuttu |
| Genel sahne, tek gövdenin adımı (ana tablo, tek dünya) | 7,53 | 7,55 | +%0,3 | en çok +%5: tuttu |
| Standart sahne, hücre tablosu: tek dünya / 4 hücre | 1,67 / 1,54 | 0,30 / 0,72 | – | eşiksiz |
| Genel sahne, hücre tablosu: tek dünya / 4 hücre | 7,61 / 8,43 | 8,24 / 8,05 | – | eşiksiz |

- **Eklenen işin doğrudan ölçüsü.** Yerinde deneme tutma evresinde koşar. Genel sahnenin tek gövde adımında bu evre 0,143–0,156'dan 0,150–0,168 ms'ye çıktı (beş koşu): +0,01 ms, adımın ~%0,2'si. Öbür evrelere genel sahnede dokunmaz.
- **Okunmayan satırlar** (aynı çift). Yayılmış 10, 50 ve 200 kutu 21,5 / 107,2 / 383,6 ms'den 3,4 / 24,0 / 80,3 ms'ye kısaldı (4,5–6,3 kat); kalabalık kutular da öyle (23,3 / 161,0 / 374,2'den 3,3 / 17,9 / 72,1). Geçen 10, 50, 200 kutu 33,6 / 235,0 / 828,3'ten 30,0 / 181,5 / 620,9 ms'ye. Genel sahnenin 10, 50, 200 gövdesi 138,6 / 846,7 / 2.777 ms'den 133,3 / 851,9 / 2.764 ms'ye.
- **Kabuğun yeniden kullanımı.** Ondan önceki koşuda tutmayan denemenin kabuğu iki kez kuruluyordu. Geçen 10 kutu 27,0'dan 34,7 ms'ye uzamış, genel sahnede 200 gövdenin kurma evresi 63,6'dan 78,0 ms'ye çıkmıştı. Yeniden kullanımla 27,6 ve 34,9 ms oldu.
- **Bozulma** (`tests/inplace.rs`, `--ignored`). Standart sahnenin ortadaki kutusu 40 `measured_step` adımı atar; 39'u yerinde taşındı. Zincirin sonunda ağın tetlerinin en küçük q'su (2,5·10⁻⁹) ve q < 0,02 olanların sayısı (9.331) yerinde taşımasız dünyanınkiyle aynıdır: ölçülebilir bozulma yok.
- **Tutma oranı** (kâhin testleri). Standart sahnenin küçük boyunda küçük adımlarda 20 denemenin 20'si, geçen kutularda 25'in 7'si tuttu. Küçük genel sahnede hiçbiri denenmedi: pozlanmış yapı değişir.
