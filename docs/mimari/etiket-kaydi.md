# Tet kamerasının etiket kaydı

Tür S (T3.1, T3.4a; K58, K60, K63, K67, K68, K75). Faz 3'ün ilk kaydı: bir şehir, bir kamera yolu ve her karede tet ağı kamerasının kesin görüşü. Kaydın amacı ve kapsamı `noral-gorunurluk.md` "2."dedir; burada komut, biçim ve A, B, C'nin girdisinin kayıttan çıkarılışı yazılır. Kod `rust/tetra-viewer/src/labels.rs`'tedir.

## 1. Komut

- **Yeri.** Görüntüleyicinin başsız bir kipidir: `tetra-viewer --export-labels <dosya> [kutu] [--seed <n>] [--path walk|stream|roam|streets|<pozlar.txt>] [--per <n>] [--cells] [--clutter] [--view-threads <n>] [--layout <düzen>] [--gap <kip>]` (`main.rs`'in başı). Gerekçe: şehri pencerenin yüklediği gibi yükleyen yol (`measure::load_with`: y yukarı, yarık nesnelerden önce), görüşün işçi havuzu ve gezer gözün kayıtlı yolu (`measure::walk_poses`) görüntüleyicinin kasasındadır; ayrı bir ikili aynı kitaplığı çağırır, yeni bir şey getirmez. T3.2 kaydı aynı kasada okur (`labels::read`).
- **Varsayılan.** Şehir panelinin "ayrık, zeminli" düzeni (`apart-floor`), 100 blok, tohum 1, "zarf, w = 0,01" (`e0.01`), kayıtlı yol, 10 işçi (K60, K63). 101 nesne (zemin ve 100 kutu), 1.212 üçgen. Dinlenen şehirde kesişme yoktur; zarf hareketli karelerde iş görür.
- **Kamera yolu.** `walk`: gezer gözün kayıtlı yolu (`gezer-kamera.md` "6."), dört bölümde 75'er poz (`--per` başka sayı verir). `stream`: akış yolu, sokak düzeyinde dört bölümde 570 poz (T3.6; `akis-ve-pop-in.md` "3."). `roam`: eğitim verisinin gezer ve rastgele pozları, sahne tohumundan (`model.md` "1."; `--per` yarısı, varsayılan 150). `streets`: akış modelinin büyük şehrinin sokak düzeyindeki yürüyüşü, sahne tohumundan (T3.4f6, K85; `akis-modeli.md` "12."; `--per` poz sayısı, varsayılan 300). Dosya: satır başına bir poz, `x y z yaw pitch [bölüm]` (görüntüleme koordinatı ve derece, `--eye-at` ve `--look` gibi). İlk pozun gözü pozun yerindedir; sonraki her göz bir öncekinden pozuna adımla yürür ve karşılaştığı yüzeyin önünde durur (`Visibility::step_eye`, `gezer-kamera.md` "5."). Kamera her karede 60° düşey açı ve 16 / 9 en boy oranıdır (1920 × 1080).
- **Karışık cisimler** (`--clutter`; T3.4a, K75): şehrin yerine eğitim verisinin genel örtüşme sahnesi; `kutu` küçük cisim sayısıdır (varsayılan 32, ≈1.500 üçgen). `walk`, `stream` ve `streets` şehir ister.
- **Hücreler** yalnız `--cells` ile yazılır: B ve C'nin hız ölçümündeki çizim verisidir (`hiz-payi.md`), eğitim verisi değildir (K68). Varsayılan kayıt eğitimin kaydıdır.
- **Çıktı.** Kayıt dosyası ve rapor: süreler, dosyanın FNV-1a 64 karması, kayıttan geri okunan A, B ve C girdisinin boyları ("5."). Kayıtta süre yoktur: aynı girdi işçi sayısından bağımsız olarak aynı baytları verir (K4).

## 2. Biçim ve sahne

- **Metin.** UTF-8, satır sonu LF, sözcükler tek boşlukla ayrılır; her satırın ilk sözcüğü türüdür. Kayan sayılar okununca aynı biti veren en kısa yazılışlarıdır. Yeni dış bağımlılık yoktur (K6, K8). Sürüm ilk satırdadır (`tetra-labels 3`); okuyucu 2 ve 3'ü okur, başkasını reddeder. Sürüm 2 hücreleri isteğe bağlı yaptı (K68); sürüm 3 nesnenin açıklığını ve karışık sahnenin içbükey cisim sayısını ekledi (T3.4j).
- **Koordinatlar.** *Dünya:* nesnelerin çekirdeğe verildiği çerçeve; şehir üreticisinin z yukarı çerçevesi y yukarıya döndürülmüştür ((x, y, z) → (x, z, −y)). *Izgara:* çekirdeğin tamsayı küpü [0, 2⁴⁰]³; g = (w − merkez) · ölçek + 2³⁹, 2¹⁶'nın katına yuvarlanır (`grid::SceneMap`). *Görüntüleme:* d = g / 2⁴⁰ − 0,5.

| Satır | Sözcükler |
|---|---|
| `tetra-labels` | sürüm |
| `scene` | düzen (ya da `clutter`), kutu (ya da küçük cisim) sayısı, tohum, yarık kipi (`off`, düzey ya da `e<w>`): sahne kimliği; karışık sahnenin içbükey cismi varsa sonda `c<sayı>` |
| `cells` | `yes` ya da `no`: parçalar görünen hücreleriyle mi yazıldı |
| `geometry` | uygulanan adım sayısı, ağ özeti (16 onaltılı), nesne sayısı, kaynak üçgen sayısı: geometri sürümü |
| `map` | dünyadan ızgaraya eşleme: merkez (3), ölçek |
| `object` | kimlik, ad, kaynak köşe, kaynak üçgen, kaynaştırılmış köşe, tutulan üçgen ve yüz sayıları; temsili açık mı (`open` ya da `closed`: çekirdeğin `Surface::is_open`'ı) |
| `pose` | dönüşüm: q (x, y, z, w), t (3) ve dönme merkezi c (3); p = R(q)(p₀ − c) + c + t (`world::Pose`) |
| `p`, `t` | kaynak köşe (dünya) ve kaynak üçgen (köşe indisleri): nesnenin girdisi |
| `w` | temsilin kaynaştırılmış köşesi: ızgara noktası (kesin) ve ona kaynaşan ilk kaynak köşe |
| `k` | temsilin tutulan üçgeni: üç `w` indisi (dışa dönük), kaynak üçgeni, nesnedeki yüzü |
| `f` | nesnenin yüzü (düzlemsel parça): tamsayı dış normal (3) ve n · g = sabit |
| `path` | yolun adı, kare sayısı |

- **Açıklık.** Yarıklı kabuk ya da açık girdi açıktır: göz cisimlerin dışındayken yalnız böyle bir nesnenin yüzü arkasından görünür (K96). Sürüm 2 kaydında sözcük yoktur; okuyucu onu tutulan üçgenlerin tek üçgenli kenarından bulur (aynı üçgenlerde çekirdeğin sözüyle aynıdır, `tests/dataset.rs`).
- **Yüz.** Nesnenin düzlemsel parçası, kesin eş düzlemli komşu kaynak üçgenlerinin birleşimidir (`kurallar-tet-agi.md` "2." Yüzey yerleştirme). Yüzler nesne başına `f` satırlarının sırasıyla numaralanır; bir yüzün kaynak üçgenleri `k` satırlarındaki karşılıklarıdır. Kutu ve zemin 12 üçgen, 6 yüzdür.

## 3. Kare

| Satır | Sözcükler |
|---|---|
| `frame` | kare numarası, yolun bölümü |
| `eye` | gözün ızgara noktası (kesin) |
| `look` | bakış (3), yukarı (3), düşey açı (radyan), en boy oranı: kameranın istendiği hâli |
| `frustum` | dört köşe yönü, tamsayı (4 × 3; `Frustum::corners`): sol alt, sol üst, sağ üst, sağ alt; yan düzlem i'nin normali cᵢ × cᵢ₊₁ |
| `failed` | görüş tamamlanamadı: çekirdeğin kural adı; karenin başka satırı yoktur |
| `part` | görünen parça: görülen yüz (nesne, yüz), görülen taraf (0 dış, 1 iç; K26), `whole` ya da `partial`, sahip, halka ve hücre sayıları |
| `o` | parçanın her sahibi (nesneler artan): nesne, onun yüzü, taraf |
| `r` | halka: köşe sayısı; ardından köşeleri |
| `v` | halka köşesi bir nesne köşesidir: nesne, `w` indisi, ızgara konumu (f64, kesin) |
| `x` | halka köşesi gözden geçen iki düzlemin yüz düzlemiyle buluşmasıdır: iki düzlem adı, ızgara konumu (f64) |
| `c` | hücre: köşe sayısı n, 3n sayı; yüz düzleminde dışbükey çokgen. Parçanın altında yalnız `cells yes` kayıtta |
| `unknown` | tanık ışını kurulamayan hücreler (`Source::Unresolved`): nesne, yüz, hücre sayısı; ardından `c` satırları |
| `end` | parça ve çözülemeyen hücre sayısı |
| `done` | kare ve başarısız görüş sayısı (dosyanın son satırı) |

- **Parça kaynak üçgene bağlıdır.** `part` satırının (nesne, yüz) çifti o yüzün `k` satırlarını, onlar kaynak üçgenleri verir. Parça bu üçgenlerin birleşiminin içindedir. Paylaşılan yüzde her sahibin yüzü `o` satırındadır; görülen, içeriden görülen ilk sahip ya da ilk sahiptir (`seen_owner`).
- **Düzlem adları** (`PlaneKey`): `e<nesne>.<a>.<b>` gözden ve nesnenin a–b kenarından geçen düzlem (`w` indisleri, artan); `f<i>` frustumun yan düzlemi i; `o<onaltılı>` yalnız bu ağın adlandırdığı düzlem. `v` ve `e` adları ağdan bağımsızdır (`gezer-kamera.md` "1."); `o` değildir.
- **Halkalar** yüzün yönündedir (ilk sahibin dış normali), her biri en küçük köşe anahtarından başlar, halkalar o anahtara göre sıralıdır; eşdoğrusal köşe yoktur. Hücrelerin birleşimi parçanın görünen bölgesidir; halkalar onun sınırıdır.
- **Bütün yüz** (`whole`). Parçanın halkaları, yüzün kaynak üçgenlerinin sınır kenarlarından zincirlenen döngülerle aynıysa yüz bütün görünür: her halkanın köşeleri bu nesnenin köşeleridir ve döngü olarak (başlangıçtan ve yönden bağımsız) yüzün bir sınır döngüsüdür. Karşılaştırma anahtarlar üzerindedir, geometri yeniden hesaplanmaz (K6). Kural tutucudur: sınırında eşdoğrusal köşe olan yüz bütün görünse de `partial` olur (C'de kesin parçası çizilir, görüntü aynıdır); `partial` olan yüz hiçbir zaman bütün değildir. Çözülemeyen hücresi olan yüz `whole` olmaz.
- **Gizli yazılmaz** (K67). Hiçbir görünmeyen yüz, örten ya da gizli hücre kayıtta yoktur; görünmeyen yüzler sahnenin `f` satırlarından kayıtta adı geçenler çıkarılınca bulunur. Çözülemeyen hücreler görünürlüğü bilinmeyen bölgelerdir, gizli sayılmaz ("2."; `noral-gorunurluk.md` "2.").

## 4. A, B ve C'nin girdisi

Kusursuz etiketle ölçümün (T3.2; `noral-gorunurluk.md` "4.") girdisi her kare için kayıttan çıkar. `labels::read` kaydı okur, `labels::inputs` boylarını verir, `Record::facet_triangles` bir yüzün üçgenlerini ızgara noktalarıyla verir.

| Yol | Kayıttan çıkan |
|---|---|
| A | Görünür yüz listesi: karenin `part` satırlarındaki (nesne, yüz) çiftleri; çizilen, onların `k` üçgenleridir (köşeler `w` satırlarından, görüntüleme dönüşümüyle). Derinlik testi kısmi yüzlerin sırasını çözer |
| B | Kesin parçalar: her parçanın `c` hücreleri, birinci köşeden yelpaze (n − 2 üçgen), derinlik tamponsuz. Halkalar sınırı ve köşe anahtarlarını verir |
| C | Sınıflar: `whole` yüzlerin `k` üçgenleri ve `partial` yüzlerin hücreleri (kesin kırpmanın sonucu), tamponsuz. Gizli sınıf sahnenin yüzlerinden görünenler çıkarılınca bulunur |

- **Çözülemeyen** hücreli kare raporda ayrı sayılır; A, B ve C onu görünmeyen sayar, T3.2 böyle kareleri ayrıca yazar.
- **Başarısız görüş** (`failed`) karenin girdisini vermez; sayısı `done` satırında ve raporda yazılıdır.
- **B ve C** hücreli kayıt ister (`--cells`); A ve sınıflar hücresiz kayıttan da çıkar.
- **Eğitim verisi** (K67, K68). Hücresiz kayıt: sahne bir kez (kimlik, geometri sürümü, kaynak üçgenler, dönüşümler, temsil ve yüzler), her karede göz, frustum, görünen parçaların yüzleri, sahipleri, halkaları ve köşe anahtarları, bütün ya da kısmi ve çözülemeyen bölümlerin işareti. Hareketli sahnede dönüşümler ve geometri sürümü karede değişir ("7.").
- **Kameranın tamamı** kayıttadır: göz ve frustum kesin, istenen bakış f64. Aynı sahne kimliğiyle kurulan şehirde (`scene`, ağ özeti `geometry`'de) her karenin görüşü kayıttan yeniden alınır; çizim için şehir kurulmaz.

## 5. Ölçüm

Ölçüm makinesinde (K3), release, varsayılan sahne ve yol (300 kare). Süreler ms; sorgu tet ağı kamerasının görüşüdür (oturumun görüş isteği), yazma karenin satırlarının kurulması ve dosyaya yazılmasıdır.

| Bölüm | Sorgu, 10 işçi: ortanca | %95 | en uzun | toplam | 1 işçi: ortanca | en uzun | toplam |
|---|---|---|---|---|---|---|---|
| Sokakta | 2,2 | 6,5 | 8,6 | 214 | 3,7 | 13,6 | 382 |
| Şehrin üstünde | 7,5 | 25,9 | 27,4 | 733 | 27,2 | 93,6 | 2.437 |
| Kutuya iniş | 0,0 | 6,9 | 7,4 | 111 | 0,0 | 19,3 | 309 |
| Kutudan çıkış | 2,1 | 3,1 | 3,4 | 137 | 6,4 | 11,1 | 369 |
| Bütün yol | 2,2 | 17,3 | 27,4 | 1.195 | 6,0 | 93,6 | 3.496 |

- **Yazma.** Kare başına ortanca 0,33 ms, %95'i 2,9, en uzunu 4,9 ms; 300 karede 194 ms (sorgunun 10 işçideki toplamının %16'sı). Şehrin yüklemesi 24 ms, sahne bölümünün yazılması 2,2 ms. Komutun bütünü ~2 s.
- **Boy.** Hücreli kayıt 21,7 MB; hücreler %82'sidir (98.097 hücre, 17,8 MB), halka köşeleri %15, sahne 0,1 MB. Hücresiz (eğitim) kaydı 3,9 MB'tır. 25.600 blokta hücresiz kayıt 44,5 MB, çoğu sahne. 300 karede 10.718 parça: 2.021 bütün, 8.697 kısmi; başarısız görüş, reddedilen adım ve çözülemeyen hücre yoktur.
- **Kare başına girdi** (ortanca; en büyük kare parantezde). A: 21 yüz, 42 üçgen (219, 438). B: 21 parça, 331 üçgen (3.896). C: 3 bütün yüz, 6 üçgen ve 18 kısmi yüz, 295 üçgen (52 ve 167 yüz, 104 ve 3.088 üçgen). Kutuya inişte göz çatıda durur, yalnız çatıyı görür (ortanca 1 parça).
- **Aynılık.** Kayıt 1, 4 ve 10 işçide ve iki koşuda bayt bayt aynıdır. Sürüm 2'nin FNV-1a 64 karması hücreli `7e56e06cf1e3b9e7`, hücresiz `e6340ecbcd52c581` (1 ve 10 işçi).

## 6. Sınama

`rust/tetra-viewer/tests/labels.rs` ve `labels.rs`'in birim testleri.

- **Aynılık** (K4). 16 bloklu zeminli şehirde kayıtlı yolun 12 pozu: 1 ve 3 işçide ve ikinci koşuda aynı baytlar. Varsayılan sahnenin 300 karesi 1 ve 10 işçide (`--ignored`, release).
- **Geri okuma ve bağlar.** Kayıt okunur; her parçanın yüzü nesnesindedir, görülen sahip sahiplerdendir, yüzün kaynak üçgenleri vardır.
- **Alan kâhini** (yalnız testin f64 hesabı). Her parçanın halkalarının ve hücrelerinin alanı aynıdır; parça ancak ve ancak alanı yüzünkine eşitse `whole`'dur. Varsayılan kayıtta 10.718 parçanın hepsi tutar.
- **Hücresiz kayıt** hücreli kaydın hücreleri çıkarılmış hâlidir ve daha küçüktür.
- **Yol dosyası** ve duvar: yukarıdan aşağı inen göz bir yüzeyin önünde durur. Okuyucu başarısız kareyi, sürümü, `cells` satırını ve sayaçları denetler.

## 7. Açık noktalar

- **B'nin üçgenleri.** B hücreleri yelpaze olarak çizer; üçgenleri A'nınkinin ~8 katıdır. Halkaların en az üçgenlemesi daha küçüktür ama geometri ister (K6), çekirdekte yazılır. T3.2 hazır parçanın çizimini hücrelerle ölçer; fark önemliyse kullanıcıya sorulur.
- **Hareketli sahne** (K68). Kayıt bugün dinlenen şehrindir: dönüşümler ve geometri sürümü sahnede bir kez yazılır. Hareketli sahnenin kaydı her karede değişen nesnelerin dönüşümlerini ve geometri sürümünü de yazar (yeni bir sürüm); hareketli sahnenin kaydı açılınca eklenir.
- **Silüet çatlakları.** Komşu hücrelerin ortak köşeleri ayrı hesaplanır; tamponsuz çizimde T bağlantıları kalabilir (`noral-gorunurluk.md` "4."). T3.2 sayar.
- **Üçgen düzeyi.** Bağ yüz düzeyindedir: bir yüzün hangi kaynak üçgeninin görünür bölgeye değdiği yazılmaz. Model üçgen düzeyinde çalışacaksa (T3.4) çekirdekte hücrenin kaynak üçgeni tutulur. B'nin ve kesişen cisimlerin kaplaması da bu bağı ister (`noral-gorunurluk.md` "7.", kaplama).
- **Veri hacmi.** Hücresiz kayıtla 100 blokta 300 kare 3,9 MB'tır; 100 bin görüş ~1,3 GB eder (hesap). Gerekirse T3.4 ikili biçime geçer.
