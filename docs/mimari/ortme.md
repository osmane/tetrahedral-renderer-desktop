# Örtme: görünen yüzeylerin arkasına geçmeyen görüş

Tür S (K28, K29, K30; T1.11). Koni taşıyan taşkın (`konili-taskin.md`) tutucudur: tet başına tek sekizgen, engelin iki yanından gelen yönlerin zarfını alır ve şehirde örtülü yüzlere sızar (B-7). K28 görüşün görünen yüzeylerin arkasına geçmemesini ister: görünmeyen aday ve silüeti kalmaz; tek istisna kapalı kurala göre görünen, alanı sıfır olan yüzdür. Bu kâğıt iki kesin yöntemi, T1.11a'nın seçtiği yöntemin kesinliğini ve tamlığını, iş birimlerini ve ölçümünü anlatır. Örtü `rust/tetra/src/visibility/cover.rs`'tedir; T1.11b onu tek ağın görüşünün taşkını yaptı (`CameraView::flood_with`; K29). `set_cover(false)` T1.9'un konili taşkınıdır, ölçüm ve kâhin yoludur. Hücreli görüşte örtü hücrelerin birleşik adaylarına uygulanır (T1.11c; "5.").

## 1. Ölçüt

- **Aday kümesi.** Görüşün adayları kapalı kurala göre görünen bir noktası olan yüzlerin tamamıdır, ne eksik ne fazla:
  - *Tamlık* (`konili-taskin.md` "5."): kapalı kurala göre görünen her nokta aday kalır. Kamanın budaması buna dayanır: frustumun kesin içindeki her ışının ilk kesildiği yer bir adaydır. Alanı sıfır görünen yüz de bu yüzden kalmalıdır: kama düzleminde demetin ilk vurduğu kesit odur.
  - *Kesinlik* (K28): görünen parçası olmayan her aday kapalı kurala göre görünen bir noktaya sahiptir; alanı sıfırdır. Başka gizli aday kalmaz.
- **Kapalı kural.** Gözden p'ye giden doğru parçası bir yüzeyi kesmiyorsa p görünür: bir yüzün içinden geçmez, bir yüzeyin iki yanını birleştiren bir kenardan ya da köşeden geçmez (yüzey orada ışının iki yanında süreklidir). Bir silüeti sıyırmak, bir yüz boyunca onun düzleminde gitmek kesmez (K26).
- **Alanı sıfır görünen yüzler.** Göz birçok yüzün düzlemindeyse (ayrık şehirde z = 0 tabanları) o düzlemdeki ışınlar kesilmez ve yan yüzlerin alt kenarları görünür; aynı düzlemde duran iki silüetin arasından geçen ışın ötedeki yüzün bir doğrusunu ya da noktasını görür. Bunlar kural gereği adaydır ("4." sınıflar).

## 2. İki yöntem

### 2.1 Kesin koniler (2B çekirdeğin karşılığı)

