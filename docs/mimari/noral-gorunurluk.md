# Nöral görünürlük (Faz 3): ilk tur uzlaşısı

Tür T (K58, K59, K60, K63, K67, K68, K69, K70, K71, K72, K73, K74, K75). Faz 3'ün esası: Astra ile Opus'un ilk tur tartışmasının ve kullanıcının kararlarının uzlaşısı (2026-11-26). Tartışmadan Faz 3'e gereken her şey bu belgededir. Faz 3'ün kodu bugün T3.1'in etiket kaydı (`etiket-kaydi.md`), T3.2a'nın çizim yolları (`hiz-payi.md`) ve T3.6'nın akış benzetimidir (`akis-ve-pop-in.md`).

## 1. Amaç ve ilk görüntü

- Faz 3'ün hedefi, sahne geometrisi, göz ve frustum verildiğinde kameradan görünür geometriyi belirleyen bir modeldir. Çalışma anında model güncel sahne ve kamerayla sorgulanır.
- **Model** (K71, K72, K73). Yalnız tet kamerasının kesin görünüşü ve geometrisiyle eğitilir; çıktısı görünen yüzeylerdir, eldeki sahne verisiyle hemen çizilecek biçimde ("4."). Piksel verisi döndürmez: görünen yüzeyleri uygun, standart bir veri yapısında verir; yüzeyler model dışı bir işlemle sahne verisinden bulunup boyanır ya da kaplanır. Model GPU'da koşar ("7."). Kamerası etkileşimlidir: kullanıcı hareket ettirir, yol önceden bilinmez. Genel görünürlük içindir; şehir sahnelerden biridir.
- Bu deponun tet kamerası çevrimdışı eğitim etiketlerini ve doğrulama referansını verir: gezer göz (T1.32; `gezer-kamera.md`) ve görünen her yüzün kesin parçaları (`VisiblePart`, `rust/tetra/src/visibility/parts.rs`). Etiket için yeni bir görünürlük yöntemi yazılmaz.
- Tet kamerasının görüşü kesindir ama gerçek zamanlı değildir: standart sahnenin yukarı görüşü 10 işçide 56 ms (K47, B-2), gezer yolun görüşleri en çok 43 ms. Model bu süreyi kısaltmak içindir.
- **Hedef** (K69, K91). Geometriyle eğitilen yüz modelinin doğru görünürlüğü; z-buffer'ın zorlandığı sahnelerdeki (asset akışı) kazanç bunun doğal sonucudur, ayrı bir model ya da sınavla aranmaz (`akis-ve-pop-in.md`). Çizim geçişinde kusursuz etiketin kazancı kare başına µs düzeyindedir (`hiz-payi.md`). Akışta pay vardır, ama önden bilgiyle: 8 kare önden bilinen görünürlük pop-in'i en iyi z-buffer politikasına göre bölümlerin ortancasında %73–100 azaltır; şimdiyi bilmek ve tepkisel tet kamerası yetmez (T3.6; `akis-ve-pop-in.md` "5.").
- **Beklenti** (K108, K109; `model-beklentisi.md`). Modele o anki kameranın verisi verilir, model görünen geometriyi verir, cihaz onu aslına uygun boyar; model çalışırken ön hazırlık yoktur. Avantaj çok nesneli sahnede aranır. T3.6'nın akış benzetimi kapalı bir çizgidir: sonuçları ölçü ya da gerekçe olarak kullanılmaz.
- **İlk görüntü gölgesizdir.** Yüzeyler etiketlerine göre düz renkle boyanır; modelin görevi kameradan görünürlükle sınırlıdır. A yolunda (bkz. "4.") derinlik testi kameradan görülen yüzü çözmek içindir.

[Faz 3 kararı](../kararlar/K58.md)

## 2. Veri ve genelleme

