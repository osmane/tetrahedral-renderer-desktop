# Zarflı sahnede yerinde taşıma ve kabuğun parça düzeyinde güncellenmesi

Tür S (K32, K48): C (T1.26, "3.") ve A (T1.27, "2."; tasarımı ve ölçümü `yerinde-tasima-tasarim.md`) uygulandı. Fikirlerin kaynağı `gpu-shape-overlap-lines` deposunun (bundan sonra "GPU projesi") hareket yoludur. O proje yalnızca okunur; yolları `gpu:` önekiyle yazılır. Sayıların türü yanlarındadır: ölçüldü, hesap ya da tahmin. Örtüşmede yalnız zarf kullanılır (K32). Ön ölçüm "5."tedir ve tekrarlanmaz (K48).

## 1. Bağlam

- **Zarf.** Örtüşen iki nesneden sırada sonraki düzenlemeye girmez. Yüzeyi, duvarlarının zarfından (E = ∪(T ⊕ C_w), C_w eksenlere hizalı küp) uzak kalan kafes hücreleriyle açık kabuk olarak yerleşir. Eğri kısıt olmaz, hiçbir şey yuvarlanmaz (`rust/tetra/src/world/gap.rs`, `rust/tetra/src/intersect/envelope.rs`).
- **Adımın bedeli ağ yazımıdır.** Standart sahnede tek kutunun adımı 1,80 ms'dir: silme 0,84, kurma 0,32, yerleşme 0,66 ms (ölçüldü; `zarf-hizi.md` "4.").
- **Taşınan nesne her adımda baştan yerleşir.** Etkilenen nesneler ağdan çıkar ve yeni temsilleri yeniden yerleşir (`rust/tetra/src/world/local.rs`).
  - Değişmeyen kabuk yerinde kalır, ama bu kural yalnız taşınmayan komşular içindir.
- **GPU projesinin hareketi** (gpu K97).
  - Nesnenin köşeleri ağın köşeleridir ve tetleriyle birlikte taşınır.
  - Ağ yalnız olayda yazılır: bir tet ters döndüğünde ya da bir kesişim doğup öldüğünde.
- **Zarf bu fikri sadeleştirir.** GPU projesinde hareketi zorlaştıran, iki nesnenin ortak noktalarıydı (gpu K104, K118–K120). Zarfta eğri kısıt değildir. Her kısıt ve her ek nokta tek bir nesnenindir ya da hiçbir nesnenin değildir.

## 2. A: yerinde taşıma (T1.27)

Tasarımı (T1.27a: kapsam, sınamaların sırası, ek noktaların yeni yeri, işlem, hücreler, sabit dosyalar, aşamalar) `yerinde-tasima-tasarim.md`'dedir.

Pozu değişen nesne için önce yerinde taşıma denenir; tutmazsa bugünkü yol (çıkarma ve yeniden yerleşme) koşar. Tutmayan adımın sonucu bugünkünden farklı değildir; yeni bir başarısızlık türü eklenmez.

### 2.1 Sınamalar

Sırayla; biri tutmazsa bugünkü yol koşar.

1. **Temsil aynı.** Pozlanmış hazırlık, hareketle eşlenince aynı köşeleri, üçgenleri, girdi üçgenlerini ve parçaları verir. `prepare_posed`, dönmede ızgaraya yuvarlanan köşelerin bozduğu eş düzlemliliği parçaları kırarak ve yıldız köşesi ekleyerek karşılar (K30). Gruplama değişirse ağdaki parça kayıtları yeni temsile uymaz.
2. **Kabuk aynı.** Yarıklı nesnede yeni pozdaki kabuk bugünkü gibi kurulur ve eskisiyle karşılaştırılır: aynı girdi üçgenleri, aynı kafes hücreleri, aynı üçgenleme. Kafes üçgenin kendi orta nokta kafesidir; hücre boyu L∞ ile seçilir. Bu, "14.4"ün taşınan nesneye genişlemesidir.
3. **Paylaşım yok.** Nesnenin köşeleri ve parçaları başka nesnenin değildir (`Mesh::vertex_objects`, `Facet::owners`).
4. **Önce komşular.** Adımın yeniden yerleştireceği nesneler önce çıkarılır: kabuğu değişen komşular, durumu değişenler. Taşınan nesneyi duvar alan komşunun eski kabuğu ağdayken yıldız sınaması boşuna tutmaz ("5.2").
5. **Yıldız pozitif.** Taşınan köşelere değen her tetin yeni pozdaki yönelimi kesin hesaplanır (süzgeç ve i128). Hepsi kesin pozitifse ağ yeni pozda geçerlidir. Bir tet sıfır ya da negatifse bugünkü yol koşar; başlayan her örtüşme bu yüzden bugünkü yoldan geçer.

### 2.2 Taşınanlar ve yazılanlar

- **Taşınanlar.**
  - Nesnenin köşeleri ve kabuğunun köşeleri (girdi üçgenlerinin kafes noktaları) yeni poza gider.
  - Kenar ve parça ek noktaları kesin orta noktalardır. Yeni yerleri tanımlarından (iki uç) kesin hesaplanır; ızgarada 16 boş bit vardır (`rust/tetra/src/grid.rs`).
  - Tanım bugün kayıtta yoktur: köşe kaydı türü, kaynağı ve doğumu tutar (`VertexRecord`). Tasarım tanımın nereden okunacağını seçer: yeni kayıt ya da kısıt parçalarının soy zinciri.
  - Nesnenin köşeleri yerleşmenin köşeleri ile parçalarının düzlem içi üçgenlemesindeki köşelerdir (`Placement::vertices`, `Facet::triangles`).
  - Serbest noktalar (sahne noktaları, kalıntılar, hacim ek noktaları) yerinde kalır.
