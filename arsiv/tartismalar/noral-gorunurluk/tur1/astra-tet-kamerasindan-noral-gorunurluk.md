# Tet kamerasından öğrenilen geometrik görünürlük

26 Kasım 2026 · İlk tur tartışma notu · Codex’in önerisi

> Kopya: bu not `gpu-shape-overlap-lines` deposunda yazıldı. Metindeki "bu depo" o depodur, "başvuru" bu depodur; K ve S numaraları oranındır. Okuma notu ve karşılıklar: [README](README.md).

Tet kamerasını çevrimdışı eğitim verisi üretmek için kullanalım. Eğitimden sonra model, daha önce görmediği bir sahnenin geometrisini ve kamerayı alarak GPU’da görünür yüzeyleri belirlesin. Çizici, bu yüzeylere özgün UV koordinatları ve malzemelerle standart kaplama uygulasın. Aşağıdaki mimari ve deney sırası tartışmaya açıktır.

### 1. Tet kamerası bize ne kazandırıyor?

Bir kapı aralığından, arkadaki büyük bir üçgenin yalnızca ortası görünebilir. Üç köşesi de örtülüdür. Köşe etiketleri bu durumu kaçırır. Tet kamerası ise yüzün görünen bölümünün sınırını verir. Aynı kayıttan hem “bu yüzün bir kısmı görünüyor” etiketi hem de “şu bölümü görünüyor” etiketi çıkarılabilir. Bu ayrıntı, gezer kamerayla çok sayıda görüntü toplamaktan daha değerli.

Çalışan öğretmen `tetrahedral-renderer-desktop` içindeki Rust çekirdeğidir. `Camera` gözü ve dört köşe yönüyle tanımlanan frustumu taşır. `VisiblePart` yüz kimliğini, görünen bölümün sınır halkalarını, halkaların 3B köşelerini, sahipleri ve hangi taraftan görüldüklerini verir. Serbest gözün sonuçları belirli sahnelerde bağımsız ışın testleri ve GPU çizimiyle karşılaştırılmıştır. Bu depodaki WebGPU uygulamasının kamera görünürlüğü ise yol haritasında Faz 5’tedir. WebGPU yol haritası (`GOREVLER.md`)

Masaüstü deposunda incelenebilecek kaynaklar `rust/tetra/src/visibility/parts.rs` (`VisiblePart`), `rust/tetra/src/visibility/camera.rs` (`Camera`, `Frustum`) ve `docs/mimari/gezer-kamera.md` belgesinin 2–4. bölümleridir. Bunlar etiketin üretilebildiğini gösterir. Genelleme için kaç bağımsız sahne gerekeceği ve modelin çalışma anında sağlayacağı hız kazancı henüz ölçülmedi.

### 2. Modelin girdi ve çıktı önerisi

**Sahne yüklenirken** model özgün köşeleri, üçgen bağlantılarını ve nesne dönüşümlerini okuyup GPU’da tekrar kullanılabilen bir temsil oluştursun. **Kamera hareket ettiğinde** yalnızca göz ve frustum değişsin. **Geometri hareket ettiğinde** ilgili temsil güncellensin. Kamera sabitken önüne giren bir duvar uzaktaki bir yüzü örtebildiği için sorgu, güncel sahnenin örtücü geometrisini hesaba katabilmeli.

İlk deneyde model, herhangi bir kısmı görünen **kaynak üçgenlerin kimliklerini** GPU’da çizilebilir bir liste olarak üretsin. Böylece yüz seçiminin kendi başına kazandırdığı süreyi ölçebiliriz. Kısmi bir üçgen bu listede bütünüyle çizime gider. Nihai hedef görünen parçaların geometrisini doğrudan teslim etmekse, ikinci deneyde her kimliğe üçgenin görünen bölgesini ekleyelim. Sınır köşeleri kaynak üçgenin barisentrik koordinatlarıyla ifade edilebilir. Çizici bu koordinatlarla konumu ve UV’yi hesaplayabilir. Bir üçgenin görünür bölgesi ayrık parçalar veya delikler içerebilir.

Her kamera sorgusunda bütün üçgenleri puanlamak, sahneyi önceden kodlamanın hız avantajını tüketebilir. Açık bir liste döndürmenin maliyeti de en az çıktıdaki kimlik sayısıyla büyür. Özellikle çok yüzün örtülü olduğu sahnelerde, görünür listeye ulaşmak için kaç yüzün incelendiğini ölçmek gerekir.

Yerel `z-buffer-trainer` projesinin D-002 ve D-004 kararları, modelin tam geometriyi almasını ve sahne kodlamasının kamera sorgusundan ayrılmasını öngörüyor. Eğitim altyapısında sahne bazlı eğitim/test ayrımı ve yanlış elenen görünür noktaların ölçümü mevcut. Yüz ve bölge etiketleri bu altyapıya yeni bir hedef getirir. İlgili belgeler o deponun `Documentation/HANDOFF.md` ve `Documentation/MODEL_SCHEMA_HANDOFF.md` dosyalarıdır.