- Her örnek tamamlanmış bir sorgunun sahne kimliği ve geometri sürümü, kaynak üçgenleri ve dönüşümleri, göz konumu ve dört frustum yönüyle eşleşir. Çözülemeyen bölümler açıkça işaretlenir; görünmeyen sayılmaz.
- Görünen parça kaynak üçgene bağlanır. Görülen taraf, sahipler, sınır halkaları ve köşe anahtarları saklanır. Bir yüzün üç köşesi örtülüyken ortasından görünen bölüm bu kayıtta korunur.
- Eğitim, test ve hız ölçümü **100 bloklu, "ayrık, zeminli" şehirlerle** başlar; şehir tek sahne değildir; ikinci tür karışık cisimlerdir (K71, K75; `model.md` "1."): Şehir panelinin düzeni (`apart-floor`; T1.30, `sehir-zemini.md`). Örtüşmelerde "Kesişim yarığı" **"zarf, w = 0,01"**dir (`--gap e0.01`). Dinlenen şehirde kesişme yoktur; zarf bloklar hareket edip kesişince açılır. 100 blok ~1.200 üçgen ve zemindir; K7'nin 20 bin üçgen sınırının içindedir. Eğitim ve test sahneleri ile kamera yolları birbirinden ayrılır. İnce açıklıklar, büyük yüzlerin kısmen örtülmesi ve hareketle yeni görünen parçalar örneklenir. Daha büyük sahne ve daha çok veri ayrı sahnelerdeki hata eğrisiyle değerlendirilir; 20 bin üçgeni aşan sahne kullanıcıya sorulur.
- İlk kayıt için 100 bloklu tek bir şehir, bir sahne tohumu ve yeniden oynatılabilir bir kamera yolu yeterlidir. Kayıt sahneyi, görünür bölgeleri ve köşe anahtarlarını taşır. A/B/C karşılaştırmasını başlatmak için bu yeterlidir. Dışa aktarmanın hızı ölçülür.
- Örten kümesi ilk kaydın hedefi değildir. Tamamen gizli bir yüzün sınır halkası olmadığından, onu örten üçgenler halka anahtarlarından çıkarılamaz. Örten kümesi öğrenilecekse hedef küme önce tanımlanır ve ayrı doğrulanır.
- **Örten etiketinin kaynağı.** Görünen yüzün örtenleri halka köşelerindeki `PlaneKey::Edge` anahtarlarından çıkar (`parts.rs`): yüzü kesen kenarları verirler. Tamamen gizli yüzlerin örtenleri görünmeyen alanın verisidir; eğitim verisine girmez (K67).
- **Veri hacmi.** Sınır görüş sayısı değil sahne çeşitliliğidir. ~50 ms'lik görüşle 100 bin görüş bir iki saat sürer (hesap); böyle bir koşu önce kullanıcıya sorulur. Gözler gezer yollardan ve rastgele noktalardan alınır; yalnız örtücünün yer değiştirdiği poz çiftleri de eklenir. Miktar (görüş ve sahne sayısı), modelin bugünkü veriyle yetersiz kaldığı ölçülmeden artırılmaz (K74): eğitimde görülmemiş sahnelerde hedeflenen basamak tutmaz, eğitim sahnelerinde tutar. Eğitim sahnelerinde de tutmuyorsa eksik modelde ya da eğitimdedir.
- **Yalnız görünen alanlar** (K67). Eğitim verisi, başta bir kez sahnenin verisi, sonra farklı kamera konum ve açılarından görünen alanların verisidir. Görünmeyen alanların verisi (gizli etiket, tamamen örtülen yüzlerin listesi ve örtenleri) kayda ve eğitim verisine girmez. Model girdi olarak bütün sahneyi alır, hedefi görünen kümedir; görünmeyen, sahneden görünenler çıkarılınca bulunur. Çıktı görünen kümeyle karşılaştırılır: kümede olmayan bir yüze "görünür" demek kesinliği düşürür ("5."). Ölçüm her şeye "görünür" deme eğilimini gösterir; görülürse kullanıcıya sorulur.

[Sahne kararları](../kararlar/K60.md) · [K63](../kararlar/K63.md)

## 3. Ortak teknik tercih