- **Yazılanlar.**
  - Köşelerin konumu.
  - Parça kayıtlarının düzlemi (`Facet::normal`, `offset`): dönmede değişir.
  - Nesnenin kutusu.
  - Sahip kümeleri, işaretler ve kısıt kayıtlarının bağlantısı değişmez.
- **İşlem kabı.** Konum yazımı yeni bir ağ işlemidir. İşlem kabından, işlem kaydından (Kurma paneli kaydı yeniden oynatır) ve geri alma günlüğünden geçer. Çekirdeğin değişmez kuralları bağlar (`docs/kurallar-tet-agi.md` "2.").

### 2.3 Dayanak

- **Geçerlilik.** Sınırı sabit ve bütün tetleri pozitif ağ bire birdir. İşaretli yüzler ancak ağın ortak öğelerinde buluşur, yani yeni kesişim doğmamıştır. GPU projesinin tespiti aynı dayanağı kullanır (`gpu:docs/mimari/ag-kesisim.md`).
- **Delaunay'dan uzaklaşan ağ sonraki işlemleri bozmaz.**
  - Kısıtlı ekleme boşluğu yıldız sınamasından ve köşe korumasından geçirir (`rust/tetra/src/ops/insert.rs`, `enforce_star`, `keep_vertices`).
  - Silme dolguyu yazmadan önce kesin sınar; tutmazsa çevirme ve koni yedekleri var (`rust/tetra/src/ops/remove.rs`).
  - Denetim kısıtlı ağda `kisitli-delaunay` kuralını uyarı sayar (`rust/tetra/src/audit.rs`).

### 2.4 Aynı ağ (K4, K10)

- Yerinde taşıma ağın bağlantısını adımların tarihine bağlar; yerel kip zaten bağlıdır. İş parçacığı sayısı sonucu değiştirmez.
- Temsiller, kabuklar ve örtüşmeler kâhine eşit kalır, çünkü kabuk saf işlevdir.
- Adımlı satırların ağ özetleri değişebilir (`hareket.txt`, `yerel.txt`, `yarik.txt`, `olcek.txt`). Yenilenmeleri gerekçesiyle kullanıcıya sorulur.
- Yerinde taşımanın yalnız zarflı kipte mi, her kipte mi deneneceği tasarımın seçimidir. Sabit dosyalara etkisi buna bağlıdır.

### 2.5 Bozulma (B)

- **Yedek yol bozulmayı giderir.** Bozulma yalnız taşınan köşelere değen tetlerdedir. Bugünkü yol bu köşeleri siler; bozulan bölge pertürbe Delaunay dolgusu ve eklemesiyle baştan kurulur.
  - GPU projesinde bu yoktu: yeniden yerleşme Delaunay'sız bölmelerle yapılıyordu. Kalıcı, kısıtlı ağda 411 karede 1.322 tet döndü; her karede baştan kurulan ağda 8 (ölçüldü, gpu; `gpu:docs/mimari/ucgen-temsil-hareket.md` "16.", `gpu:docs/mimari/kalici-ag.md` "9.").
- **Kalite eşiği ve yeni tetlerde kalite geçişi** (gpu `src/mesh/quality.wgsl`, `gpu:docs/mimari/kalite.md`; bu depoda kalite iyileştirmesi yok). Ön ölçümde gerekmedi ("5.3"). Uzun yerinde dizilerde bozulma ölçülürse yeniden düşünülür.
- **Kalite ölçüsü** GPU projesininkidir: q = 6√2 · V / l_max³ (düzgün tet 1).

## 3. C: kabuğun parça düzeyinde güncellenmesi (T1.26)

### 3.1 Sorun ve öneri

- **Sorun.** Kabuğun birimi nesnedir: duvarlarından biri değişince bütün kabuk çıkar ve yeniden yerleşir. Büyük gövdenin kabuğu boyunca onu kesen her gövdeye bağlıdır (B-13).
- **GPU projesinin birimi üçgendir** (gpu K96, K97). Olayda yalnız olaylı üçgenler kaldırılır; kaldırılan bölgenin sınırı yerinde durur.
- **Öneri.** Kabuğun yerleşme birimi parça olur. Adımdan önceki ve sonraki kabuğun değişen parçalarının kabuk üçgenleri çıkar ve yeniden yerleşir; öbür parçalarınki kalır.
  - Parça başına üçgenleme kabuğu parçalara zaten ayrı kurar (`Envelope::per_facet`).