- **Yöntem.** Tet, varıldığı yolların koni listesini taşır. Koni gözden geçen düzlemlerle sınırlı kapalı dışbükey bir çokgendir; yüzden geçerken yüzün konisiyle kesin kırpılır, gelen koni listede onu içeren bir koni varsa atılır. 2B çekirdekte `gorusKonisiAdaylari` aynı işi açı aralıklarıyla yapar.
- **Kesinlik yapıdan gelir.** Bir yolun konisindeki d yönünün ışını yolun yüzlerinin kapalı üçgenlerinden geçer; ardışık iki yüz aynı tetin yüzleridir, ışın parçası o tetin kapalı içinde kalır ve bir yüzeyi kesmez. Aday ancak kapalı kurala göre görünen bir noktası varsa aday olur; tamlık T1.9'unkiyle aynıdır.
- **Risk koni sayısıdır.** Yol başına koni, önündeki tetlerin kenar izdüşümleriyle bölünür. Boş havada (r uzaklıktaki h boylu tet) bir yüzün konisini önündeki ~r/h tetin kenarları keser: tet başına onlarca ile yüzlerce koni (hesap). İçerme sınaması parçaları atmaz, çünkü yolların konileri birbirini içermez, döşer. Birleştirme ancak birleşim dışbükeyse kayıpsızdır; bir köşenin çevresindeki üç parça ikişer ikişer dışbükey birleşmez.
- **Bedel.** Çokgenin köşeleri iki düzlemin kesişimidir: her kırpma `plane_det` ister (i128'i aşan belirleyici, f64 süzgeçli). Sekizgenin aralık kırpması i128'de birkaç çarpımdır.
- **Ölçüm yolu** (`cover.rs` `exact_cone_flood`): yol başına kapalı koniler, içerme sınamasıyla; gözün düzlemindeki yüzden koni geçirmez (o yüzün konisi düzdür). Ölçüm "4."tedir: tet başına ortalama 19–102 koni, en çok 4.380; taşkın 0,1–29 s, T1.9b'ninki 0,3–3 ms. Adaylar örtününkilerle aynıdır (gözün taban düzleminde durduğu ayrık sokak dışında: düz konileri geçirmediği için orada yalnız 8 aday bulur). Yöntem süre ölçütünün binlerce kat dışındadır; kayıpsız birleştirme sayıyı ancak birleşimi dışbükey olan parçalarda düşürür.

### 2.2 Önden arkaya örtü

- **Yöntem.** Varılan işaretli yüzler örtüdür. Bir aday, ondan yakın adayların açık konilerinin birleşimi frustumdaki konisini örtüyorsa ve örtünün sınırında kalan doğrular ve noktalar bir yüzeyi kesen kenarlarda ve köşelerde kesiliyorsa gizlidir ("3."). Doğruluk sıraya bağlı değildir: bütün adaylar bilindiğinde sınama kesindir.
- **Neden yeter.** Bir ışının ilk kestiği yer kapalı kurala göre görünür; orayı içeren yüzler adaydır (T1.9'un tamlığı). Gizli bir yüzün her yönü bu yüzden yakın bir adayın açık konisinde ya da bir adayın kesen kenarında veya köşesindedir.
- **Taşkında örtü.** Aynı sınama tetin konisine uygulanırsa örtülen tet işlenmez ve taşkın görünen yüzlerin arkasına geçmez. Sıra (T1.9b'nin topolojik sırası) yalnız ne kadar erken eleneceğini belirler: bir tetin örtüsü önündeki adaylar taranınca tamamlanır. Sınama tet başına, aday başına olduğu kadar pahalıdır. T1.11a örtüyü aday başına, taşkından sonra ölçtü ("4."); taşkın bugünkü gibi haritanın ucuna kadar gider.

## 3. Örtü: aday başına kesin sınama

- **Görüntü.** Gözden geçen düzlemler normalleriyle tutulur (ızgara noktalarında bileşenler 2⁸¹'in altında). Bir birimin konisi, kenarlarından ve gözden geçen düzlemlerin kapalı iç yanlarıdır; frustumun dört yan düzlemiyle kesişimi görüntünün dışbükey bir çokgenidir. Köşe iki düzlemin kesişim doğrusudur: s (n₁ × n₂), s = sign det(f, n₁, n₂) ileri bakar. Köşenin bir düzleme göre yanı s · det(m, n₁, n₂)'dir (`plane_det`). Bütün kararlar bu işaretlerdir; çokgen kırpması (Sutherland–Hodgman) yeni köşeyi iki düzlemin adıyla kurar, koordinat üretmez. Düzlemlerin f64 karşılığı bir kez çevrilir; süzgeç ve kesin hesap `plane_det`'inkidir (`plane_det_f64`).
- **Birimler** (T1.11b). Aday yüzün düzlem içi üçgenleri kesin dışbükey çokgenlere birleşir: iç kenarlar anahtar sırasıyla gezilir; iki parça, birleşimleri kenarın iki ucunda da kesin aynı yana dönüyorsa birleşir (yüzün düzleminde, normalin en büyük bileşeni boyunca izdüşümde, ızgara koordinatlarıyla tam sayı yönelimi). Kesin dışbükey iki parça en çok bir kenar paylaşır, birleşimleri tek çokgendir; 180°'lik köşe kalmaz, birimin her kenarı ağın bir kenarı ya da yüzün bir iç kenarıdır (işareti kenarla taşınır). Birimin açık konisi yüzün iç kenarlarından geçen ışınları da içerir; onlar yüzün içinden geçer, keser. Kutu yüzü tek dörtgendir; yüzün içindeki köşeler (Steiner noktaları) birleşmeyi sınırlar. Ölçüm şehirlerinde birimler üçgenlerin %45–66'sıdır.
- **Yakın birim.** h birimi g'den yakındır: ikisini ayıran bir düzlem (iki birimin düzlemleri ve birer kenarlarından geçen düzlemler; ayırma ekseni sınaması, bu sırayla ve çapraz çarpımlar gerektikçe) gözü h'nin kesin yanında bırakır ve göz ikisinin arasında değildir. Ayrık iki dışbükey kümede bu, ikisine de değen her ışında h'nin önce geldiğini söyler. Aynı düzlemdeki iki yüz ve gözü ayıran düzlemde bırakan çiftler yakın sayılmaz. Paralel düzlemler yüzlerin gcd'ye indirilmiş normalleriyle tanınır (iki normalin çapraz çarpımı i128'e sığmaz). Değerler i128'dedir (2¹²⁵'in altında). h'nin düzleminin ekseni bir yüzün bütün birimleri için aynı kararı verir (düzlem ve normalin yönü ortaktır): h'nin önde olmadığını söylerse o yüzün öbür birimleri atlanır.
- **Çıkarma.** g'nin konisinden her yakın h'nin açık konisi çıkarılır: P ∖ açık(H) = ∪ᵢ P ∩ {hᵢ ≤ 0} ∩ {hⱼ ≥ 0, j < i}, kapalı parçalar. Bir parçanın alanı, kırpan düzlemin kesin iç yanında bir köşesi kaldıkça sürer. Pozitif alanlı bir parça kalırsa yüz görülür (`Verdict::Seen`).
- **Örnek yön** (T1.25c; `docs/mimari/gorus-evreleri.md` "6.2"). En az 16 yakın birimi olan birimde çıkarmadan önce örnek yönler denenir (`free_direction`): frustumdaki çokgenin merkezinden köşelerine ve kenarlarına doğru, f64 yönün yakınındaki tamsayı yön kesin sınanır. Yön çokgenin kenar düzlemlerinin kesin içinde ve her yakın birimin kapalı konisinin kesin dışındaysa çevresi hiçbir çıkarmayla gitmez: karar `Seen`. Yakın birimler alana göre sıralıdır, son örten önce sınanır: örtülü örnek çoğu kez ilk birimde düşer. Tek fark parça sınırıdır: orada bugünkü yol `Unknown`, örnek `Seen` der; ikisi de adayı tutar. Örnekle görülen birimler `CoverStats::sampled`'dadır.
- **Kalıntı.** Alanlı parça kalmazsa kalanlar yakın birimlerin kenarları üstündeki doğru parçaları ve noktalardır. Bir doğru parçasından onunla aynı doğrudaki kesen kenarların açık içi çıkarılır (kenarın yanındaki iki kenarın düzlemlerinin kesin iç yanları); kalan pozitif uzunluklu parça görünürdür. Noktada önündeki kesen kenar ve köşelere bakılır. Frustumun yan düzleminde kalan parça açık frustumda değildir, sayılmaz. Görünür bir şey kalırsa yüz alanı sıfır görünür (`Verdict::Thin`), kalmazsa gizlidir (`Verdict::Hidden`).
- **Yüzün iç kenarı.** Bir yüzün düzlem içi üçgenlemesinin iç kenarı (iki üçgeninde geçen kenar) ağın kenarı olmayabilir; içinden geçen ışın yüzün içinden geçer, keser.
- **Kesen kenar.** p q kenarının içinden geçen ışın gözün ve kenarın düzlemindedir ve kenarın ötesinde bu düzlemin gözün karşısındaki yarısına girer. Halkanın bir teti o yarıyı tutar, ancak p + (p − e) noktası tetin kenardaki kapalı kamasındaysa; orient3d(p, q, w, p + (p − e)) = −orient3d(p, q, w, e) olduğu için karar gözün kendi yanlarıyla verilir, yeni nokta kurulmaz. O tetin bölgesi adayın görüldüğü bölge değilse ışın yüzeyi keser. Yarı düzlem bir halka yüzündeyse iki tetten biri o bölgedeyse kesmez (yüz boyunca gitmek). Köşede aynı sınama yıldızla yapılır: v + (v − e) tetin v'deki kapalı konisinde mi.
- **Tamlık.** Bir parça ancak yakın bir adayın açık konisinde ya da kesen bir kenar veya köşede ise atılır; ikisinde de ışın yüzün önünde bir yüzeyi keser. Kapalı kurala göre görünen nokta atılmaz.
- **Kesinlik.** Gizli bir yüzün her yönünde ışının ilk kestiği yer kapalı kurala göre görünür ve adaydır; o aday yüzden yakındır. Yer adayın içindeyse yön onun açık konisindedir ve çıkarılır; kenar ya da köşeyse orası kesen bir kenar ya da köşedir. Bu yüzden kalan her parça kapalı kurala göre görünür bir yöndür: tanığıdır.
- **Tutucu kalan durumlar** (yüz tutulur, `Verdict::Unknown` ya da kesmeyen sayılır): ızgaranın altında köşesi olan yüzler (sınanmaz, örtmez); gözü bütün ayırma düzlemlerinde bırakan çiftler; 4.096'yı aşan parça; açık nesnenin duvarı (bölge değiştirmez, kenarı kesen sayılmaz).
- **Eşleme.** Birimler görüntünün 32 × 32 kutusuna f64 sınırlarıyla (genişletilmiş) yerleştirilir; kutular yalnız hangi çiftlerin sınanacağını seçer. Gözün arkasına uzanan birim bütün görüntüyü kaplar. 64'ten çok kutu kaplayan birim kutulara yazılmaz, büyükler listesine girer: her birim onunla eşlenir, kendisi her birimle eşlenir.
- **İş birimleri** (T1.11b; K29). Kurulum (düzlemler, birimler, kutular) taşkından sonra çağıran iş parçacığındadır (`CoverSetup::begin`). Her aday bir iş birimidir (`CoverJob::sort`): kurulumu yalnız okur, sonucu bir değerdir (`Sorted`: karar, tanık, sayılar); iş parçacığının kendi çalışma alanında koşar (`CoverScratch`: damgalar, parça alanları, kenar ve köşe ötesi bölgelerin önbelleği; önbellek kurulumun kimliğiyle tazelenir). Görüş birimleri işçilere verir (`ViewWork::covers`; görüntüleyicide en çok kutu kaplayan önce), kararları adayların sırasıyla toplar; görüş işçi sayısından bağımsızdır (`units_done_on_other_threads_give_the_same_view`).
- **Sınanan** (`rust/tetra/tests/camera.rs` `the_cover_keeps_what_is_seen`; `cone_floods_keep_what_is_seen`'in 8 sahnesi, 48 göz). Örtünün tuttuğu adaylar T1.9'unkilerdir, aynı bölgeyle; ışın kâhininin gördüğü ve görünen parçası olan her yüz kalır; bütün yüzlerin sınandığı görüşlerde bir yüz ancak görünen parçası varsa görülür (`Seen`); silüetler kalan adaylar üstünde kaba kuvvetinkilerdir; taze çalışma alanı aynısını verir; örtüyle alınan görüşün parçaları T1.9'un taşkınınkilerle aynıdır.
- **Tanık.** Alanı sıfır görünen yüzün kalan parçası tanığıdır (`Witness`: doğru parçası ya da nokta, düzlemlerin normalleriyle; `CameraView::cover_witnesses`). `Witness::holds` bir tam sayı yönün tanıkta olup olmadığını işaretlerle söyler. Yürüyüşle denetim (`rust/tetra-viewer/tests/camera.rs` `the_thin_facets_are_seen_by_walks`, `walk_witnesses`): ince yüzün üçgenlerinin kenarlarındaki ızgara noktalarından yönü tanıkta ve açık frustumda olanlara gözden yürünür; yürüyüş hiçbir yüzeyi kesmez. Ters denetim: gizli yüzlerin açık frustumdaki köşelerine yürüyüş kesilir.

## 4. Ölçüm (T1.11a, T1.11b)

`rust/tetra-viewer/tests/camera.rs` `the_cover_measured` (2026-11-15, release, ~20 s; `--measure-core`'un şehirleri ve gözleri). Görüş başına T1.9'un konili taşkını ve görüşün örtülü taşkını (sol / sağ). Gizli: görünen parçası olmayan aday. İnce: tanığı doğru parçası / nokta olanlar, ayraçta yürüyüşle görülenler. Taşkın evresi: görüş 10 işçide taşkından sonra kesilmiş (beşin en iyisi), ayraçta örtünün birimleri 10 işçide; kalan fark kurulumdur. Taşkından sonra: görüş eksi taşkın evresi; elemesiz gözlerde iki görüşün bu kısmı aynı işi yapar, farkı gürültüdür. Görüş: 10 işçide, beşin en iyisi, iki görüş sırayla. Görüşün parçaları 15 görüşün hepsinde aynıdır; örtü bir yüzü ancak görünen parçası varsa görür (`Seen`).

| Görüş | Gözdeki yüz düzlemi | Aday | Gizli | Silüet | Kör kama | Görünmeyen nesnenin silüeti | İnce | Taşkın evresi ms | Taşkından sonra ms | Görüş ms | Fark |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Ayrık 200, köşe | 0 | 600 / 600 | 0 / 0 | 1.200 / 1.200 | 212 / 212 | 0 / 0 | | 2,8 / 4,0 (0,65) | 49,7 / 48,8 | 52,5 / 52,8 | +0,3 ms (+%1) |
| Ayrık 200, çatı | 3 | 58 / 39 | 19 / 0 | 132 / 88 | 83 / 39 | 39 / 0 | | 0,34 / 0,51 (0,08) | 4,3 / 3,5 | 4,7 / 4,0 | −0,7 ms (−%14) |
| Ayrık 200, sokak | 202 | 80 / 80 | 72 / 72 | 220 / 220 | 133 / 133 | 193 / 193 | 66 / 6 (72) | 0,49 / 0,76 (0,13) | 3,4 / 3,3 | 3,9 / 4,0 | +0,1 ms (+%3) |
| Ayrık 200, yukarı | 0 | 583 / 535 | 48 / 0 | 1.166 / 1.070 | 369 / 273 | 30 / 0 | | 2,5 / 3,6 (0,57) | 44,0 / 40,7 | 46,5 / 44,3 | −2,2 ms (−%5) |
| Zeminli 200, köşe | 0 | 74 / 55 | 19 / 0 | 148 / 110 | 56 / 18 | 36 / 0 | | 1,11 / 1,47 (0,21) | 5,3 / 5,0 | 6,4 / 6,4 | +0,0 ms |
| Zeminli 200, çatı | 3 | 82 / 47 | 35 / 0 | 155 / 90 | 98 / 33 | 57 / 0 | | 0,47 / 1,20 (0,48) | 6,9 / 2,8 | 7,3 / 4,0 | −3,3 ms (−%45) |
| Zeminli 200, sokak | 203 | 11 / 11 | 0 / 0 | 20 / 20 | 4 / 4 | 0 / 0 | | 0,25 / 0,38 (0,04) | 2,4 / 2,4 | 2,6 / 2,8 | +0,2 ms (+%6) |
| Zeminli 200, yukarı | 0 | 592 / 529 | 63 / 0 | 1.184 / 1.058 | 388 / 262 | 68 / 0 | | 2,5 / 3,9 (0,75) | 158,8 / 152,0 | 161,3 / 155,9 | −5,4 ms (−%3) |
| Gömülü 200, köşe | 0 | 62 / 55 | 7 / 0 | 124 / 110 | 34 / 20 | 14 / 0 | | 1,23 / 1,57 (0,17) | 5,5 / 5,1 | 6,7 / 6,7 | +0,0 ms |
| Gömülü 200, çatı | 5 | 30 / 18 | 12 / 0 | 51 / 28 | 31 / 8 | 23 / 0 | | 0,49 / 1,19 (0,15) | 7,4 / 7,0 | 7,9 / 8,2 | +0,3 ms (+%4) |
| Gömülü 200, sokak | 205 | 4 / 4 | 0 / 0 | 3 / 3 | 1 / 1 | 0 / 0 | | 0,16 / 0,24 (0,03) | 0,5 / 0,5 | 0,6 / 0,8 | +0,1 ms |
| Gömülü 200, yukarı | 0 | 595 / 555 | 40 / 0 | 798 / 753 | 127 / 82 | 19 / 0 | | 2,7 / 4,8 (0,99) | 146,0 / 146,2 | 148,7 / 150,9 | +2,2 ms (+%2) |
| Ayrık 1.600, sokak | 1.602 | 598 / 594 | 576 / 572 | 1.764 / 1.757 | 1.145 / 1.138 | 1.703 / 1.696 | 487 / 85 (561) | 5,1 / 7,6 (1,88) | 133,7 / 134,7 | 138,7 / 142,3 | +3,5 ms (+%3) |
| Ayrık 1.600, çatı | 3 | 105 / 33 | 72 / 0 | 263 / 82 | 218 / 37 | 178 / 0 | | 3,2 / 4,6 (0,22) | 9,5 / 3,6 | 12,7 / 8,2 | −4,5 ms (−%35) |
| Ayrık 1.600, köşe | 0 | 4.800 / 4.800 | 0 / 0 | 9.600 / 9.600 | 1.794 / 1.794 | 0 / 0 | | 37,0 / 50,8 (5,56) | 1.537 / 1.553 | 1.574 / 1.604 | +30,7 ms (+%2) |

- **Gizli adaylar.** Gözün hiçbir yüz düzleminde durmadığı ya da birkaç düzlemde durduğu 13 görüşün hepsinde örtü bütün gizli adayları eler; görünmeyen nesnelerin silüetleri 0'a iner, kör kamalar %0–83 azalır. Kalan gizli adaylar yalnız ayrık sokak gözlerindedir: göz 202 ve 1.602 yüzün düzleminde (kutuların tabanları z = 0'da), yan yüzlerin alt kenarları o düzlemden görünür. Bunlar alanı sıfır sınıfıdır (`Thin`); tanıkları çoğunlukla taban düzlemindeki doğru parçalarıdır. Ayrık 200'de 72'nin hepsi, 1.600'de 572'nin 561'i yürüyüşle görüldü; kalan 11 nokta tanığından ızgara noktası geçmez. 1.600 kutuda 4 gizli aday elenir. Öbür sokak gözlerinde (zeminli, gömülü) göz zeminin ve tabanların düzlemindedir ama gizli aday yoktur.
- **Sınırlar.** Parça sınırı (4.096) aşılmadı; sınanmayan yüz (`Unknown`) yoktur.
- **Süre ölçütü, elemesiz gözler** (K28, K29). Altı görüşte görüş +0,0…+3,5 ms uzar; hepsi payın içindedir (ayrık 200 köşe +0,3 / pay 2,6 ms, ayrık 200 sokak +0,1 / 0,5 ms, 1.600 sokak +3,5 / 6,9 ms, 1.600 köşe +30,7 / 79 ms). Gürültüsüz bedel taşkın evresinin artışıdır: ayrık 200 köşe +1,2 ms, sokak +0,27 ms, zeminli sokak +0,13 ms, gömülü sokak +0,08 ms, 1.600 sokak +2,5 ms, köşe +13,8 ms; o da payın içindedir. 50 ms'lik görüşte taşkından sonraki aynı iş iki koşu arasında ±3 ms oynar.
- **Eleme olan gözler.** Çatılarda görüş %14–45, ayrık ve zeminli yukarıda %3–5 kısalır (gizli adayların kamaları kördür, demetleri erken kesilir; düzenlemeleri küçüktür). Zeminli ve gömülü köşede fark yoktur. Gömülü çatıda +0,3 ms (+%4), gömülü yukarıda +2,2 ms (+%2) uzar: az aday elenir (12, 40), gömülü zeminin 2.034 üçgenlik yüzünün kurulumu (birleştirme ~0,3 ms, 939 birim ~0,3 ms) kazancı aşar. K28 bu gözlere eşik koymaz; K30 bu iki gözün uzamasını kabul etti.
- **Bedelin parçaları.** Birimler 10 işçide 0,03–5,6 ms'dir; kalan kurulumdur (ayrık 1.600 köşede ~8 ms, 4.800 aday ve 8.668 birim). İş birimlerine bölünce, dışbükey birimler, `plane_det_f64` (birimlerin süresi yarıya iner), büyükler listesi ve yüz düzeyinde atlama (çiftler gömülü çatıda 28.618 → 509, zeminli çatıda 34.831 → 3.115) bedeli düşürdü. T1.11a'nın sırayla koşan, üçgen başına ölçüm yolu elemesiz gözlerde görüşü +%6–23 uzatıyordu (ayrık 200 sokak +2,1 ms); kararları ve parçaları T1.11b'ninkilerle aynıdır.
- **Kesin koniler** (`exact_cone_flood`, 200 kutu; 1.600 kutu birkaç dakikayı aşacağı için ölçülmedi):

| Görüş | Konili tet | Tet başına koni | En çok | Geçiş | ms |
|---|---|---|---|---|---|
| Ayrık 200, köşe | 7.656 | 31,7 | 3.471 | 377.991 | 7.800 |
| Ayrık 200, çatı | 784 | 41,6 | 740 | 54.411 | 478 |
| Ayrık 200, yukarı | 7.730 | 65,7 | 4.380 | 783.162 | 29.470 |
| Zeminli 200, köşe | 1.245 | 31,3 | 717 | 85.969 | 778 |
| Zeminli 200, sokak | 730 | 101,6 | 3.201 | 106.191 | 4.137 |
| Gömülü 200, çatı | 409 | 28,7 | 321 | 18.172 | 125 |

  Adaylar 12 görüşün 11'inde örtününkilerle aynı sayıdadır (iki bağımsız kesin yöntem); ayrık sokakta yalnız 8'dir ("2.1").

## 5. Hücreli görüş (T1.11c)

- **Yer.** Hücrelerin taşkınları adaylarını yüz kimliğiyle birleştirdikten sonra (`sahne-hucreleri.md` "6.4" Aday ve bölgesi) birleşik küme bir kez sıralanır (`SectorFlood::flood_with`); gizliler düşer, silüetler kalanlarla evlerinde bulunur. `SectorFlood::set_cover(false)` T1.9c'nin taşkınıdır, ölçüm ve kâhin yoludur.
- **Kaynaklar** (`CoverSource`). Bir adayın birimleri, evinin ağındaki yüzünden kurulur; kesen kenar ve köşe sınamaları birimin evinin ağında yapılır; bölgeler görüşün genel numaralarıyla karşılaştırılır (hücrenin her sahip kümesinin numarası). Gözün ve frustumun bütün hücrelerde aynı olduğu için düzlemler, görüntü ve kutular ortaktır.
- **Neden evin ağı yeter.** Bir kenarın ötesindeki bölge kenara değen nesnelerce belirlenir; onlar kenarın nesnesinin bileşenindedir ve bileşen evinde bütündür.
- **Sıra gerekmez.** Sınama bütün adaylar bilindiğinde kesindir ("2.2"); hücreler arası sıra yalnız taşkında örtü için gerekirdi, o alınmadı (K29).
- **İşçiler.** Adaylar görüşün işçilerinde iş birimidir (`SectorWork::covers`; görüntüleyicide tek ağınkiyle aynı havuz).
- **Sınanan** (`rust/tetra/tests/sector_view.rs` `check`; 49 kutu, 1 × 1, 2 × 2 ve 3 × 2 hücre, yedi göz). Tek hücre tek ağın örtülü adaylarını ve silüetlerini verir. Çok hücrede tek ağın görülen (`Seen`) adayları hücrelerde de görülür, aynı bölgeyle; yalnız birinde kalanlar incedir (B-8: iki taşkın alanı sıfır görünürlükte farklı yerlerde eksiktir). Görünen parçalar tek ağınkidir (K20). Devirli taşkının örtülü adayları devirsizinkilerin alt kümesidir. Örtü 3 × 2 hücrede adayların %33–95'ini tutar.
- **Ölçüm** (T1.11d; `rust/tetra/tests/sector_view.rs` `the_views_through_the_membranes_measured`, 2026-11-15, ~105 s; 49 ve 1.600 kutu, 2 × 2 ve 3 × 2, dört göz; 10 işçi, üçün en iyisi; önce T1.9c'nin taşkını, sonra örtüyle). Parçalar her görüşte tek ağınkidir.

| Görüş | Hücreli aday önce / sonra | Hücreli görüş ms | Tek ağ görüşü ms |
|---|---|---|---|
| 1.600, 2 × 2, çatı içi | 1.932 / 45 | 569 / 73 | 116 / 43 |
| 1.600, 2 × 2, zar yanında çatı | 1.863 / 81 | 286 / 49 | 248 / 73 |
| 1.600, 2 × 2, köşe yanında çatı | 68 / 42 | 9 / 9 | 6 / 6 |
| 1.600, 2 × 2, küp köşesi | 4.700 / 4.271 | 932 / 877 | 1.005 / 951 |
| 1.600, 3 × 2, çatı içi | 2.295 / 49 | 715 / 89 | 112 / 42 |
| 1.600, 3 × 2, zar yanında çatı | 2.947 / 217 | 666 / 125 | 562 / 122 |
| 1.600, 3 × 2, köşe yanında çatı | 1.840 / 256 | 377 / 132 | 385 / 125 |
| 1.600, 3 × 2, küp köşesi | 4.897 / 4.399 | 1.040 / 968 | 996 / 944 |

  49 kutuda görüşler 2–14 ms'dir, fark gürültü içindedir. Örtüden sonra hücreli görüş 1.600 kutuda tek ağınkinin 0,67–2,1 katıdır (önce 0,9–6,4).

## 6. Sonra

- **Kurulumun payı.** Büyük yüzlerin birleştirmesi göze bağlı değildir: yüzün üçgenleri ve noktaları değişmedikçe görüşler arasında saklanabilir. Kurulum adaylar arasında işçilere de verilebilir. İkisi de ölçülmedi.
- **Taşkında örtü** ("2.2") taşkının kendisini kısaltır; tet başına bedeli ölçülmeden alınmaz (K29).