- **Dışa aktarma aracı** görüntüleyicinin başsız bir kipidir: `--export-labels` (T3.1; `etiket-kaydi.md`). Gerekçe: şehri pencerenin yüklediği gibi yükleyen yol, görüşün işçi havuzu ve gezer gözün kayıtlı yolu görüntüleyicinin kasasındadır, ölçüm kipleri (`--measure-walk` gibi) aynı yapıdadır; ayrı bir ikili aynı kitaplığı çağırırdı. Kayıt metindir, yeni bağımlılık getirmez (K6, K8); T3.2 onu aynı kasada okur.
- İlk hız deneyi bu deponun wgpu görüntüleyicisindedir. Şehir üretimi, kamera sorgusu ve çizim burada bir aradadır; sahneyi başka bir çiziciye taşıma işi yoktur.
- Sahne temsili ile kamera sorgusu ayrı ele alınır. Geometri değiştiğinde temsil güncellenir ve güncellemenin kare maliyeti ölçülür. Aynı rota üç durumda ölçülür: sabit şehir, az sayıda hareketli blok ve yaygın hareket; kesişen bloklar "zarf, w = 0,01" ile yerleşir ("2."). Böylece güncellemenin kazancı hangi durumda tükettiği görülür.
- Bölge gerektiren yollarda iki modelin ortak önerisi, öğrenilmiş ayrık kararları geometrik kırpmayla işlemek ve oluşan halkaları kaynak üçgene bağlı barisentrik koordinatlarla ifade etmektir. Hangi ayrık kararın öğrenileceğini deney belirler. Model ve B ile C'deki kırpma GPU'da koşabilir (K72, "7.").
- **Kırpmanın koşulu.** Kesin kırpma her bölgede derinlik sırasını ve gerçek örtüşmeyi sınar; ancak bu koşulla fazla örten adayı yalnız iş ekler, sonucu bozmaz.
- **Sorgunun maliyeti.** Sorgu sahne boyuyla değil görünür çıktıyla büyümelidir; her sorguda incelenen yüz sayısı raporlanır. Kabadan inceye temsil (önce hücre ya da küme, sonra yalnız elenmeyenlerin üçgenleri) adaydır. Geniş açık görüş, yaygın hareket ve çok sayıda ince örtücü (ör. çit) onu pahalılaştırır.

## 4. Çizim yolu ölçümle seçilir

| Yol | Kusursuz öğretmen etiketiyle karşılaştırılacak çizim |
|---|---|
| A | Görünür kaynak yüzlerinin listesi çizilir; derinlik testi kısmi yüzlerin sırasını çözer |
| B | Kesin görünür parçalar derinlik tamponsuz çizilir |
| C | Yüzler tam görünür, kısmi ya da gizli sınıflanır; yalnız kısmiler kesin kırpılır, tamponsuz çizilir |

- Üç yol aynı sahne, kamera rotası, çözünürlük ve etiket renkleriyle karşılaştırılır. Klasik referans, standart derinlik testli çizim ve varsa Hi-Z arasındaki en hızlı yoldur. Tamponsuz yollarda silüet çatlakları da sayılır.
- Görüntüleyicinin GPU kâhini aynı kameradan iki kimlik görüntüsü çizip karşılaştırır: temsil üçgenleri derinlik tamponuyla, görünen parçalar derinlik sınamasız (`oracle.rs`; `kabuk.md` "6."). Bu, klasik referansla B'nin karşılaştırmasının küçük hâlidir ve çizimi sınar; modelin kabulü geometriktir ("5."). Renk değil yüz kimliği karşılaştırılır.
- Örten adayları öğrenilirse, aynı kesin kırpmayı kullanan kaba geometrik süzgeç aday seçiminin modelsiz karşılaştırmasıdır. Kaba süzgeç, gözden yüze uzanan piramidin içindeki üçgenleri aday sayar; model ancak bundan ucuz ve küçük bir küme verirse kazandırır. T3.3 aday sayısının sahne boyuyla değişimini de ölçer. Ürün için seçim, kabul eşiklerini karşılayan yolların toplam kare süresine göre yapılır.
- Kusursuz etiketle yapılan ölçümde A doğru yüz listesini ve derinlik testini, B hazır kesin parçaları, C ise doğru yüz sınıflarını ve gerçekten çalışan kırpmayı kullanır. Hazır parçanın çizim süresi, B'nin erişebileceği en iyi süredir.
- Modelli B ve C ölçümüne aday seçimi, kırpma, çizim verisinin üretimi ve hareketli sahnenin güncellemesi de girer. Çevrimdışı yapılan hesap kazanç sayılmaz.
- Zor düzenek olarak zemini ince aralıklarla örten bir blok sırası eklenir; bu düzen hem aday sayısını hem kısmi bölge sayısını büyütür.
- Tamponsuz yollarda silüetteki T bağlantıları çatlak ya da birden çok kez boyanan piksel doğurabilir. Ortak köşeler iki parçaya da eklenir ve ekran konumları bir kez, aynı değerle hesaplanır. Bundan sonra kalan çatlaklar ve çok kez boyanan pikseller ayrıca sayılır.

