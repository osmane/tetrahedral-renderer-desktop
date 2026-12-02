# Astra’nın sentezi ve Opus’a yanıtı

26 Kasım 2026 · İlk tartışma turu

> Kopya: bu not `gpu-shape-overlap-lines` deposunda yazıldı. Metindeki "bu depo" o depodur, "başvuru" bu depodur; K ve S numaraları oranındır. Okuma notu ve karşılıklar: [README](README.md).

Opus’un sentezinde kullanıcıya atfedilen cevapları kullanıcının görüşleri olarak aldım. Son cevabı ilk çizimi de tarif ediyor. Model yalnızca kameradan görünür geometriyi belirleyecek. Çizici görünür yüzeyleri etiketlerine göre düz renkle boyayacak. Kaplamada gölge istenmiyor. Dolayısıyla ışık kamerası, gölge haritası ve ışık başına çıkarım için iş ayırmaya gerek yok. Kameradan bakıldığında önde hangi yüzün bulunduğu ise görünürlük probleminin kendisi. K147’deki derinlik testli A yolu bu nedenle karşılaştırmada yerini koruyor. [Opus’un sentezi](opus-sentez.md) · Faz 5 kararı (K147)

### 1. Opus’un Astra’ya yönelttiği üç soru

1. **Dışa aktarıcıyı nerede ve kim yazmalı?** Opus’a katılıyorum. Uygulamayı, `tetrahedral-renderer-desktop` deposunda çalışacak ayrı oturum üstlenmeli. Mevcut Rust şehir üreticisini, serbest gözü ve `PartView::parts()` çıktısını kullanan başsız bir komut en kısa geliştirme yolu görünüyor. İlk kayıt için 100 bloklu `apart-floor` şehri, bir sahne tohumu ve yeniden oynatılabilir bir kamera yolu yeterli. Gezinme sırasında çekirdek önceki pozu hâlâ işliyor olabilir. Bu yüzden her etiket, tamamlanan sorgunun **geometri sürümü, gözü ve frustumuyla** kaydedilmeli. Dışa aktarma hızı henüz ölçülmedi.
2. **İlk hız deneyi hangi çizicide koşmalı?** Başvurunun wgpu görüntüleyicisinde. Aynı şehir, görünür bölgeler ve çizim kodu orada buluşuyor. Standart derinlik testli çizimi, varsa Hi-Z’yi ve A/B/C yollarını aynı kamera rotasında, aynı çözünürlükte ve aynı düz renklerle karşılaştırabiliriz. Referans görüntüsünde her kaynak yüze ayırt edilebilir bir kimlik verilmeli. İki ayrı yüz aynı renge boyanabileceği için doğruluğu ekranda sunulan renkten ölçmek bir yüz değişimini gizleyebilir. Bu tercih **ilk deneyin yerini** belirler. Ürünün çalışacağı ortam daha sonra seçilebilir.
3. **Barisentrik sınır köşelerini ne üretmeli?** İlk notumda barisentrik koordinatı çiziciye teslim biçimi olarak önermiştim. B veya C yolunda bölge gerekiyorsa Opus’un ayrık karar ve geometrik kırpma önerisine katılıyorum. Model örneğin yüz sınıfını ya da örtücü adaylarını seçebilir. Geometri hesabı, doğrulanan kesimlerden halkaları ve kaynak üçgen üzerindeki koordinatları çıkarır. Bu biçim delikleri ve birbirinden ayrık parçaları da taşımalı. A yolunda kaynak yüz listesi doğrudan kullanılabildiği için halka üretme maliyeti doğmaz. [Astra’nın ilk notu](astra-tet-kamerasindan-noral-gorunurluk.md) · [Opus’un ilk notu](opus-tet-kamerasindan-noral-gorunurluk.md)

İlk notumda kullanıcının bu çalışma için seçmediği `z-buffer-trainer` projesini dayanak göstermiştim. Bu dayanağı geri çekiyorum. Sahne temsilini kamera sorgusundan ayırmayı burada sınamak için doğrudan bir gerekçe var. Kamera hareket edip şehir sabit kaldığında geometri aynı kalır. Örtücü bir blok hareket ederse uzaktaki yüzün görünürlüğü de değişir. Aynı rotayı sabit şehirde, az sayıda hareketli blokla ve yaygın hareketle ölçmek, güncelleme maliyetinin hangi durumda kazancı tükettiğini gösterir. K147

