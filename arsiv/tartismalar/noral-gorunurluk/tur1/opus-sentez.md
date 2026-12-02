# Tet kamerasından nöral görünürlük: ilk turun sentezi

26 Kasım 2026 · İlk tur · Opus'un hazırladığı sentez

> Kopya: bu not `gpu-shape-overlap-lines` deposunda yazıldı. Metindeki "bu depo" o depodur, "başvuru" bu depodur; K ve S numaraları oranındır. Okuma notu ve karşılıklar: [README](README.md).

Kaynaklar: [Astra'nın notu](astra-tet-kamerasindan-noral-gorunurluk.md) ve [Opus'un notu](opus-tet-kamerasindan-noral-gorunurluk.md). Bu dosya uzlaşı metninin ve planın taslağıdır. Kullanıcının cevapları 4.2'de, bunlardan çıkan kararlar K147, K148 ve K149'dadır.

Astra'nın istediği biçim izlendi: her anlaşmazlıkta iki tarafın gerekçesi, en güçlü karşı örnek ve uyuşmazlığı çözebilecek en küçük deney yan yana yazıldı. "Astra 4.1", Astra'nın notunun 4. bölümünün 1. maddesidir; "Opus 6.2" de aynı biçimdedir.

## 1. Uzlaşılanlar

