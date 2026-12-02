# Koni taşıyan taşkın: görüşün örtülü adaylarının taşkında elenmesi

Tür S (K22; T1.9). Görüşün frustumlu taşkını yön bilgisi taşımaz: engelin kenarından dolanıp arkasına geçer, örtülü yüzler aday olur, silüetleri kama kurar, düzenlemeleri kurulur. Bu kâğıt taşkının her tete bir yön konisi taşımasını ve koninin boşaldığı yerde durmasını anlatır. Eleme tutucudur: örtülü bir adayın kalması kabul edilir, görünen kısmı olan hiçbir yüz elenmez (K22). T1.9a koni taşıyan taşkını ölçüm yolu olarak yazdı ve ölçtü ("6."); T1.9b onu görüşün taşkını yaptı (`rust/tetra/src/visibility/cone.rs`, `CameraView::flood`; "7."). Frustumlu taşkın ölçüm ve kâhin yolu olarak kalır (`CameraView::set_cones(None)`). Tek ağın görüşünde konili taşkının adaylarını örtü sıralar ve gizlileri eler (K28, K29, T1.11b; `ortme.md`); örtüsüz konili taşkın ölçüm ve kâhin yoludur (`CameraView::set_cover(false)`).

## 1. Dayanak

- **Koni taşkınının bilinen iki sakıncası tam birleştirme içindir.** 3B'de koni taşkını iki nedenle zor sayılır: yol başına ayrı tutulan koniler bölünür (tet sayısının onlarca katı koni), birleştirmek ise önden arkaya kesin bir sıra ister. Burada koni bölünmez (tet başına sabit sayıda koni, zarfla büyür) ve sıra gerekmez: koniler yalnız büyür, sonuç en küçük sabit noktadır ("4."). Bedeli tutuculuktur: zarf koninin kapsadığından fazlasını taşır.
- **Ne elenir.** Bir tete ancak gözden çıkan ve yalnız işaretsiz, gözden uzaklaşan yüzlerden geçen bir ışın (doğru parçası) varabiliyorsa ulaşılır. Frustumlu taşkın bunu yüz yüz sınar, yönleri bağlamaz: bir yüzden geçen ışınlar ile sonraki yüzden geçenler aynı ışınlar olmayabilir. Koni bu bağı tutar: tete varılan yönlerin dış sınırıdır.
- **Görüşün geri kalanı değişmez.** Kamalar, düzenlemeler, etiketler adayların ve silüetlerin kümesini okur (`parts.rs` `WedgeJob`, `ArrangementJob`); taşkının ulaştığı tetleri okumaz.

## 2. Gösterim

- **Görüntü düzlemi.** f, frustumun dört köşe yönünün ortalamasıdır. f · d > 0 olan her d yönü görüntü düzleminin bir noktasıdır. Frustumun her köşesi için f · c > 0 sınanır; tutmazsa (çok geniş ya da çarpık frustum) taşkın bugünkü taşkındır (`ConeStats::plain`).
- **Eksen.** Bir eksen g, yöne (g · d) / (f · d) görüntü koordinatını verir; bu koordinatın sabit olduğu düzlemler gözden ve f × g doğrusundan geçen bir demettir. Eksenler görüntünün yatayı (sağ kenarların toplamından sol kenarlarınkini çıkaran g) ve dikeyi; dört eksenli gösterimde ayrıca iki köşegendir. f ve g bileşenleri 2²⁰'yi aşmayacak biçimde tamsayıdır (köşe toplamları dörde, köşegenler ikiye bölünür; herhangi bir tamsayı vektörü eksen olabilir).
- **Koni** her eksende kapalı bir [lo, hi] aralığıdır: iki eksende görüntü düzleminin bir dikdörtgeni, dört eksende sekizgeni. Konilerin hepsi frustumun konisinin (köşelerin eksen başına en küçüğü ve en büyüğü) içindedir; frustumun kendisi ayrıca sınanır (bugünkü köşe kodları).
- **Uçlar birikmez.** Her uç ya bir frustum köşesinin ya da gözden bir ağ köşesine giden yönün izdüşümüdür: (f · d, g · d) çifti. Kırpma yeni uç üretmez, var olanlardan seçer ("3.").
- **Kesinlik.** Göz ve köşe ızgaradayken d'nin bileşenleri 2⁴⁰'ı aşmaz: izdüşüm 2⁶²'nin, iki izdüşümün 2×2 belirleyicisi 2¹²⁵'in altındadır. Bütün karşılaştırmalar bu belirleyicinin işaretidir (i128); f64 karar vermez. a ≤ b, belirleyici(a, b) ≥ 0 demektir (ikisinde de f · d > 0).
- **Derin köşe.** Izgaranın altındaki köşenin izdüşümü alınmaz: köşelerinden biri derin olan yüz koniyi kırpmadan geçirir (tutucu; ölçümde sayılır, `ConeStats::unclipped`). Derin gözün demeti yoktur, taşkın bugünkü taşkındır. T1.9b'de derin köşe `Dir` ile aynı yüklemle (`deep::plane_det`, f × g ekseni) kırpabilir.