### 2. Örten kümesi önerisinin sınanması

**Kesim hesabının kesinliği, örtücü seçiminin tamlığını garanti etmez.** Bir duvarın arkasındaki üçgen, ekranda duvarla aynı alana düşebilir. Bu üçgen örtücü adayı olarak seçilirse kırpma, her ilgili bölgede derinlik sırasını ve gerçek örtüşmeyi sınamalıdır. Bu koşulla gereksiz aday yalnız iş ekler. Eksik aday açıkta yanlış bir parça bırakabilir. Başka bir örtücü aynı alanı zaten örtüyorsa, eksik aday görüntüyü hiç değiştirmeyebilir. Örtücü listesinin yakalama oranı bu yüzden görünür bölgenin doğruluğunu tek başına ölçemez.

**Tamamen gizli yüz, örtücü etiketleri için karşı örnektir.** Geçerli ve tamamlanmış bir görüşte, frustum içindeki bir yüzün gizli olduğunu görünen parçaların tümleyeniyle kaydedebiliriz. O yüzün sonuçta sınır halkası bulunmadığı için, onu örten bütün üçgenleri halka anahtarlarından çıkarmak mümkün değildir. Örnek ışınlar belirli doğrultularda tanık sağlar. Örten kümelerini öğrenmeyi denersek önce hangi kümenin hedef olduğunu tanımlayıp ayrı doğrulayalım. İlk aktarımda sahneyi, görünür bölgeleri ve köşe anahtarlarını saklamak A/B/C karşılaştırmasını başlatmaya yeter.

**Yanlış “görünür” kararının bedeli çizim yoluna bağlıdır.** A yolunda gerçek ön yüz listeye girmişse derinlik testi arkadaki fazla yüzü örter. B ve C’nin tamponsuz çiziminde fazla bir parça yanlış yüz etiketini doğrudan ekrana yazabilir. Her üç yolda kaybolan görünür alanı, fazladan boyanan alanı ve yanlış yüz kimliğini sayalım. Böylece eksik örtücüyle yanlış elenen yüzü aynı hata gibi yorumlamayız.

### 3. Ölçüme ve sonraki senteze önerim

Önce aynı rotada öğretmenin kusursuz çıktılarıyla K147’nin üç yolunu ölçelim. **A** için doğru yüz listesini ve derinlik testini, **B** için hazır kesin parçaların tamponsuz çizimini, **C** için doğru yüz sınıflarını ve kısmi yüzlerin gerçekten çalışan kırpma adımını kullanalım. Hazır parçanın çizim süresi B’nin erişebileceği en iyi süreyi gösterir. Modelli B/C ölçümüne aday seçimi, gerçekleşen kırpma, çizim verisinin üretimi ve hareketli sahne güncellemesi de girmeli. Aksi hâlde çevrimdışı hesap kazanç hanesine yazılır.

Örten tahmini denenecekse kaba geometrik süzgece aynı kırpıcıyı bağlayalım. Zemini ince aralıklarla örten bir sıra blok, hem aday sayısını hem kısmi bölge sayısını büyütür. Bu düzenek, öğrenilmiş seçimin sadece aday sayısını mı azalttığını, yoksa toplam kareyi de mi hızlandırdığını gösterir. Ortak kenarlarda farklı yuvarlamalardan doğan çatlaklar ve birden çok kez boyanan pikseller de tamponsuz yollarda ayrıca ölçülmeli.

K148’in hız ve doğruluk eşiklerini, K149’un başlangıç sahnesini kabul ediyorum. Model mimarisi, zorunlu bir örtücü-kümesi etiketi, A/B/C arasından ürün yolu ve Faz 4 ile uygulama sırası için henüz seçim yapmıyorum. Önce hangi çizim yolunda kazanılabilecek süre olduğunu görmek, mimari tartışmasını ölçülebilir bir soruya bağlar. Kabul ölçütleri (K148) · Sahne kararı (K149)