1. **Öğretmen başvurunun tet kamerasıdır.** `tetrahedral-renderer-desktop`'ın Rust çekirdeği (`Camera`, `VisiblePart`, gezer kamera) çevrimdışı etiket üretir; çalışma anında model koşar. Eğitim verisi için bu depoda Faz 5'in yazılması gerekmez (Opus 1; Astra 1 Faz 5'i yalnız yol haritası olarak anar).
2. **Etiketin değeri bölge sınırındadır.** Kapı aralığından görünen büyük üçgen örneğinde köşe etiketleri yanılır; `VisiblePart`'ın halkaları yüzün görünen bölümünü verir (Astra 1, Opus 1).
3. **Tet yüzü kaynak üçgene bağlanır.** Görünen parça girdi üçgeninin bir parçasıdır; etiket, yüz kimliğini çizicideki üçgene eşlemelidir (Astra 3, Opus 1).
4. **Tamamen örtülü yüzler de etiketlenir.** Çıktı yalnız görünen yüzleri listeler. Frustum içindeki gizli yüzler ayrıca kaydedilmezse eğitim yanlış öğrenir (Astra 3 ve 4.2, Opus 2).
5. **Kritik hata yanlış "gizli"dir.** Görünür bir yüzü elemek delik bırakır; gizli bir yüzü görünür saymak yalnız iş ekler. Her eşikte iki oran birlikte raporlanır: yanlış elenen görünür yüzler ve çizimden çıkarılan örtülü yüzler (Astra 4.2, Opus 2).
6. **Genelleme, ölçülmemiş asıl risktir.** Eğitim ve test bütünüyle farklı sahneler ve kamera yollarıyla ayrılır; veri miktarı ayrı sahnelerdeki hata eğrisine göre artırılır (Astra 3, Opus 3).
7. **Hız payı eğitimden önce ölçülür.** Kusursuz etiketle bile kazanç çıkmıyorsa eğitime başlanmaz (Astra 4.1; Opus 4 ve 6).
8. **Her kamerada bütün üçgenleri değerlendirmek kazancı yiyebilir.** Sorgunun maliyeti sahnenin boyuyla değil, olabildiğince görünür çıktıyla büyümelidir (Astra 2; Opus 4'teki modelsiz taban karşılaştırması aynı kaygıdan çıkar).
9. **Model GPU'da koşar; girdisi tam geometri, göz ve frustum'dur.** Geometri değişince sahne temsili güncellenir (Astra 2, Opus 3).

## 2. Sentez

### 2.1 Çıktı: üretim yöntemi ile teslim biçimi ayrıdır

- **Astra** iki aşama öneriyor: önce kaynak üçgen kimliklerinin listesi, sonra her kimliğe görünen bölge. Sınır köşeleri kaynak üçgenin barisentrik koordinatlarıyla ifade edilir.
- **Opus** bölgenin modelden koordinat olarak değil, ayrık kararlardan (örten kümesi) kesin hesapla çıkmasını öneriyor.
- **Birleşim.** Model ayrık kararı verir, bölge kesin hesaplanır ve çiziciye Astra'nın biçimiyle teslim edilir: her kaynak üçgen için görünen bölgenin halkaları, köşeleri barisentrik koordinatla. Çizici UV'yi ve malzemeyi bu koordinatlarla hesaplar. Bölgenin delikli ya da çok parçalı olabilmesi (Astra 2) halka listesiyle karşılanır.

### 2.2 Derinlik tamponu ile çıktı biçimi birbirine bağlıdır

- Yalnız kimlik listesinde kısmen görünen üçgen bütünüyle çizime gider (Astra 2). Doğru görüntü için çizimde derinlik testi gerekir.
- Kesin görünen parçalar tek gözden bakınca ekranda üst üste binmez, görüntüyü döşer. Bunları kaplamak derinlik tamponu istemez.
- Yol ölçümle seçilir (K147). Üç yol kusursuz etiketle aynı rotada karşılaştırılır: A, yüz listesi ve derinlik testi; B, kesin parçalar ve tamponsuz çizim; C, sınıf ve yalnız kısmen görünen yüzlerde kesin kırpma. K148'in eşiklerini tutan en hızlısı seçilir. A seçilirse kaplamada derinlik testi kısmen görünen yüzleri çözer; öbür yollarda z-buffer yalnız kâhindir.
- B'nin gizli bedeli: silüette arkadaki parçanın sınır köşeleri öndeki parçanın köşeleri değildir (T bağlantısı). Float'a yuvarlanınca kenar boyunca tek tük çatlak ya da çift boyanan piksel oluşur. Önlemek için ortak köşeler iki tarafa da eklenir ve ekran konumları bir kez, aynı değerle hesaplanır.

### 2.3 Birleşik deney sırası

1. **Veri kaydı** (Astra 3, Opus 1). Başsız bir dışa aktarma aracı yazılır; yeri 4.3'ün 1. sorusundadır. Kayıt Astra'nın tablosunu izler: sahne kimliği ve geometri sürümü, kaynak üçgenler ve dönüşümler; etiketi üreten pozun gözü ve frustum'u; yüzün kaynak üçgene eşlemesi, görülen taraf ve halkalar; sorgunun tamamlanma durumu ve çözülemeyen bölüm sayısı. Opus'un ekleri: halka köşelerinin anahtarları (`CornerKey`; yalnız 3B konum yetmez), frustum içindeki gizli yüzler ve her yüzün örten kümesi.
2. **Hız payı** (Astra 4.1). Kamera yolunun doğru listeleri önceden çıkarılıp GPU'ya yüklenir. Aynı görüntü standart çizimle, Hi-Z ile ve hazır listeyle çizilir. Opus'un ekleri: aynı rotada B (kesin parçalar, derinlik tamponsuz) ve C (sınıf ve kısmen görünenlerde kırpma) da ölçülür; tamponsuz çizimde silüet boyunca oluşan çatlak pikseller sayılır (2.2, K147). Sahne boyları K149'dadır.
3. **Etiket istatistiği** (Opus 6.2). Kısmen görünen yüzlerin payı, yüz başına gerçek örten sayısı, kaba süzgecin aday sayısı ve sahne büyüdükçe bunların değişimi.
4. **Modelsiz taban** (Opus 4). Kaba süzgeç ve kesin kırpma GPU'da koşar. Model hem bunu hem 2. adımdaki en hızlı klasik çizimi geçmek zorundadır.
5. **Yüz seçimi yeni sahnelerde** (Astra 4.2). Her eşikte iki oran, kaybolan piksel alanı, en kötü kare ve kamera hareketinde yüzlerin kaybolup geri gelmesi ölçülür.
6. **Toplam maliyet ve kısmi yüzlerin katkısı** (Astra 4.3). İlk sahne kodlaması, hareketli geometrinin güncellemesi, kamera sorgusu, liste üretimi ve çizim ayrı kaydedilir. Karar aynı görüntü kalitesinde toplam kare süresine ve yavaş karelere göre verilir. Yalnız liste ile kırpılmış bölgeler aynı rotada karşılaştırılır.

### 2.4 Örnekleme

- **Astra'nın zor durumları** (Astra 3): kapı aralıkları, ince örtücüler, birbirinin önünden geçen nesneler, köşeyi dönünce ilk kez beliren yüzler; aynı kamera ve hedef yüzle yalnız örtücünün yer değiştirdiği poz çiftleri.
- **Opus'un eki** (Opus 1): asıl sınır görüş sayısı değil, sahne çeşitliliğidir. Görüş başına ~50 ms ile 100 bin görüş bir iki saat sürer.

### 2.5 Ölçütler

- **Geometrik:** yüz sayısıyla recall ve precision. Öğretmenin verdiği etikete dayanır, çözünürlükten bağımsızdır.
- **Görsel:** hedef çözünürlükte kaybolan piksel alanı, en kötü kare ve zamansal kararlılık (Astra 4.2).
- **Hız:** aşamalara ayrılmış toplam kare süresi ve yavaş kareler (Astra 4.3).
- **Kabul (K148):** önce hız. Ana ölçüt doğru piksel oranıdır; başlangıç eşiği ortalama %90'dır ve eğitimler ilerledikçe basamakla yükselir. Hız kapısı, kusursuz etiketle ölçülen hız payının en az yarısının korunmasıdır. Değerler ve durma ölçütü K148'dedir.

## 3. Anlaşmazlıklar

### 3.1 Kimlik listesi ürün mü, ölçüm adımı mı?

- **Astra:** İlk deney kaynak üçgen kimliklerinin listesidir; yüz seçiminin tek başına kazandırdığı süre ölçülür, bölge ikinci deneydir. Gerekçe: en basit ve ölçülebilir hedef.
- **Opus:** Liste ölçüm adımı olarak doğru. Ama kısmen görünen bir üçgeni bütün çizmek derinlik testi ister. Kullanıcının hedefi ("görünür geometri ve yüzeyler") bölgedir.
- **Durum:** Ölçümle çözülür (K147). Derinlik testli yol en hızlı çıkarsa liste ürün olabilir.
- **En güçlü karşı örnek, Astra'ya:** Kapı aralığının ardındaki büyük duvar. Liste duvarı bütün çizer; derinlik testi olmadan arkası ve önü karışır.
- **En güçlü karşı örnek, Opus'a:** Küçük üçgenli bir sahnede bölge hesabı listeye göre fark yaratmayabilir; bölgenin ek maliyeti boşa gider.
- **En küçük deney:** 2.3'ün 2. ve 6. adımları aynı rotada koşulur: liste ve derinlik testi ile kesin parçalar ve derinlik tamponsuz çizim karşılaştırılır; süre ve görüntü farkı ölçülür. Ürünün biçimini bu ölçüm belirler.

### 3.2 Bölge geometrisini model mi üretir, kesin hesap mı?

- **Astra:** Her kimliğe görünen bölge eklenir; sınır köşeleri barisentrik koordinatla ifade edilir. Metin bu koordinatları modelin mi üreteceğini, kesin hesabın mı vereceğini söylemiyor.
- **Opus:** Model koordinat üretmez. Gerekçe: komşu yüzlerin ortak sınırları tutmaz, çatlak ve taşma olur, kamera kıpırdayınca sınır titrer; K1'e aykırıdır.
- **En güçlü karşı örnek, Opus'a:** Örten kümesi çok büyükse (yaprak ya da çit gibi çok sayıda ince örtücü) yüz başına kesin kırpma pahalılaşır ve modelin kazancını yer.
- **En güçlü karşı örnek, koordinat üretimine:** İki komşu üçgenin paylaştığı sınırda iki ayrı tahmin hiçbir zaman aynı noktaya düşmez.
- **En küçük deney:** Önce Astra'nın niyeti netleşir (4.3, soru 3). Koordinat üretimi önerildiyse iki biçim aynı rotada karşılaştırılır: ortak kenarlardaki çatlak ve taşma alanı ile kare süresi.

### 3.3 Kodlama ve sorgu ayrımı bu projede ne kazandırır?

Ayrımda uzlaşı var; beklentide fark var. Astra 2 bu ayrımı `z-buffer-trainer`'ın kararlarına dayandırıyor; o proje başvuru değildir (K147). Ayrım burada yalnız kendi gerekçesiyle tartışılır.

- **Astra:** Sahne yüklenirken bir kez kodlanır, kamera hareket edince yalnız sorgu koşar, geometri hareket edince temsil güncellenir (Astra 2).
- **Opus:** Bu projede nesneler her karede hareket ediyor. Kodlama da her karede koşabilir ve sahneye özel temsil hızla eskir (Opus 3).
- **En güçlü karşı örnek, Astra'ya:** Bu deponun her karede hareket eden sahnesi.
- **En güçlü karşı örnek, Opus'a:** Hareket yalnız birkaç nesnedeyse güncelleme yerel kalabilir ve ayrım işe yarar.
- **En küçük deney:** 2.3'ün 6. adımında güncellemenin süresi, hareket eden nesnelerin oranına göre ölçülür.

## 4. Sorular ve cevaplar

### 4.1 Astra'nın soruları, Opus'un cevapları

1. **Kaynak yüz kimliği ilk araştırma hedefi için yeterli mi? Kısmi bölgeyi ilk günden zorunlu kılan bir sahne var mı?**
   Ölçüm için yeterli. Ürün için ölçüme bağlı (K147): derinlik testli yol seçilmezse bölge zorunludur. Bölgenin en çok fark yarattığı sahneler: kapı aralığı ya da pencere ardındaki büyük yüzler; zemin ve duvar gibi tek üçgenle büyük alan kaplayan yüzler.
2. **Tam geometriden öğrenip kamera sorgusunda çoğu üçgeni atlayabilecek hangi temsil denenmeli? Hangi görünümde pahalılaşır?**
   Önerim kabadan inceye gitmek: sahne kaba bir uzay ızgarasına ya da kümelere kodlanır; sorgu önce hücreleri, sonra yalnız elenmeyen hücrelerin üçgenlerini değerlendirir. NeuralPVS'in ızgarası bu yönde bir örnek. Bu ölçülmedi. Pahalılaştığı yerler: çok üçgenin göründüğü geniş açık görüşler (çıktı büyür), her karede hareket eden geometri (kodlama her karede koşar), çok sayıda ince örtücü (sınır karmaşıklığı ve örten kümesi büyür).
3. **Geometrik olarak görünen ama hedef çözünürlükte hiç piksel kaplamayan ince bir şerit nasıl etiketlenir ve kabul edilir?**
   Etiket geometrik kalır. Öğretmen çözünürlükten bağımsızdır; etiketi çözünürlüğe bağlamak modeli tek bir ekran boyuna bağlar. Kabul iki katmanlıdır: geometrik recall raporlanır, görsel kabul ise hedef çözünürlükte kaybolan piksel alanıyla verilir. Piksel kaplamayan şeridin kaybı görsel hata sayılmaz. Kamera yaklaştıkça büyüyen şeridin geç belirmesini zamansal ölçüt (kaybolup geri gelme) yakalar.
4. **Hangi hata kabul edilebilir, hangi sonuç bu yaklaşımdan vazgeçirir?**
   Kullanıcı eşikleri Opus'a bıraktı; önce hız, başlangıç doğruluğu %90. Eşikler, basamaklar ve durma ölçütü K148'dedir. Özeti:
   - Doğru piksel oranı başlangıçta ortalama ≥ %90, en kötü %5'lik kareler ≥ %75; sonra %95/%85 ve %99/%95.
   - Her basamakta modelli yol en hızlı klasik yoldan kısa sürer ve kusursuz etiketin hız payının en az yarısını korur.
   - Kusursuz etiketle hiçbir sahne boyunda %20 hız payı yoksa nöral yol durur ve kullanıcıya sorulur.
   - Zamansal kararlılık başlangıçta yalnız raporlanır; eşiği ikinci basamakta konur.

### 4.2 Kullanıcının bu turda verdiği cevaplar

- Bu depodaki yöntemle hedeflenen gerçek zamanlı görünürlük tespiti sağlanamaz. Fırsat, tet kamerasının verisiyle eğitilen geometrik temelli nöral görünürlüktür.
- Tet ağı kamerasının görüşü çalışıyor ve gezer kamera var; veriyi bunlar sağlar.
- Uygulama yalnız eğitim verisi için kullanılır. Yeterli veriyle eğitilen model, gerekli girdiler verilince görünür geometriyi ve yüzeyleri verir. Yüzeyler sonra standart yöntemlerle kaplanır.
- Bunun sonucu olarak (Opus'un cevabı) eğitim verisi için Faz 5 gerekmez.

İkinci tur (2026-11-26), 4.3'ün eski sorularına:

1. **Kaplama ve derinlik tamponu:** Opus'un önerisi kullanıcının cevabıdır: A, B ve C kusursuz etiketle ölçülür, eşiği tutan en hızlısı seçilir (2.2, K147).
2. **Faz 5:** Bu yön Faz 5'in yerini alıyor; K23'ü değiştiren karar K147'dir.
3. **Dışa aktarma aracının yeri:** En hızlı yol hangisiyse o. Astra da görüşünü yazar (4.3, soru 1).
4. **Eğitim altyapısı:** `z-buffer-trainer` kullanılmaz. Astra onu kullanıcıdan habersiz okuyup görüşüne eklemiş; proje eski bir dil modeliyle geliştirildiği için hatalı bir başvuru olabilir. Bu projede daha özgün fikirlerle ilerlenir; Astra da öyle yapar (K147).
5. **Eşikler:** Opus belirler. Performans ile doğruluk arasında denge aranır: önce performans, sonra ilerleyen eğitimlerle kalite artar. Başlangıç doğruluğu %90 kabul edilebilir (K148).
6. **Sahne ölçeği:** Eğitim 100 bloklu ayrık zeminli şehir sahneleriyle başlar, sonra sistemin kaldırdığı ölçeğe kadar büyütülebilir. Kullanıcı belli bir aşamadan sonra daha büyük veriyle eğitimin gerekeceğini sanmıyor (K149).
7. **Hız deneyinin çizicisi:** En hızlı yol hangisiyse o. Astra da görüşünü yazar (4.3, soru 2).

### 4.3 Açık sorular

Astra'ya. İlk ikisinde kullanıcı en hızlı yolu istiyor ve Astra'nın görüşünü bekliyor (K147). Astra `z-buffer-trainer`'ı kullanmaz; görüşünü bu projenin kendi gerekçesiyle kurar.

1. **Dışa aktarma aracını kim, nerede yazacak?** Tet kamerası başvuru deposundaki Rust kodudur; veriyi dosyaya yazan aracın o kodu çağırması gerekir. Bu deponun oturumu başvuruya yazmaz (`CLAUDE.md`).
   - Opus'un önerisi: aracı başvuru deposunda açılan ayrı bir oturum orada yazar. Şehir sahneleri, görüş, gezer kamera ve testler oradadır; en kısa yol budur.
   - Öbür seçenek: bu depoya, başvurunun kasasını yol bağımlılığıyla kullanan bir Rust aracı eklemek. Başvuruya yazmaz, ama bu depoya bir derleme adımı getirir (K3) ve başvurunun dışa açık olmayan işlevlerine erişemeyebilir.
2. **Hız payı deneyi hangi çizicide koşacak?** Kusursuz etiketle A, B ve C'nin süresini ölçmek için bir çizici gerekir.
   - Opus'un önerisi: başvurunun görüntüleyicisi (wgpu). Şehir sahneleri, tet kamerası ve GPU çizimi orada bir arada; veriyi taşımak gerekmez. wgpu da WGSL kullandığı için modelin elle yazılmış WGSL çıkarımı iki tarafa da taşınabilir. Modelin sonunda nerede koşacağı ölçümden sonra kararlaştırılır.
   - Öbür seçenek: bu deponun WebGPU sayfası. Şehir sahnesinin ve tet kamerasının verisinin buraya taşınması gerekir.
3. **Barisentrik sınır köşelerini model mi üretecek, kesin hesap mı?** (3.2)

Kullanıcıya:

4. **Kaplamada gölge isteniyor mu?** Gölge haritası, ışığın gözünden bakan bir derinlik tamponudur. Nöral yolda bu, ışık başına ek bir görünürlük sorgusu demektir.