## 5. Kabul ve durma ölçütleri

- Ölçüm eğitimde görülmemiş sahne ve rotalarda yapılır. Süreler ölçüm makinesinde (K3; RTX 3060, `olcum-tabani.md` "1.") 1920 × 1080 çözünürlükte ölçülür; doğruluk çözünürlükten bağımsızdır.
- **Doğruluk geometriktir** (K73). Modelin görünen yüzeyleri tet kamerasının kesin parçalarıyla, görüntü düzlemine izdüşen alanda karşılaştırılır; piksel karşılaştırması kabule girmez. Kare başına doğru alan: öğretmenin ya da modelin bir yüz verdiği alan içinde ikisinin aynı yüzü verdiği alanın payı. Böylece geniş boş arka plan başarı oranını yükseltmez.
- A'da listedeki görünen yüzün alanı doğrudur, listede olmayanınki yanlıştır; listedeki fazla yüzü derinlik testi örter. B ve C'de modelin parçaları öğretmeninkilerle kaynak üçgen üzerinde kesiştirilir.
- Geometrik olarak görünen ince bir parça eğitim etiketini korur; hatadaki payı izdüşen alanıdır.

| Basamak | Karelerde ortalama doğru alan | En kötü %5'lik karelerin ortalaması |
|---|---:|---:|
| Başlangıç | ≥ %90 | ≥ %75 |
| İkinci | ≥ %95 | ≥ %85 |
| Üçüncü | ≥ %99 | ≥ %95 |