## 3. Kırpma ve zarf

- **Yüzün yönleri.** Gözü içermeyen bir üçgenin noktalarına giden yönler, köşelerine giden üç yönün konisidir (d₁, d₂, d₃'ün pozitif birleşimleri). Bu, üçgen gözün arkasına taşsa da doğrudur; göz üçgenin bir köşesiyse o köşenin yönü sıfırdır ve katkısı yoktur.
- **Eksen başına kırpma** (`clip_axis`). Yüzün yönleri ekseninin düzlemine izdüşer: w = koni(w₁, w₂, w₃), 2B kapalı bir konidir (yarım düzlem ya da düzlemin tamamı olabilir). wₖ = (f · dₖ, g · dₖ)'dir. Yeni aralık w ∩ [lo, hi]'nin uçlarıdır ve bunlar şunlar arasındadır: [lo, hi]'nin içindeki wₖ'ler (f · dₖ > 0) ve w'nin tuttuğu lo ve hi. Hiçbiri yoksa kesişim boştur. Uç r'yi w'nin tutması: f · dₖ > 0 olan bir wₖ ile aynı doğrultudadır ya da bağımsız bir (wᵢ, wⱼ) çiftinin arasındadır (iki belirleyici işareti). Sıfır izdüşüm (yön eksenin doğrusunda ya da sıfır) hiçbir koşulu sağlamaz.
- **Gözün arkası.** f · dₖ ≤ 0 olan izdüşüm aralığın içinde sayılmaz, ama w'nin bir kenarını kurar: yüzün gözün arkasına ya da yanına taşan kısmı lo ve hi'yi tutarak aralığı korur. Kırpma bu yüzden kesindir: sonuç w ∩ [lo, hi]'nin tam aralığıdır (birim testi örneklerle sınar).
- **Koninin kırpması** her eksende ayrı yapılır; sonuç gerçek kesişimin eksenlere izdüşümlerinin çarpımıdır, onu içerir (tutucu). Bir eksende boşsa koni boştur ve yüz geçilmez.
- **Zarf.** Tete yeniden varılır ve gelen koniyi tutulan koni içermiyorsa tutulan koni ikisinin zarfına büyür (eksen başına küçük lo, büyük hi) ve tet yeniden işlenir.
- **Bilinen zayıflık.** Zarf boşluğu doldurur: engelin iki yanından görülen tetin zarfı aradaki örtülü yönleri kapsar ve o yönlerde sızıntı sürer, çünkü koniyi yalnız saydam yüzler kırpar, işaretli yüzler kırpmaz. Dikdörtgen eğik bir silüetin iki yanını ayıramaz; sekizgen daha az kapsar.

## 4. Tutulan koniler ve sabit nokta

- **Tet başına tek koni** (`Keep::Tet`): bütün gelenlerin zarfı.
- **Yüz başına koni** (`Keep::Face`): tet, varıldığı her yüz için (ve başlangıç için) ayrı bir koni tutar; bir yüzden çıkan koni bunların o yüzle kırpılmışlarının zarfıdır. Zarf kırpmadan sonra alınır: kırpılmışların zarfı, zarfın kırpılmışından dardır.
- **En çok k koni** (`Keep::Most(k)`): hiçbirinin içermediği gelen koni eklenir, onun içerdikleri çıkar; k'yı aşınca gelen koni, zarfın en az ucunu oynattığı koniyle birleşir (eşitlikte ilk). Seçim kesin ve belirlenimcidir.
- **Sabit nokta.** Kırpma ve zarf tekdüzedir (büyük koni büyük sonuç verir); tet ve yüz başına konide sonuç, işlem sırasından bağımsız en küçük sabit noktadır. En çok k konide sonuç sıraya bağlıdır; sıra tek iş parçacığında belirlenimcidir, K4 tutar.
- **Sıra.** Konileri iki tarama taşır, ikincisi topolojik sırayladır ("7."). Sıra sonucu değiştirmez (en çok k koni dışında), yalnız yeniden işlemeyi belirler. T1.9a'nın sıraları (gelen önce, yakın önce; "6.") kuyrukluydu ve kalmadı.
- **Sonlanma.** Uçlar sonlu bir kümeden gelir (köşelerin ve frustum köşelerinin izdüşümleri) ve yalnız dışa doğru oynar; en çok k konide küme, her ekleme önceki kümeyi kapsayan ve ondan büyük bir kümeye geçer. Tet başına tek konide bir tet en çok 1 + 2 · eksen · (uçların alabileceği değer sayısı) kez işlenir (üst sınır); topolojik sırada yeniden işleme yalnız gözden geçen düzlemdeki yüzlerde ve döngülerde olur ("7.").

## 5. Tamlık

- **Taşkın.** Görünür bir p noktasına giden e→p doğru parçası frustumun kapalı içindedir ve yalnız işaretsiz, gözden uzaklaşan yüzlerden geçer. Geçtiği her yüzün kapalı üçgeni parçanın bir noktasını içerir; d = p − e bu yüzden her yüzün yön konisindedir. Başlangıç tetinin konisi frustumun konisiyle karşı yüzün yönlerinin kesişimidir ve d'yi içerir; kırpma kesin ve kapalı olduğu için d her adımda konide kalır. Taşkın p'nin yüzüne d'yi içeren koniyle varır: yüz adaydır.
- **Kenar ve köşe.** Parça bir ağ kenarından ya da köşesinden geçerse taşkın halkadaki tetlerden geçer; her ara yüz o noktayı içerir, d kapalı konide kalır. Kapalılık bu yüzden gereklidir: sınırdaki yön koniye aittir.
- **Nokta nokta.** Gerekçe her görünür nokta içindir, pozitif alan istemez. Kamanın budaması frustumun kesin içindeki her ışının ilk vuruşunun aday olmasına dayanır; ilk vuruş görünür bir noktadır, aday kalır. İzlerin düştüğü yüz de böyledir: iz, silüetin ötesindeki ilk vuruştur.
- **Silüetler** adayların kenarlarıdır, bugünkü kuralla bulunur. Görünen bir kısmı olan silüetin, o kısma varılan bölgeden görülen parçası görünürdür ("3." tamlık): adaydır, silüet bulunur. Elenen adayların silüetleri kördür.
- **Yüzeydeki göz.** Yıldız iki bölgededir; her tetin konisi kendi taşkınında kalır, bölge sınaması değişmez. Gözün kendi yüzlerinin yön konisi düzdür (göz düzleminde): kırpma onu da kesin alır.
- **Açık yüzey.** Açık duvarın işaretleri duvardır (`zarda-acik-duvar.md` "1."); koni yalnız saydam yüzde kırpılır, aday kuralı aynıdır.
- **Derin köşe ve derin göz.** Kırpılmayan yüz koniyi büyütmez, daraltmaz: tutucudur ("2.").
- **Sınanan** (`rust/tetra/tests/camera.rs` `cone_floods_keep_what_is_seen`; T1.9a). Kâhin testinin altı nesne sahnesi, üç nesne ve köşeleri ızgaranın 1–41 bit altına bölünmüş yakın çift, her birinde altı göz; beş gösterim. Konili adaylar frustumlu taşkının adaylarıdır (aynı bölgeyle); 3.000 ışından birinin gördüğü ve görüşte görünen kısmı olan her yüz adaydır; silüetler adaylar üstünde kaba kuvvetin silüetleridir; taze çalışma alanı aynı adayları ve silüetleri aynı sırayla verir; konili taşkınla alınan görüşün parçaları bugünkünün parçalarıdır. Ağ değişmez.

## 6. Ölçüm (T1.9a)

`--measure-core`'un şehirleri ve gözleri (`rust/tetra-viewer/tests/camera.rs` `the_cone_floods_measured`; 2026-11-14, release, ~45 s). Görüş başına frustumlu taşkın ve sekiz gösterim: ulaşılan tet, işlenen tet, adaylar, silüetler, taşkın tek iş parçacığında (üç koşunun en iyisi), bütün görüş 10 işçide (görüntüleyicinin havuzu). "Gizli / görünen": frustumlu taşkının görünen kısmı olmayan adaylarının görünen parçalara oranı. Eleme: o gizli adayların elenen payı. Gösterimler yakın önce sırasıyla; tet ve yüz başına konide gelen önce sırası aynı adayları verir.

| Görüş | Gizli / görünen | Eleme: tet/4 | tet/8 | en çok 3/8 | Taşkın ms: frustum | tet/8 | Görüş ms: frustum | tet/8 |
|---|---|---|---|---|---|---|---|---|
| Ayrık 200, köşe | 0 / 600 | — | — | — | 2,0 | 7,9 | 53,0 | 56,9 |
| Ayrık 200, çatı | 38 / 39 | %47 | %50 | %58 | 0,20 | 0,97 | 4,9 | 5,3 |
| Ayrık 200, sokak | 72 / 8 | %0 | %0 | %0 | 0,22 | 1,40 | 3,6 | 5,0 |
| Ayrık 200, yukarı | 63 / 535 | %22 | %24 | %30 | 1,2 | 7,3 | 43,2 | 48,8 |
| Zeminli 200, köşe | 320 / 55 | %89 | %94 | %95 | 0,91 | 1,49 | 14,4 | 7,7 |
| Zeminli 200, çatı | 48 / 47 | %27 | %27 | %44 | 0,30 | 1,10 | 7,8 | 7,7 |
| Zeminli 200, sokak | 47 / 11 | %100 | %100 | %100 | 0,18 | 0,57 | 10,0 | 3,3 |
| Zeminli 200, yukarı | 73 / 529 | %12 | %14 | %25 | 1,3 | 6,7 | 163,1 | 169,5 |
| Gömülü 200, köşe | 299 / 55 | %94 | %98 | %98 | 1,1 | 1,3 | 16,3 | 6,3 |
| Gömülü 200, çatı | 60 / 18 | %80 | %80 | %88 | 0,44 | 0,73 | 9,2 | 8,4 |
| Gömülü 200, sokak | 66 / 4 | %100 | %100 | %100 | 0,19 | 0,02 | 1,7 | 0,5 |
| Gömülü 200, yukarı | 47 / 555 | %13 | %15 | %19 | 1,5 | 7,5 | 146,9 | 151,9 |
| Ayrık 1.600, sokak | 576 / 22 | %0 | %0 | %0 | 2,7 | 11,1 | 134,3 | 142,8 |
| Ayrık 1.600, çatı | 696 / 33 | %80 | %90 | %93 | 2,4 | 4,2 | 68,3 | 13,2 |
| Ayrık 1.600, köşe | 0 / 4.800 | — | — | — | 14,6 | 79,3 | 1.484 | 1.568 |

- **Görünen parçalar aynı.** 15 görüşün hepsinde, sekiz gösterimin hepsiyle, konili taşkınla alınan görüşün parçaları bugünkünün parçalarıyla birebir aynıdır (`VisiblePart` eşitliği; T1.9b'nin kabulünün ön denemesi). Konili adaylar frustumlu taşkınınkilerdir, görünen her yüz kendi bölgesiyle içlerindedir.
- **Eleme göze bağlıdır.** Zemini olan şehirlerin köşe ve sokak gözlerinde gizli adayların %89–100'ü, gömülü çatıda %80–88'i, 1.600 kutunun çatısında %80–93'ü elenir; o görüşler 10 işçide %9–81 kısalır (1.600 çatı 68,3 → 13,2 ms; zeminli sokak 10,0 → 3,3 ms). Yukarıdan gözlerde gizli aday zaten azdır (0,08–0,14).
- **Ayrık şehrin sokak gözü %0.** Ayrık düzende bütün kutuların tabanı z = 0'dadır, zemin yoktur; göz orta kutunun alt köşesidir, o düzlemdedir. Düzlemdeki ışınlar tabanlar boyunca gider ve kesilmez (K26); göze bakan her yan yüzün alt kenarı nokta olarak görünürdür. Kapalı koni ("5." nokta nokta) bu yüzleri tutmak zorundadır: sınır gösterimin değil, tutucu kuralındır. Aşamalı taşkın da bu kenarlarda durmaz (tet parçanın görünen kısmının kesin içinde değildir).
- **Zeminli çatı %27–44.** Göz şehre çaprazdan ve yukarıdan bakar; kutuların kenarları görüntüde eğiktir. Dikdörtgen eğik bir silüetin iki yanını ayıramaz ("3." zayıflık); sekizgen tek koniyle yardım etmez, üç koniyle %44'e çıkar. Ayrık 200'ün çatısı %47–58'dir.
- **Gösterimler** (taşkın süreleri gelen önce sırasında). Yüz başına koni tet başına koninin adaylarını hemen hep verir (+0–3 puan) ve 1,1–2,0 kat pahalıdır: zarfın kapsadığı fazlalık yüzlerden değil, tetin kendi yönlerinden gelir. En çok 3 koni dikdörtgende 1–11 puan kazandırır, 1,0–2,2 kat pahalıdır. Sekizgen dikdörtgenden 0–10 puan iyidir (köşe gözleri ve 1.600 çatı), taşkını 1,1–1,4 kat uzatır. En çok 3 koniyle sekizgen en çok eler; taşkını tet/8'in 1,3–2,1 katıdır.
- **Yeniden işleme.** Gelen önce sırasında işlenen tet, 29 tetlik gömülü sokak dışında alınanın 2,4–6,5 katıdır (1.600 çatı 46.147 / 7.048); yakın önce bunu tet/8'de 1,0–1,7 katına indirir ve tet/4'ün taşkınını %30–72 kısaltır.
- **Bedel.** Konili taşkın (tet/8, yakın önce) tek iş parçacığında frustumlu taşkının 0,1–6,4 katıdır; elemenin olmadığı ya da az olduğu görüşlerde 10 işçide görüş %4–39 uzar (ayrık 200 köşe 53,0 → 56,9 ms, ayrık 200 sokak 3,6 → 5,0 ms, 1.600 köşe 1.484 → 1.568 ms). Ek süre tek iş parçacıklı taşkındır; kamalar ve düzenlemeler aynı adaylarla aynıdır.
- **Durma koşulu tutar.** Sokak ve çatı gözlerinden ayrık sokakta (200, 1.600) ve zeminli çatıda gizli adayların yarısından azı elenir; ayrık 200'ün çatısı tet/4'te %47'dir (`docs/gorevler/T1.9.md` "Durma"). S16 soruldu; kullanıcı T1.9b–d'yi aldı (K23).

## 7. Görüşün taşkını (T1.9b)

- **Görüş koni taşır.** `CameraView::flood` `Cones::DEFAULT` ile çalışır: tet başına tek koni, sekizgen. `set_cones` başka bir gösterimi ya da frustumlu taşkını (None) seçer; ikisi de ölçüm ve kâhin yoludur. Hücreli taşkın aynı kodu kullanır (`sahne-hucreleri.md` "6.4"): gözün köşe olmadığı başlangıç tetleri ve kapı tetleri frustumun konisinin tamamıyla başlar.
- **İki tarama.** Birinci tarama frustumlu taşkındır, aday aramaz. Aldığı her tete bir yuva verir ve iki alınmış tetin arasındaki her işaretsiz yüzde gözün yanını bir kez bulur (`orient3d`, kesin). Gözün kesin yanında olduğu tet öbürünü besler; göz yüzün düzlemindeyse koni iki yöne geçer, besleme yoktur. İkinci tarama konileri birinci taramanın tetleri üzerinde topolojik sırayla taşır: bir tet, onu besleyen her tet işlendikten sonra işlenir (Kahn). İşlendikten sonra konisi büyüyen tet yeniden işlenir; besleyenler döngü kurarsa sırası gelmeyen ilk tet işlenir (`ConeStats::forced`). Sonuç tarama sırasından bağımsız en küçük sabit noktadır ("4."): adaylar T1.9a'nın tet/8'ininkilerdir.
- **Neden döngü yok.** Kısıtlı Delaunay ağında işaretsiz her yüz yerel Delaunay'dir. Yüzün iki yanındaki tetlerin çevre kürelerinin kuvvet düzlemi yüzün düzlemidir; gözün kuvveti, gözün kesin yanında olduğu tetin küresine göre daha küçüktür (Edelsbrunner'in döngüsüzlük teoremi). Besleme kuvveti artırır, döngü kuramaz. Ölçümde yeniden işleme yalnız gözün bir düzlemde çok yüzle durduğu ayrık sokak gözündedir (200 kutu: 1.660 tetin 109'u; 1.600 kutu: 11.905 tetin 933'ü, 78 zorlama).
- **Denenen ve bırakılan.** Kuvveti (f64) anahtar yapan öncelik kuyruğu: kutuların köşeleri eş kürelidir, ince tetlerde yuvarlama sırayı bozar; tetlerin %25–35'i yeniden işlendi ve yığın işlem başına ~100 ns tuttu.
- **Bedel.** İkinci tarama ağı ve ağ boyu dizileri okumaz. Yuvada köşelerin izdüşüm yerleri, her yüzün ötesindeki yuva ve yüzün oradaki sırası, işaretli yüzler durur; birinci tarama bunları tetin kaydı önbellekteyken yazar. Koni yığında kırpılıp yuvaya katılır, kopyalanmaz; karşılaştırmaların seçimi atlamasızdır. Görüşün içinde taşkın soğuk önbellekle başlar: bellek ayak izi işlem sayısından çok tartar.
- **Ölçüm** (`rust/tetra-viewer/tests/camera.rs` `the_cone_floods_measured`; 2026-11-15, release, ~30 s). Taşkın tek iş parçacığında (üç koşunun en iyisi), görüş 10 işçide (iki taşkının görüşü sırayla, beşer koşunun en iyisi). Gizli / görünen ve eleme "6."daki gibidir.

| Görüş | Gizli / görünen | Eleme | Taşkın ms: frustum | koni | Görüş ms: frustum | koni | Fark |
|---|---|---|---|---|---|---|---|
| Ayrık 200, köşe | 0 / 600 | — | 1,25 | 3,21 | 56,8 | 57,8 | +1,0 ms (+%2) |
| Ayrık 200, çatı | 38 / 39 | %50 | 0,20 | 0,40 | 5,3 | 4,8 | −0,5 ms |
| Ayrık 200, sokak | 72 / 8 | %0 | 0,25 | 0,53 | 3,8 | 4,1 | +0,3 ms |
| Ayrık 200, yukarı | 63 / 535 | %24 | 1,23 | 2,69 | 47,8 | 49,9 | +2,1 ms (+%4) |
| Zeminli 200, köşe | 320 / 55 | %94 | 1,00 | 1,19 | 15,6 | 7,4 | −%53 |
| Zeminli 200, çatı | 48 / 47 | %27 | 0,31 | 0,52 | 7,5 | 7,5 | +0,1 ms |
| Zeminli 200, sokak | 47 / 11 | %100 | 0,21 | 0,29 | 10,6 | 3,1 | −%70 |
| Zeminli 200, yukarı | 73 / 529 | %14 | 1,33 | 2,67 | 174,8 | 176,3 | +1,5 ms (+%1) |
| Gömülü 200, köşe | 299 / 55 | %98 | 1,60 | 1,38 | 15,8 | 7,3 | −%54 |
| Gömülü 200, çatı | 60 / 18 | %80 | 0,49 | 0,56 | 9,3 | 8,4 | −%9 |
| Gömülü 200, sokak | 66 / 4 | %100 | 0,24 | 0,22 | 1,8 | 0,7 | −%59 |
| Gömülü 200, yukarı | 47 / 555 | %15 | 1,69 | 2,99 | 165,3 | 168,8 | +3,5 ms (+%2) |
| Ayrık 1.600, sokak | 576 / 22 | %0 | 3,04 | 4,92 | 140,8 | 143,7 | +2,9 ms (+%2) |
| Ayrık 1.600, çatı | 696 / 33 | %90 | 3,19 | 3,18 | 73,5 | 14,1 | −%81 |
| Ayrık 1.600, köşe | 0 / 4.800 | — | 19,28 | 37,90 | 1.658 | 1.657 | −0,7 ms |

- **Görünen parçalar aynı** 15 görüşün hepsinde; konili adaylar frustumlu taşkınınkilerdir ve görünen her yüzü bölgesiyle içerir.
- **Süre kabulü tutar** (K23: elemenin olmadığı görüşlerde en çok %5 ya da 0,5 ms). Ayrık 200'ün köşesi +1,0 ms, sokağı +0,3 ms; 1.600'ün sokağı +2,9 ms, köşesi −0,7 ms. Elemenin az olduğu yukarıdan gözler +%1–4'tür. 10 işçili görüşün gürültüsü 50 ms'lik görüşte ±3 ms'dir (aynı hesabın iki ölçümü).
- **Taşkın** tek iş parçacığında frustumlu taşkının 0,9–2,6 katıdır (T1.9a'nın tet/8 yakın öncesi 0,1–6,4 katıydı). Birinci tarama frustumun bütün tetlerini gezer: koninin erken söndüğü gömülü sokakta taşkın 0,02 ms yerine 0,22 ms'dir; görüş yine %59 kısalır.
- **Gösterim** sekizgen kaldı. Dikdörtgen taşkını ~%15 kısaltır, elemesi 0–10 puan düşüktür ("6.").
- **Adlandırma iki ağda farklı olabilir** (B-4, K24). Yerel ağ ile yeniden kurulan ağın kâhini (`rust/tetra/tests/loading.rs`) bir görüşte bir halka köşesini iki ağda, gözden geçen aynı düzlemi adlandıran iki ayrı kenarla adlar; yeri aynıdır. Koni ağa bağlı bir dış sınırdır, eleme iki ağda farklıdır. O kâhin de K20'deki gibi iki anahtarı eş sayar (`rust/tetra/tests/common/compare.rs` `Names`).

## 8. Zarlardan geçen koni (T1.9c)

- **Devir** (`through.rs` `SectorFlood::flood`; `sahne-hucreleri.md` "6.4").
  - Önceki hücrenin zara değen her teti konisini (`CameraView::cone_of`: tetin konilerinin zarfı), kutusunun hücrelerin ortak yüzünde bıraktığı dikdörtgene giden yönlerle kırpar (`ConeWork::clip_to_quad`: dikdörtgenin iki üçgeni, bugünkü kırpma).
  - Kapı bu kırpıntıların zarfını tutar (`Handed`).
  - Sonraki hücrenin kapı teti, kutusu kapının bir kutusuna değiyorsa kapının zarfını kendi dikdörtgenine giden yönlerle kırpar ve onunla başlar; bir şey kalmazsa başlamaz.
- **Neden aynı koni.** Bütün hücrelerin taşkınının gözü ve frustumu aynıdır: eksenler (`Pencils`) aynıdır, koniler hücreler arasında karşılaştırılır. Dikdörtgenin köşeleri ızgara noktalarıdır; izdüşümleri köşelerinki gibi kesindir.
- **Neden kırpma.** Önceki hücrenin zarı geçen tetleri o ağda iridir: öbür hücrenin nesneleri orada yoktur. Koniler yalnız zarflanınca 49 kutuda tek bir aday elendi (98 → 97). Darlığı kapı tetinin kendi dikdörtgeni verir: önce kırpmadan, kutu başına zarfla da aynı adaylar çıktı.
- **Neden kapı başına zarf.** Kapı tetinin değdiği kutular çoktur (iri tetler). Değdiği her kutunun konisini birleştirmek 1.600 kutuda taşkını 1,2–2,9 ms uzattı (köşe yakınındaki gözde 4,9 → 6,6 ms), adaylar kapı başına zarfla aynıdır. Koni ayrıca yalnız başlayabilecek tet için kurulur: frustumun dışındaki ya da sınırın dışladığı teti taşkın zaten almaz (`CameraView::may_start`).
- **Tutucu.** Konisi olmayan bir tet (konisiz taşkın, derin göz) kapıya frustumun konisini verir. `SectorFlood::set_hand_over(false)` T1.9b'nin kapısıdır: ölçüm ve kâhin yolu.
- **Sınanan** (`rust/tetra/tests/sector_view.rs`). 49 kutu 1×1, 2×2 ve 3×2 hücrede yedi gözle:
  - devirli adaylar devirsizlerin alt kümesidir, aynı bölgeyle; silüetler de;
  - görünen her yüz aday kalır, görünen parçalar tek ağınkidir (K20);
  - kapı teti azalabilir.

  Adaylar 21 görüşün 9'unda azalır: 133 → 123, 42 → 36, 151 → 145, 169 → 152, 98 → 89 (tek ağda 87, 12, 90, 86, 40).

## 9. Ölçüm (T1.9d)

- **Tek ağ** (`rust/tetra-viewer/tests/camera.rs` `the_cone_floods_measured`, `--measure-core`'un şehirleri ve gözleri; 2026-11-15; görüş 10 işçide). "7."nin tablosunu tekrarladı. Görünen parçalar 15 görüşte aynıdır.
  - Gizli adayların yarısından çoğu elenen görüşler %9–80 kısalır: 1.600 kutunun çatısı 71,7 → 14,3 ms, zeminli ve gömülü köşe 15,1 → 7,1 ve 17,3 → 7,6 ms, zeminli ve gömülü sokak 10,6 → 3,0 ve 1,9 → 0,8 ms. Az elenenler (%14–27) −%4 ile +%1'dir.
  - Elemenin olmadığı görüşler +0,2 ile +14,2 ms, en çok +%5'tir (ayrık 200 köşe +2,7 ms, 50 ms'lik görüşün gürültüsü ±3 ms; 1.600 köşe +14,2 ms, +%1).
  - Kör kamalar (hiçbir koşusu görünmeyen silüetin kaması) frustumlu taşkında 1.600 kutunun çatısında 1.765 / 1.810, zeminli sokakta 93 / 156; koniyle 218 / 263 ve 4 / 20.
- **Hücreler** (`rust/tetra/tests/sector_view.rs` `the_views_through_the_membranes_measured`; 2026-11-15; hücreli görüş 10 işçide, üç görüşün en iyisi; frustumlu taşkın (T1.6), devirsiz koni (T1.9b), devirli koni (T1.9c)). 1.600 kutuluk ayrık şehir:

| Görüş | Adaylar | Görüş ms |
|---|---|---|
| 2×2, hücre içi çatı | 3.452 / 2.106 / 1.932 | 1.407 / 646 / 566 |
| 2×2, zar yakını | 2.880 / 1.863 / 1.863 | 526 / 286 / 290 |
| 2×2, köşe yakını | 74 / 68 / 68 | 7 / 8 / 9 |
| 2×2, küp köşesi | 4.787 / 4.700 / 4.700 | 941 / 949 / 943 |
| 3×2, hücre içi çatı | 3.702 / 2.498 / 2.295 | 1.531 / 813 / 723 |
| 3×2, zar yakını | 3.664 / 3.005 / 2.947 | 893 / 686 / 667 |
| 3×2, köşe yakını | 2.508 / 2.105 / 1.840 | 520 / 439 / 378 |
| 3×2, küp köşesi | 4.986 / 4.903 / 4.897 | 1.042 / 1.048 / 1.048 |

- **Okunuşu.**
  - Devir görüşü %3–14 kısaltır; elemesi olmayan görüşlerde fark gürültü içindedir. Taşkın tek iş parçacığında devirle −0,6 ile +0,7 ms değişir (on beş taşkının en iyisi).
  - Koni hücreli görüşü küp köşelerinde değiştirmez, öbür görüşlerde T1.6'nınkinin 1,3–2,5 kat altına indirir.
  - Hücreli görüş 10 işçide tek ağınkinin 0,9–1,2 katıdır. Hücre içi çatıda 4,6–6,0 katıdır: aday tek ağınkinin ~3 katı kalır (692'ye karşı 1.932–2.295). Kapı tutucudur: zarı geçen tetlerin kutuları iridir.
  - 49 kutuda görüşler 2–15 ms'dir, ms'lik farklar yuvarlamadadır.