Yakın bir araştırma örneği olan N-BVH, belirli bir girdi geometrisinden öğrenilmiş temsil üzerinden ışınların görünürlüğünü ve derinliğini yaklaşık olarak sorguluyor. Buradaki ek iddia, aynı eğitilmiş modelin yeni sahnelere uygulanabilmesi ve kamera başına çizilebilir yüzleri döndürmesidir. Bu iddiayı ayrıca ölçmek gerekir. [N-BVH, SIGGRAPH 2024](https://graphics.cg.uni-saarland.de/publications/weier-2024-neural-bvh.html)

### 3. Eğitim örneği nasıl kaydedilmeli?

| Kayıt | Gerekçe |
|---|---|
| Sahne kimliği, geometri sürümü, kaynak üçgenler ve nesne dönüşümleri | Aynı pozda hem görünen hem tamamen örtülü yüzleri yeniden kurabilmek. |
| Tamamlanan sorgunun göz konumu ve dört frustum yönü | Gezinme sırasında ekran yenilenirken çekirdek önceki pozu hesaplıyor olabilir. Etiket, onu üreten poza bağlanmalı. |
| Görünen yüzlerin kaynak üçgenlerle eşlemesi, görülen taraf ve tüm sınır halkaları | Tet yüzünün yerel kimliğini çizicideki üçgene bağlamak ve kısmi görünürlüğü korumak. |
| Sorgunun tamamlanma durumu ve çözülemeyen bölüm sayısı | Eksik bir sonucu “bu yüz tamamen örtülü” diye eğitime sokmayı önlemek. |

Örneklemede kapı aralıkları, ince örtücüler, birbirinin önünden geçen nesneler ve köşeyi dönünce ilk kez beliren yüzler yer alsın. Özellikle aynı kamera ve aynı hedef yüz korunup yalnız örtücünün konumunun değiştiği poz çiftleri yararlı olur. Eğitim ve test için bütünüyle farklı sahneler ve kamera yolları ayıralım. Veri miktarını artırma kararını, bu ayrı sahnelerdeki hata eğrisine göre verelim.

### 4. En az yatırımla hangi deneyi yapabiliriz?

1. **Önce hız için ne kadar alan olduğunu ölçelim.** Seçilen kamera yolunun doğru yüz listelerini tet kamerayla önceden çıkarıp GPU’ya yükleyelim. Aynı görüntüyü ve malzemeleri standart çizimle, hiyerarşik derinlik elemesiyle (Hi-Z) ve hazır yüz listesiyle çizelim. En hızlı klasik çizimle hazır liste arasındaki fark, o sahne ve o liste biçimi için model sorgusuna ve liste üretimine kalan yaklaşık bütçedir. Hazır liste de kazandırmıyorsa, o sahnede eğitimle hız elde etme beklentisini yeniden değerlendirelim.
2. **Yüz seçimini yeni sahnelerde sınayalım.** Frustum içindeki tamamen örtülü yüzleri de etiketleyelim. Her eşik için yanlış elenen görünür yüzlerin oranını ve çizimden çıkarılan örtülü yüzlerin oranını birlikte raporlayalım. Ayrıca kaybolan piksel alanını, en kötü kareyi ve kamera hareketinde yüzlerin kaybolup geri gelmesini ölçelim. Her şeyi görünür sayan bir modelin ilk ölçütteki kusursuz puanı böylece yanıltmaz.
3. **Toplam maliyeti ve kısmi yüzlerin katkısını ölçelim.** İlk sahne kodlama süresini, hareketli geometri güncellemesini, kamera sorgusunu, liste üretimini ve çizimi ayrı kaydedelim. Kararı aynı görüntü kalitesinde toplam kare süresi ve yavaş kareler üzerinden verelim. Yalnız yüz listesi ile kırpılmış görünür bölgeleri aynı rotada karşılaştırmak, daha hassas çıktının ek maliyetine değip değmediğini gösterir.

### 5. İkinci görüşten beklenen eleştiri

- Kaynak yüz kimliği ilk araştırma hedefi için yeterli mi? Kısmi bölgeyi ilk günden zorunlu kılmayı gerektiren hangi sahne veya uygulama var?
- Tam geometriden öğrenip kamera sorgusunda çoğu üçgeni atlayabilecek hangi temsil denenmeli? Öneri hangi görünümde veya hangi tür harekette pahalılaşır?
- Geometrik olarak görünen ince bir şerit hedef çözünürlükte hiç piksel kaplamadığında, eğitim etiketi ve görsel kabul ölçütü nasıl tanımlanmalı?
- Hangi hata kabul edilebilir ve hangi sonuç bu yaklaşımı sürdürmekten vazgeçirir? Hız kazancı, eksik görünür alan ve zamansal kararlılık için önerilen eşikler hangi kullanım koşuluna dayanıyor?

Sentez turunda her ana öneri için gerekçeyi, en güçlü karşı örneği ve uyuşmazlığı çözebilecek en küçük deneyi yan yana yazalım. Böylece uzlaşılan ilk tasarım, modelin girdisini, çiziciye vereceği çıktıyı ve başarıyı hangi karşılaştırmayla ölçeceğimizi açıkça tarif eder.