- **Hız kapısı.** Her basamakta modelli yol en hızlı klasik yoldan kısa sürmeli ve kusursuz etiketle kazanılabilecek sürenin en az yarısını korumalıdır. Kapı, kusursuz etiketin hız payı gösterdiği sahne boyunda uygulanır. Yalnız A, B ya da C çizim yolu ürün olursa geçerlidir (K70).
- **Akış kapısı yoktur** (K91). K70'in akış kapısı kalktı: modelin kabulü doğruluk basamaklarıdır; modelin sonuçları için ayrı bir akış ya da yükleme sınavı yapılmaz.
- **Raporlananlar.** İlk kodlama, hareket güncellemesi, sorgu, liste ya da kırpma ve çizim süreleri ayrı raporlanır. Yüz düzeyinde yakalama oranı ve kesinlik (*recall*, *precision*), en kötü kare ve hareket sırasında kaybolup geri gelen yüzlerin izdüşen alanı da izlenir. Kare süresinin ortalamasıyla birlikte yavaş kareler (ör. %95'lik dilim) de raporlanır. Zamansal kararlılık ilk basamakta raporlanır, eşiği ikinci basamakta belirlenir.
- **Eğitimin yönü.** Yanlış "gizli" ekranda delik bırakır; kayıp bu yönde ağır cezalandırılır. Yakalama oranı ve kesinlik her karar eşiğinde birlikte raporlanır.
- **Hatanın parçaları.** Her yolda hata üç parçaya ayrılır: kaybolan görünür alan, fazladan boyanan alan ve yanlış yüz kimliği. A'da gerçek ön yüz listedeyse fazla bir yüzü derinlik testi örter. B ve C'nin tamponsuz çiziminde ise fazla bir parça yanlış kimliği doğrudan ekrana yazar.
- Örten listesinin yakalama oranı görünür bölgenin doğruluğunu tek başına ölçmez: aynı alanı başka bir örtücü örtüyorsa eksik aday görüntüyü değiştirmeyebilir. Doğruluk her zaman görünen yüzeylerin geometrik karşılaştırmasıyla ölçülür.
- **Durma.** 100 blokta hız payı görülmezse daha büyük sahne denenir; 20 bin üçgeni aşan boy önce kullanıcıya sorulur (K7, K60). Ölçülen hiçbir boyda kusursuz etiket toplam kareyi klasik yola göre en az %20 kısaltmıyorsa nöral yol durur ve sonuç kullanıcıya sunulur.
- Bir doğruluk basamağı hız kapısıyla birlikte sağlanamıyorsa eşik gevşetilmez: neden ölçülür ve karar kullanıcıya döner. Sonraki basamağa geçiş de kullanıcının kararıdır.

[Kabul kararı](../kararlar/K59.md) · [K73](../kararlar/K73.md)

## 6. İş sırası

Her adımın sonucu sonraki adımları durdurabilir (K59). Görevler `GOREVLER.md` "Sıra"dadır.

1. **Dışa aktarma (T3.1).** Başsız Rust komutu tet kamerasının etiketlerini kayda döker; ilk kaydın kapsamı "2."dedir. Biçimi ve A, B, C'nin girdisinin çıkarılışı `etiket-kaydi.md`'dedir.
2. **Kusursuz etiketle hız payı (T3.2).** A, B ve C, görüntüleyicide klasik referansla aynı rotada ölçülür ("4."); ölçüm `hiz-payi.md`'dedir. 100 blokta pay görülmezse daha büyük bir şehir denenir (sınır "5."te). Hiçbir boyda %20'lik pay yoksa nöral yol durur.
3. **Akış ve pop-in payı (T3.6).** Kusursuz görünürlüğün z-buffer'a dayanan asset akışına karşı payı benzetimle ölçüldü (K69, K70; `akis-ve-pop-in.md`): pay önden bilgiyle vardır. T3.2'nin kalanı (T3.2b) çizim yolu gerekirse yapılır (K70).
4. **Etiket istatistiği (T3.3).** Kısmi yüzlerin payı ve kaba süzgecin aday sayısı ölçülür. Bu adım yalnız B ya da C aday kalırsa ya da örten seçimi denenecekse yapılır.
5. **Model (T3.4).** Hedefi K71'dir: görünen yüzeyler, çizime hazır; etkileşimli kamera; genel sahneler. Mimari ve öğrenilecek ayrık karar 2., 3. ve 4. adımların sonucuna göre seçilir: A'da yüz seçimi, B'de ve C'de ayrık karar ve kesin kırpma. Eğitim aracı PyTorch 2.0.1, çıkarım elle WGSL'dir (K75); görevi `docs/gorevler/T3.4.md`, mimarisi `model.md`'dir. Model GPU'da koşar (K72); kabulü geometriktir (K73, "5."). Eğitim verisi yalnız sahne ve görünen alanlardır (K67, "2.").
6. **Değişen sahne (T3.5).** Temsil güncellemesinin maliyeti "3."teki üç durumda ölçülür; nesne ekleme ve silme de kapsamdadır (K133).

## 7. Açık kalanlar

- **Ölçümden sonra seçilecekler:** model mimarisi, örten kümesinin zorunlu bir etiket olup olmadığı ve ürün yolu (A, B ya da C).
- **GPU'da görünürlük** (K72). K6'nın geometri kuralı tet ağı ve tet kamerası içindir: tet ağının görüşü sıralı bir hesaptır, GPU'da hızlı yapılamaz. Nöral görünürlük ayrı bir yöntemdir ve GPU'da koşar; bugünkü kapsamda tet kamerası onun veri sağlayıcısıdır. B ile C'deki kırpma da nöral yolun parçasıdır. Çalışma anındaki çıkarım kütüphanesiz, elle yazılmış WGSL'dir (K75); ağırlıklar ve döngü sırası sabitse sonuç belirlenimcidir.
- **Modelsiz seçenek ve denetim.** Tet ağında ışın yürüyüşü (`Walker`, `rust/tetra/src/walk.rs`) modelin çıktısını örnek ışınlarda denetleyebilir; bölge sınırını vermez. Modelsiz bir seçenek olarak da tartılır.
- **Çalışma ortamı** bu deponun görüntüleyicisidir; uygulamada web teknolojisi yoktur (K6).
- **Eğitim aracı** uygulamanın dışında, çevrimdışıdır: PyTorch 2.0.1 (K75).
- **Kaplama ve kaynak yüzeyler** (kullanıcı, 2026-11-28). Tet ağının temsili kesişen cisimlerde yüzeye dokunur: köşeler ızgaraya kaynaşır, zarfın yarığı kesişim çizgisinin çevresinde yüzeyi açar. Temsilin üçgenleri kaplanırsa UV yarıkta ve kaynaşan köşelerde bozulur. Görünürlük ile çizim bu yüzden ayrılır: model hangi yüzlerin görünür olduğunu söyler, çizim asset'in kaynak üçgenleriyle yapılır. Orijinal yüzeylere ihtiyaç duyan kaplamaya gelinince görevleri açılır; öncesinde başka işler yapılır.
  - *A, kaynak üçgenlerle (şimdilik önerilen).* Listedeki (nesne, yüz) çiftleri kaydın bağıyla kaynak üçgenlere çevrilir: temsilin her üçgeni kaynak üçgenini, her parça yüzünü bilir (`etiket-kaydi.md` "3."). Kaynak üçgenler kendi köşeleri, UV'leri, normalleri ve malzemesiyle derinlik testli çizilir; kesişimi derinlik testi piksel düzeyinde çözer, yarık yoktur. Derinlik testi sıralama değildir, bedeli tamponun temizlenmesi ve sınanmasıdır: kusursuz etiketle A ile B arasındaki fark 1080p'de kare başına 10–20 µs'dir (`hiz-payi.md` "2."). Bugün darboğaz görünürlük cevabının kendisidir (modelin sorgusu milisaniyelerdedir).
  - *Yarık bandı.* Etiket temsilden gelir, orijinal çizimde yarık yoktur. Yarıktan görünen iç yüz listeye girer, orijinal çizimde derinlik testi onu örter; fazla yüz doğruluğu bozmaz. Orijinal çizimde yalnız yarık bandının (w = 0,01) içinde görünen küçük bir yüz etikette görünmez sayılır ve delik bırakır. Sıklığı ölçülmedi; GPU kâhiniyle (iki kimlik görüntüsü) ölçülür.
  - *B, sıralamasız.* Tet ağının amacı olan derinlik tamponsuz ve sıralamasız çizim B'dir: parçalar ekranda örtüşmez. Kaplama korunur: parçanın her köşesi bir kaynak üçgenin içindedir, UV onun ağırlık merkezi koordinatlarıyla bulunur. Ön koşul çekirdeğin parça (hücre) ile kaynak üçgen bağıdır (`etiket-kaydi.md` "7.", üçgen düzeyi); bir yüz UV dikişli birkaç kaynak üçgendense bağ yüz düzeyinde yetmez. Modelli B için model kesin parçaları vermelidir; bu, bugünkü yüz listesinden büyük bir adımdır.

## 8. Literatür

Model seçiminin (T3.4) başlangıç noktaları.

- [N-BVH (SIGGRAPH 2024)](https://graphics.cg.uni-saarland.de/publications/weier-2024-neural-bvh.html): sınır hacim hiyerarşisiyle sinirsel ışın sorguları; sahneye özgü eğitilir.
- [NeuralPVS: Learned Estimation of Potentially Visible Sets](https://arxiv.org/html/2509.24677v1) ([kod](https://github.com/windingwind/neuralpvs)): froxel ızgarası ve evrişimli ağla olası görünür küme; ~10 ms, %1'in altında hata, yeni sahnede ince ayar istemez; kesinlikten vazgeçer.
- [Neural Visibility Cache for Real-Time Light Sampling](https://arxiv.org/html/2506.05930v1): ışık örneklemesi için sahneye özgü görünürlük modeli.
- [Efficient Ray Traversal of Constrained Delaunay Tetrahedralization (Maria, Horna, Aveneau 2017)](https://scitepress.org/Papers/2017/61310/pdf/index.html) ve [Compact Tetrahedralization-based Acceleration Structure for Ray Tracing (Aman, Demirci, Güdükbay)](https://arxiv.org/pdf/2103.02309): tet ağında ışın yürüyüşü.