- **Kimin işini küçültür.** Taşınan nesnenin kendi kabuğunun bütün parçaları değişir; kazanç yok. Kazanç, duvarı hareket eden komşunun kabuğundadır. Hücrelerin bütün gövdeyi tutmasını (B-13'ün kapanışı) çözmez.
- **GPU projesinin uyarısı.** Kısmi kaldırma tırmanma kuralları gerektirdi: takılan nokta, biriminin üçgenlerini de kaldırmaya çeker (gpu K118). Burada ortak öğe yalnız nesnenin kendi parça sınırlarıdır ("3.2" Tırmanma).
- **Beklenen kazanç** (hesap, "5.5"in üst sınırı): genel sahnede adımın %21–22'si (10 gövde) ve %50–53'ü (50 gövde), standart sahnede %6–11'i. Eşik sınırın yarısıdır (K49).

Tasarım T1.26b1'indir (2026-11-25), kullanıcı kabul etti (K52); uygulamanın adları "3.14"tedir.

### 3.2 Parça ve karşılaştırma

- **Parça** nesnenin pozlanmış hazır yüzeyinin (`Prepared::surface`) bir yüzüdür. Kabuk üçgeninin parçası, girdi üçgeninin yüzüdür ("5.4"in sayımı). Kabuğun yüzleri (`Surface::facets`) bir parçanın kalan üçgenlerinin kenarla bağlı bileşenleridir (`intersect::gap::assemble`). Bir parça birden çok kabuk yüzü olabilir; her kabuk yüzü ağda bir yüz kaydıdır.
- **Değişmeyen parça.** Eski kabuktaki (`Gap::shells`, ağdaki) ve yeni kabuktaki üçgenleri konumları ve yönleriyle aynıdır. Karşılaştırma `gap_before`'un komşu kabuk karşılaştırmasının içindedir:
  - bütün kabuk aynıysa kabuk kalır (bugünkü gibi);
  - hiçbir parçası aynı değilse bütün olarak çıkar (bugünkü gibi);
  - arada yalnız değişen parçaları çıkar.
- **Tırmanma** karşılaştırmanın içindedir. Parça başına üçgenleme, bir parçanın sınırına komşu parçanın ortak kenardaki kesik köşelerini de katar (`envelope.rs` `build`, "corners of its neighbours inside their edges"). Ortak kenarın kesiği değişirse iki parçanın üçgenleri de değişir ve ikisi de birime girer. Kural ayrıca kodlanmaz. Kısmi yerleşme dikiş köşesinin ağda bulunduğunu denetler; bulunmazsa yedek yol koşar ("3.7").
- **Dikiş.** Değişen parçayla kalan parçanın ortak kenarıdır. Dikişin kesim kaydı ağda kalır: kanadı kalan yüzdür. Yeni parçanın yüzü ona kanat olarak eklenir.
  - Kenar eski kabukta iki kanatlı, yenide açık olabilir (ya da tersi).
  - Tek kanatlı kesim kaydı açık kesimin kaydıyla aynıdır (`segment_add_open`; denetim açık nesnenin tek kanadını kabul eder). Geçiş yalnız kanat listesinin değişmesidir.

### 3.3 Ağdaki kayıtlar

Ağa yeni kayıt türü girmez. Parçanın kaydı yerleşimden (`Placement`) ve ağın kayıtlarından okunur.

- **Yüz.** `Placement::facets` kabuk yüzü başına ağ yüzüdür. Kabuk yüzünün parçası, kabuk üçgeninin girdi üçgeninden bulunur.
- **Köşe.** `Placement::vertices` kabuk köşesi başına ağ köşesidir; köşenin parçaları onu kullanan kabuk yüzlerininkidir. Ek noktalar (kesim ve yüz ek noktaları) ağdaki yüz üçgenlerindedir; `unplace` onları bugün de oradan okur.
- **Kesim.** Ağdaki kesim kaydı ve kanatları. Dikişin ek noktalı zinciri `placed_chain` ile bulunur.
- **Köşe kaydının indisi.** Açık kabuğun köşe kaydı (nesne, kabuk köşesinin indisi) taşır. Görüşün kenar anahtarı bunu okur (`visibility/parts.rs` `edge_key`; K20'nin hücre kâhini). Yeni kabuk köşeleri başka sırayla numaralayabilir (`assemble`: üçgenlerin ilk kullanım sırası). İndisi değişen kalan köşenin kaydı yeni indisle yeniden yazılır; bu tek bir kayıt işlemidir.
- **Dünyada.** Kısmen çıkan kabuk `Gap::shells`'ten çıkar ve `gap_after`'a kadar `Gap::parts`'ta durur: eski kabuk, eski yerleşim, kalan yüzler.

### 3.4 Kısmi çıkarma

- `unplace`'in açık nesne için parça sürümü (öneri: `unplace_part`). Değişen yüzlerin işaretleri kalkar, yüz kayıtları çıkar. Kanadı kalmayan kesimler çıkar; dikiş kesimleri kalan kanatla kalır (`drop_records` bugün de böyle yapar). Nesne açık kalır.
- **Adaylar** değişen yüzlerin üçgenlerindeki köşelerdir; kalan yüzlerin üçgenlerinde de olanlar aday değildir. Dikiş köşeleri ve dikiş ek noktaları kalır.
  - Bugünkü `unplace` nesneyi bütün adaylarının sahiplerinden düşürür. Kısmi sürüm de öyle yapar, ama yalnız kendi adaylarında.
- Silinemeyen köşe bugünkü gibi kalıntı olur. Açık nesnenin çıkarması bugün de başarısız olmaz.

### 3.5 Kısmi yerleşme

`place_open`'ın parça sürümüdür (öneri: `place_open_part`). Yeni kabuğun yalnız değişen parçalarındaki yüzleri yerleşir. Adımlar bugünkü yerleşmeninkidir: köşeler, kayıt, kesim kurtarma (R0–R3), yüz kurtarma (F0–F2). İki adım değişir:

1. **Köşe adımı.** Dikiş köşeleri, yani kalan yüzlerde de olan kabuk köşeleri ağda vardır. Eklenmezler, bulunmuş köşe olurlar; temsil yolunda `Shared`'ın bulduğu nokta da böyledir.
2. **Kayıt.** Kalan yüzler yeniden kaydedilmez; ağ kimlikleri kanat olarak kullanılır.
   - Bulunmuş iki köşe arasındaki dikiş yerleşmiş bir zincirdir. Yeni kanat zincire eklenir (`segment_share`), yeni yüzün üçgenleri zincirin iç noktalarından bölünür (`facet_split_boundary`). Bu, temsil yolunun paylaşılan kesimidir.
   - Bugünkü "kesim nesnenin kısıtı zaten" çatışması dikişte, kanat nesnenin kalan yüzüyse kalkar; başka bir kanat çatışmadır.

- **Kurtarma değişmez.** Yalnız değişen parçaların kendi kesimleri ve yeni yüzleri kurtarılır.
- **Sonunda** kalan köşelerin indisleri düzeltilir ("3.3") ve yeni kabuğun bütün yerleşimi yazılır: kalan yüzlerin ve yeni yüzlerin ağ kimlikleri, köşeler.
- **Hata** olursa günlük geri alır, bugünkü `place_try` gibi; yedek yol koşar ("3.7").
- **Kurtarmaya etkisi** (T1.26'nın durma koşulu). R0–R3 ve F0–F2'ye yeni yol girmez. Köşe adımı ve kayıt ise kendi nesnesinin ağdaki köşelerini ve kesimlerini kabul eden yeni bir kip alır (`recover.rs` `insert_vertices`, `register`). Bu nedenle uygulama alt görevlere bölündü ("3.13").

### 3.6 Dünyadaki akış

- **`gap_before`.** Kutusu değişen nesneninkine değen komşu kabuk bugün bütün olarak karşılaştırılır. Artık parça parça karşılaştırılır ("3.2"); değişen parçaları bir çıkarma birimidir (`gap_lifts`).
- **`gap_after`.** Kabuk bugünkü gibi kurulur: birim olarak, duvarları sırası gelince yeniden bulunur. Kurulan kabuk ilk denemedeyse ve kalan parçaları eski kabuktakilerle aynıysa değişen parçaları kısmi yerleşir; değilse yedek yol koşar.
- **Kayıt.** `gap_lifted` kısmen çıkanları da yazar (kabuk yeniden yazıldı). Kısmi çıkan, kısmi yerleşen ve yedek yola düşen kabuklar ayrı sayaçta sayılır.
- **Durumu değişen, taşınan ve yeniden denenen nesnelerin kabukları** bugünkü gibi bütün olarak çıkar. Kipin değişmesi (`gap.all`), `set_solid`, `set_gap_width` ve `gap_after`'ın ağdan çıkan duvara göre yeniden kaldırması da öyle.

### 3.7 Yedek yol (K50)

- **Ne zaman.** Kurulan kabuğun kalan bir parçası eskisinden farklıdır: kabuğun duvarları öngörülenden farklı çıktı, örneğin önündeki bir kabuk yerleşemedi. Ya da kısmi yerleşme tutmadı.
- **Ne yapar.** Kalan parçalar da çıkar (bir çıkarma birimi) ve kabuk bugünkü gibi, denemeleriyle bütün yerleşir. Sonuç bugünkü yolunkidir: aynı kabuk, aynı denemeler. Yeni bir başarısızlık türü eklenmez.
- **Değişiklik sırasında** (K53, T1.26b2e). Bir bileşen yerel güncellemenin ilk basamağında yerleşemezse, kutuları bileşenin nesnelerininkine bileşen aralığı kadar yakın olan kısmen çıkmış kabuklar da bütün çıkar ve ilk basamak bir kez yeniden denenir.
  - Bütün yolda bu kabuklar o sırada ağın dışındadır: kalan yüzler basamağı zorlaştırmaz.
  - Çıkarma değişikliğin günlüğündedir; değişiklik bütün olarak geri alınırsa kalan yüzler de geri gelir. Değişiklik kabul edilince o kabuklar bütün yerleşir.
- **Sayılır.** Yedek yola düşen kabuk sayaçta görülür; ölçüm onu yazar.

### 3.8 Ağ yazımının birimleri (T1.22, K40, K41)

- Kısmi çıkarma ve kısmi yerleşme birer birimdir: kendi havuzları, tohumla yeniden başlayan yürüyüşleri ve toplu işin başındaki ağdan alınan ilk yürüyüş başı vardır.
- Katman yolu (`UnitPath::Layered`) ve iş parçacıklarındaki katmanlar (`WriteWork`) aynı işlevleri katmanda koşar ve aynı ağı verir (`tests/layers.rs`).
- Yedek yol birimin sırasında ağın üstünde koşar, katmanda yeniden koşan birim gibi. Yazdıkları sonraki birimlerin çakışma denetimine girer.

### 3.9 Kip

- **Yalnız zarflı kip** (yarık açık, zarfla; kabuk ilk denemede). Düzeyli yarık kipi, açık girdi (kip kapalıyken `OPEN_LEVEL`) ve ikinci deneme (kesilen üçgenler bütün olarak dışarıda) bugünkü yoldadır: K32'ye göre iyileştirme hedefi değildirler.
- **Ayar.** `World::set_shell_parts(bool)`; yeni dünyada açıktır. Kapalıyken bugünkü yol koşar. Kâhin ve önce-sonra karşılaştırması bununla yapılır.

### 3.10 Aynı ağ ve sabit dosyalar (K4, K10)

- **Aynı kalanlar.** Kabuklar, temsiller, yarıklı nesneler ve ağ dışı nesneler bugünkü yolunkidir.
- **Değişenler.** Ağın bağlantısı değişir: kalan parçalar, köşe ve kesim kayıtları.
- **Sabit dosyalarda kısmi yol koşmaz.** `yarik.txt`'nin zarflı dizilerinde (3e, 4e, 5e, 6e) yarıklı nesne hep taşınan nesnedir (kimlik sırasında sonraki); duvarı taşınan bir komşu kabuk yoktur. Öbür dosyalarda yarık kipi yoktur. Satırların değişmesi beklenmez; değişirse durulur ve sorulur.
- **İş parçacığı sayısı ağı değiştirmez.** Birimler bugünkü gibidir.

### 3.11 Hücreler

- Hücre dünyaları aynı yolu koşar. Kabuk saf bir işlevdir; zardan geçen nesnenin kabuğu onu tutan her hücrede aynıdır (`zarda-acik-duvar.md` "4.").
- Hücrenin ağı kendi geçmişine göre kısmi ya da bütün yerleşir. Kâhin tek dünyadır (T1.14).
- Köşe indisleri yeni kabuğunkidir ("3.3"); görüşün kenar anahtarları tek dünyanınkilerle aynı kalır.

### 3.12 Sınama

- **Kâhin** kısmi yolu kapalı dünyadır. Aynı adımlarda her adımda kabuklar (`representation`), yarıklı nesneler ve ağ dışı nesneler aynıdır. Ağ denetimden geçer (`audit` düzey 2). Ağ başka iş parçacığında aynıdır.
- **Sahneler.** Standart sahnenin küçük boyu (gömülü 25–49 kutu, geçen kutular) ve küçük genel sahne (yürüyüş). Kısmi yerleşme sayılır; sınama boş geçmez.
- **Öbürleri.** Hücrelerde T1.14'ün kâhini (`tests/sectors.rs`), katmanlar (`tests/layers.rs`), aynı ağ denetimi.

### 3.13 Aşamalar (T1.26b2)

- **b2a. Ölçüm aracı.** `--measure-neighbours`'a 4 hücreli satırlar eklenir ve "önce" ölçümü alınır.
- **b2b. Çekirdekte kısmi çıkarma ve kısmi yerleşme** (`unplace.rs`, `recover.rs`). Birim testi: bir kutunun kabuğunun bir parçası çıkar ve yeniden yerleşir; ağ denetimden geçer; yerleşim bütün yerleşenle aynı kabuğu tutar.
- **b2c. Dünyaya bağlama** (`world/gap.rs`): karşılaştırma, `Gap::parts`, yedek yol, birimler, ayar ve sayaçlar; kâhin testleri ("3.12").
- **b2d. Kapanış.** Sonra ölçümü, kabul ve belgeler.
- **b2e. İlk basamağın yeniden denenmesi** (K53): b2d'nin ölçümünde 10 gövdenin eşiği tutmadı ("5.6"). Ardından aynı komutla yeniden ölçülür.

### 3.14 Uygulama (T1.26b2b, T1.26b2c, T1.26b2e)

- **Karşılaştırma** `intersect::shell_parts`'tır (`ShellParts`): yeni kabuğun her yüzü için eskisinin aynı üçgenli yüzü, her köşesi için kalan yüzlerin tuttuğu eski köşe, çıkan ve kalan eski yüzler.
- **Kısmi çıkarma** `unplace::unplace_facets`, **kısmi yerleşme** `recover::place_open_part`'tır (`Kept`: kalan köşelerin ve yüzlerin ağ kimlikleri). `unplace`'in köşe döngüsü ortaktır ve değişmedi.
- **Dünyada** (`world/gap.rs`) kısmen çıkan kabuk `Gap::parts`'ta durur. `gap_after` her biri için bir plan kurar (`part_plan`): kurulan kabuk kalan yüzlerin hepsini tutuyorsa onların kimlikleri, tutmuyorsa yedek yol.
  - Yerleşme birimi (`place_shell`) önce kısmi yerleşmeyi dener; tutmazsa kalan yüzleri çıkarır ve kabuğu denemeleriyle bütün yerleştirir. Yedek yol birimin içindedir: katmanda da aynı işlev koşar.
  - Kısmen çıkan kabuğun yerleşimi değişiklik boyunca kalan yüzleri ve köşeleridir; yürüyüşün başı onlardan seçilebilir.
  - İlk basamak tutmazsa (T1.26b2e) yerel güncelleme yakındaki kısmen çıkmış kabukları bütün çıkarır (`local::Input::parted`, `Local::parted_leave`) ve basamağı yeniden dener. Değişiklik kabul edilince dünya onları bütün çıkmış sayar (`local::Done::parted_out`, `World::gap_parted_out`).
- **Ayar ve sayaç.** `World::set_shell_parts` (yeni dünyada açık) ve `World::shell_part_counts` (`ShellPartCounts`: kısmen çıkan, parçalarıyla yerleşen, bütün yerleşen; ikincisi her iki yedek yolu da sayar).

## 4. Alınmayacaklar

- **Yuvarlanmayan örtük kesişim noktaları.** GPU projesinin en güçlü yanıydı, ama zarfta kesişim noktası ağa girmez.
- **Ağın içinde kesişim bulma** (kenar yürüyüşü, yüz taraması). Örtüşen nesneler kutu ağacıyla ve `intersect::meets` ile bulunur.
- **Açık üçgenlerin kesişimi.** Zarf açık girdiyi zaten kabukla yerleştirir.
- **Üçgen başına kısıt birimi.** GPU projesinde kenar kurtarmanın ek noktasını 138'den 1.543'e çıkardı (32 nesne, 12 senaryo; `gpu:arsiv/gorevler/T4.22.md`). Burada parçalar birleşik kalır.
- **Önceden yazılan bütçeler ve yedeksiz turlar.** Bu depoda basamaklar ve geri alma günlüğü var; öyle kalmalı.
- **GPU'da ağ yazımı.** `zarf-compute.md` "1."in sonucunu GPU projesinin ölçümü doğrular: 20 üçgenlik sahnede açılışta boru hatları 118 s, kare ortalaması 121 ms (ölçüldü, RTX 3060, 2026-11-25).
- **Tamsayı afin poz** (gpu K44). Aynı nesnenin tetlerinin hiç dönmemesini sağlar, ama hareketi rijit olmaktan çıkarır. Yıldızın kesin sınaması bunu gereksiz kılar.

## 5. Ön ölçüm (2026-11-25)

T1.26 ve T1.27 bu ölçümü tekrarlamaz (K48). Ölçümün geçici testi depoya girmedi; yöntemi aşağıdadır.

### 5.1 Yöntem

- **Ortam.** Release, tek dünya, y yukarı, zarf w = 0,1, yarık nesnelerden önce; bir koşu. Standart sahne: 200 kutu, 21.805 tet. Genel sahne: `Clutter::MEASURED`, 87.315 tet.
- **Sınamalar.** Her adımda ve her taşınan nesne için "2.1"in beş sınaması koşar. İstisna: "Önce komşular" ayrı sayıldı; yıldız önce komşular ağdayken, sonra onlar `unplace` ile çıkarılmış kopyada sınandı.
- **Konumlar.** Vekildir: eski ızgara noktasının rijit görüntüsü, en yakın ızgara noktasına yuvarlanır.
  - Gerçek konumdan farkı köşe başına en çok ~Q√3'tür. İşaretini bu farkın değiştirebileceği tet "belirsiz" sayıldı.
  - Negatif çıkan yıldızların hemen hepsinde en az bir tet vekilden bağımsız (kesin) negatifti; kararlar vekile bağlı değildir.
- **Taze ve zincir.** Taze sınama bugünkü yolun bıraktığı ağdadır. Zincirde (tek gövde) tutan adımlar ağın kopyasında gerçekten yerinde yapılır; tutmayan adımda kopya bugünkü yolun ağına döner.
- **Süre** (hesap). Tutan adımda ölçülen silme, değişiklik ve yerleşme evreleri düşülür, sınamanın süresi eklenir. Konum ve kayıt yazımı ile günlük dahil değil.
- **Hareketler.**
  - Ortadaki kutu (113): `measured_step`, 40 adım. Ardışık iki adım 0,02 öteleme ve ~0,005 rad dikey dönme farkıdır.
  - Ortadaki kutu: "Oynat"ın çemberi (`motion::Circle`), 40 kare. Kare başına çemberde ve kendi dikeyi çevresinde 3°.
  - `spread_step`: yayılmış 10 kutu, 16 adım.
  - `passing_step`: geçen 10 kutu ve 1 kutu, 16 adım.
  - `clutter_walk`: 1 gövde (24 adım) ve 10 gövde (8 adım).

### 5.2 Tutma oranı ve süre

Tutma sayıları ölçüldü; "yerinde" sütunu hesaptır.

| Sahne, hareket | Sınama | Tutan (taze) | Tutan (zincir) | Bugün ms | Yerinde ms |
|---|---|---|---|---|---|
| Standart, ortadaki kutu, `measured_step` | 40 | 39 | 39; en uzun dizi 28 | 2,25 | 0,43 |
| Standart, 10 yayılmış kutu | 160 | 156 | – | 21,0 | 3,4 |
| Standart, ortadaki kutu, "Oynat" | 40 | 0 | 0 | 11,8 | 11,8 |
| Standart, 1 geçen kutu | 16 | 2 | 2 | 11,6 | 11,0 |
| Standart, 10 geçen kutu | 160 | 14 | – | 50,6 | 48,9 |
| Genel, 1 gövdenin yürüyüşü | 24 | 1 | 1 | 4,5 | 4,4 |
| Genel, 10 gövdenin yürüyüşü | 80 | 0 | – | 158 | 158 |

- **`measured_step` ve yayılmış kutular.** Temsil ve kabuk bütün adımlarda aynı kaldı. Iskalar: bir adımda dönen tek tet; yayılmış kutularda 2 paylaşım ve 2 yıldız.
  - Nedeni yapısaldır: dikey eksen çevresinde dönme ve yatay öteleme, yatay zemine göre kabuk hücrelerinin yüksekliğini değiştirmez. Düşey kenarların uçları aynı (x, z)'yi, yatay yüzün köşeleri aynı y'yi paylaşır; yuvarlama yüzleri kırmaz.
- **"Oynat".** Kutu her karede sonraki 117'nin içindedir; 117'nin kabuğu her karede yeniden yerleşir, 113'ünki hep aynı kalır.
  - 117'nin eski kabuğu ağdayken yıldız hiç pozitif değil.
  - 117 önce çıkarılınca 39 karenin 10'unda pozitif.
- **Geçen kutular** (10 kutu, 160 sınama).
  - 32'sinde kendi kabuğu değişti.
  - 90'ında komşu yeniden yerleşti; komşu önce çıkarılınca bunların 42'sinde yıldız pozitif.
  - 23'ünde yıldız döndü.
  - Tek kutuda 16 sınamanın 10'unda komşu yeniden yerleşti (önce çıkarılınca 3'ü pozitif), 3'ünde yıldız döndü.
- **Genel sahne.**
  - Temsil 1 gövdede 24 sınamanın 21'inde, 10 gövdede 80'in 80'inde farklı. Üçgenler aynı, parça gruplaması değişir (ör. kutuda 10 → 11, 9 → 10 parça): yuvarlanan köşeler eş düzlemliliği her pozda başka bozar.
  - Bu olmasaydı da yıldız 24'ün 2'sinde, 80'in 2'sinde pozitifti.
- **Sınama.** 210–709 tetlik yıldızda 0,02–0,08 ms sürdü; tutmayan adıma eklenen budur.

**Evreler** (ms, adım başına ortalama; ölçüldü, sınama testinin kancasıyla):

| Hareket | Hazırlık | Tutma | Silme | Değişiklik | Kurma | Yerleşme |
|---|---|---|---|---|---|---|
| `measured_step` | 0,04 | 0,02 | 0,97 | 0,05 | 0,28 | 0,88 |
| 10 yayılmış | 0,14 | 0,04 | 10,46 | 0,10 | 2,66 | 7,57 |
| "Oynat" | 0,05 | 0,92 | 6,95 | 0,12 | 1,00 | 2,75 |
| 1 geçen | 0,05 | 0,51 | 7,27 | 0,11 | 0,81 | 2,83 |
| 10 geçen | 0,14 | 2,25 | 27,94 | 0,15 | 5,47 | 14,58 |
| Genel, 1 gövde | 0,03 | 0,05 | 0,49 | 3,62 | 0,05 | 0,26 |
| Genel, 10 gövde | 0,40 | 13,22 | 58,00 | 37,54 | 8,77 | 39,92 |

"Oynat"ta silmenin `measured_step`'inkinden fazlası yalnız komşunun kabuğu değildir: yarısından çoğu komşunun, kalanı taşınan kutunun kendi kabuğunun daha pahalı çıkmasıdır (ölçüldü; "5.5").

### 5.3 Bozulma

- **`measured_step` zinciri, 28 ardışık yerinde adım.** Yıldızlarda q < 0,02 tetlerin tutan adımlar üstünden toplamı 6.441; bugünkü yolun aynı adımlardaki ağında 6.412. En küçük q 5,0e-6; bugünkü yolda 6,2e-8. Ölçülebilir bozulma yok.
- **Yıldızlar zaten yassıdır.** Taşınan kutunun yıldızının yarıdan fazlası q < 0,02'dir (~294 tetin ~165'i): zarfın bandındaki tetler. Yatay katmanlar arasındaki bu tetler küçük yatay harekette dönmez.
- **Geçen kutu, 2 tutan adım.** 432'ye karşı 190: büyük adımda bozulma var, örnek az.

### 5.4 Komşu kabukta değişen parçalar (C)

Yeniden yerleşen komşu kabuklar, duvarı hareket edince parça parça karşılaştırıldı (ölçüldü). Parça, kabuk üçgeninin girdi üçgeninin pozlanmış hazırlıktaki parçasıdır.

| Sahne, hareket | Kabuk | Değişen parça | Değişen parçalardaki üçgen |
|---|---|---|---|
| Standart, "Oynat" | 50 | 163 / 300 (%54) | 1.524 / 1.998 (%76) |
| Standart, 10 geçen kutu | 58 | 210 / 348 (%60) | 1.667 / 2.155 (%77) |
| Standart, 1 geçen kutu | 10 | 32 / 60 (%53) | 242 / 334 (%72) |
| Genel, 10 gövde | 29 | 244 / 1.225 (%20) | 643 / 2.973 (%22) |
| Genel, 1 gövde | 2 | 23 / 159 (%14) | 60 / 196 (%31) |

İş üçgen sayısıyla orantılıysa (tahmin) C komşu kabuğun işini standart sahnede ~%25, genel sahnede ~%70–78 azaltır. Süresi "5.5"tedir.

### 5.5 Komşu kabukların süresi (T1.26a, 2026-11-25)

Ön ölçümün parçası değildir; T1.26a'nın ölçümüdür.

- **Yöntem.** `--measure-neighbours` (`rust/tetra-viewer/src/measure.rs`, `neighbours_report`). Ortam "5.1"inki; her hareket yeni yüklenen sahnede, bir koşu. Hareketler: standart sahnede "Oynat" (113, 40 kare) ve geçen 10 kutu (16 adım), genel sahnede 10 ve 50 gövdenin yürüyüşü (8'er adım).
- **Kanca.** Kabuğun her çıkması ve her yerleşmesi ağ yazımının bir birimidir (T1.22). Çekirdeğin birim kancası birimin başını (nesnesiyle) ve sonunu söyler (`World::set_unit_probe`, `UnitPart`); saati ölçüm aracı tutar, ağ değişmez. Evreler evre kancasıyladır (`Stage`).
- **Sınıflar.** Taşınan nesnenin kabuğu "taşınan"dır. Taşınmayan, adımdan önce çıkıp sonra yeniden yerleşen kabuk "komşu"dur. Öbür birimler (durumu değişen nesne) yalnız 50 gövdede var: adım başına 0,9 birim, 2,7 ms.
- **Sayım ön ölçümle aynı.** "5.4"ün üç satırının kabuk, değişen parça ve üçgen sayıları birebir çıktı. İki kabukta da üçgeni olmayan parça sayılmaz; ilk koşu onu da saydı (genel sahnede payda 1.311).
- **Gürültü.** Üç koşuda adım ±%10 oynadı, komşunun adımdaki payı ±1 puan. Tablolar son koşudur.

**Süre** (ms, adım başına ortalama; ölçüldü):

| Hareket | Adım | Silme | Yerleşme | Taşınan: silme + yerleşme | Komşu kabuk | Komşu: silme + yerleşme | Komşunun payı | Komşu kabuk başına (ort., en çok) |
|---|---|---|---|---|---|---|---|---|
| Standart, "Oynat" | 10,48 | 6,35 | 2,43 | 3,38 + 0,69 | 1,25 | 2,95 + 1,74 | %45 | 3,75; 7,76 |
| Standart, 10 geçen | 44,39 | 25,18 | 12,39 | 17,21 + 7,88 | 3,62 | 7,94 + 4,50 | %28 | 3,43; 6,88 |
| Genel, 10 gövde | 146,4 | 53,27 | 38,43 | 29,60 + 20,42 | 3,62 | 23,64 + 18,00 | %28 | 11,49; 34,57 |
| Genel, 50 gövde | 1.440 | 758,4 | 457,0 | 177,4 + 121,4 | 11,25 | 578,9 + 334,8 | %63 | 81,2; 583,3 |

- **"Oynat".** Silmenin `measured_step`'ten fazlası (~5,4 ms): 2,95'i komşu kabuğun (117), kalanı taşınan kutunun kendi kabuğunun çıkmasıdır (3,38 ms; `measured_step`'te bütün silme 0,97). "5.2"nin tahmini yarı yarıya tuttu.
- **50 gövde.** En pahalı komşu kabuk büyük gövdenindir (`slab-1`, bir adımda 583 ms). B-13'ün nedeni adımda da görülür: büyük gövdenin kabuğu boyunca onu kesen her gövdeye bağlıdır.

**Kazancın üst sınırı** (hesap; iş üçgen sayısıyla orantılı varsayıldı):

| Hareket | Değişen parça | Değişen parçadaki üçgen (adımdan sonra) | Sınır, toplu | Sınır, kabuk kabuk |
|---|---|---|---|---|
| Standart, "Oynat" | 163 / 300 (%54) | 1.524 / 1.998 (%76) | 1,11 ms (%11) | 1,20 ms (%11) |
| Standart, 10 geçen | 210 / 348 (%60) | 1.667 / 2.155 (%77) | 2,82 ms (%6) | 2,82 ms (%6) |
| Genel, 10 gövde | 244 / 1.225 (%20) | 643 / 2.973 (%22) | 32,6 ms (%22) | 30,4 ms (%21) |
| Genel, 50 gövde | 985 / 5.094 (%19) | 2.570 / 12.031 (%21) | 719 ms (%50) | 770 ms (%53) |

- **Toplu sınır:** komşu kabukların süresi çarpı değişmeyen parçalardaki üçgen payı; yüzde adımın payıdır. **Kabuk kabuk:** her kabuğun silmesi eski kabuğunun, yerleşmesi yeni kabuğunun değişmeyen payıyla çarpılır.
- **Üst sınırdır.** Parça başına yerleşmenin ek işi sayılmadı: parçaların karşılaştırılması, tırmanma kuralı ("3."), kalan parçanın sınırı. Kabuğun kurulması (kurma evresi) aynı kalır.
- **Sonuç.** Standart sahnede C adımı en çok %6–11 kısaltır (1–3 ms): koşudan koşuya gürültü düzeyindedir. Genel sahnede en çok %21–22 (10 gövde) ve %50–53 (50 gövde); kazanç gövde sayısıyla büyür. Şehrin dışında daha büyüktür (K32).

### 5.6 T1.26b'nin önce ve sonra ölçümü (T1.26b2a, b2d, b2e; 2026-11-25)

- **Yöntem.** `--measure-neighbours`; önce (b2a), b2c'den sonra (b2d) ve b2e'den sonra birer koşu, makine boşta. Ortam ve hareketler "5.5"inkidir. 4 hücreli satırlar (2×2) aynı adımları hücrelere yüklenen sahnede koşar.
- **Önce koşusunun tek dünya satırları** "5.5"inkilerle aynı düzeydedir (adım 10,48, 44,41, 143,0 ve 1.454,6 ms).
- **Yedek yol.** b2e'den sonra kısmen çıkan kabukların hemen hepsi parçalarıyla yerleşti. Tek dünyada 50, 56, 29 ve 90 kabuk çıktı; 10 gövdede biri değişiklik sırasında bütün çıktı (K53). Hücrelerde 60, 57, 116 ve 312 çıktı; 50 gövdede üçü bütün yerleşti.

| Hareket | Tek dünya: önce (ms) | b2d (ms) | b2e (ms) | değişim (b2e) | eşik (K49) | 2×2: önce (ms) | b2e (ms) |
|---|---|---|---|---|---|---|---|
| Standart, "Oynat" | 10,48 | 9,00 | 9,11 | −%13 | en çok +%5: tuttu | 10,19 | 8,63 |
| Standart, 10 geçen | 44,41 | 38,72 | 38,94 | −%12 | en çok +%5: tuttu | 15,41 | 13,84 |
| Genel, 10 gövde | 143,0 | 148,3 | 117,3 | −%18 | en az −%10: tuttu | 178,8 | 112,7 |
| Genel, 50 gövde | 1.454,6 | 797,4 | 804,2 | −%45 | en az −%25: tuttu | 1.543,5 | 953,9 |

- **Komşu kabukların payı hesaptaki kadar düştü** (silme ve yerleşme, adım başına): 10 gövdede 40,1'den 9,2 ms'ye, 50 gövdede 924,8'den 274,3 ms'ye; büyük gövdenin kabuğu (`slab-1`) en pahalısı olarak kaldı (571,9 ms).
- **b2d'de 10 gövdenin kazancını bir adım yedi** (ölçüldü; geçici bir teşhis testi, aynı sahne ve adımlar, parça yolu açık ve kapalı):
  - Sekiz adımın yedisi parça yoluyla daha kısadır (96–130 ms; bütün yolda 109–197 ms).
  - 4. adımda bir bileşen ilk basamakta yerleşemedi ve genişletilmiş basamağa indi (`local.rs` "2."; 11 etkilenen nesne). Değişiklik evresi 338 ms sürdü. Bütün yolda aynı adım ilk basamakta tutar: komşu kabuk değişiklik sırasında bütün olarak ağın dışındadır, parça yolunda kalan yüzleri ağdadır.
  - O adım dışında 10 gövdenin adımı ortalama 109 ms'dir (bütün yolda 149 ms; −%27).
  - Hücrelerde bu adım genişletilmiş basamağa inmez.
  - b2e'den sonra (K53) aynı adım ilk basamakta kalır (140 ms; teşhis testi). Değişiklik evresi 10 gövdede 70,4'ten 39,5 ms'ye indi (bütün yolda 34,1).

## 6. Sonuç ve sıra (K48, K49)

- **A yalnız küçük adımda kazandırır.** Standart sahnenin ölçüm adımında %98 tutar, adım 5–6 kat kısalır (hesap). "Oynat"ta, geçen kutularda ve genel sahnede kazanç %0–5'tir; tutmayan adımda kayıp sınamanın süresidir.
  - Kazanç K32'nin genel sahnesine genellenmez. T1.27'nin kabulünde genel sahnenin koşulu kayıpsızlıktır (K48).
- **C uygulandı** (T1.26b; "3.", "5.6"). Genel sahnede 10 gövdenin adımı %18, 50 gövdeninki %45 kısaldı; standart sahnede "Oynat" ve geçen kutular %12–13. Eşikler (K49) tuttu.
- **A uygulandı** (T1.27; `yerinde-tasima-tasarim.md` "9."). Yalnız zarflı kipte, kabuğuyla tutulan taşınan nesnede: standart sahnede tek kutunun adımı 2,04'ten 0,29 ms'ye (7 kat), yayılmış kutular 4,5–6,3 kat; genel sahnede kayıpsız.
- **Sıra.** T1.26, T1.24 ve T1.27 bitti (K48, K49).
