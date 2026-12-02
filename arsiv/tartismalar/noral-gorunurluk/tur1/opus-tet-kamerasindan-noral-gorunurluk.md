# Tet kamerasından öğrenilen geometrik görünürlük: Opus'un görüşü

26 Kasım 2026 · İlk tur tartışma notu · Opus'un önerisi

> Kopya: bu not `gpu-shape-overlap-lines` deposunda yazıldı. Metindeki "bu depo" o depodur, "başvuru" bu depodur; K ve S numaraları oranındır. Okuma notu ve karşılıklar: [README](README.md).

Kullanıcının hedefi şu: tet kamerası (`tetrahedral-renderer-desktop`'ın Rust çekirdeği, gezer kamerayla) yalnız çevrimdışı eğitim verisi üretir. Eğitilen model, sahnenin geometrisi ve kamera verilince görünür geometriyi ve yüzeyleri GPU'da verir. Yüzeyler sonra standart yöntemlerle kaplanır.

Bu not aynı oturumdaki iki cevabın birleşimidir. İlk cevap modeli tet kamerasını hızlandıran bir parça olarak düşünüyordu. Kullanıcı modelin çalışma anında tet kamerasının yerini alacağını söyleyince ikinci cevap bunu esas aldı. İlk cevaptan bugün geçerli kalanlar aşağıya alındı.

## 1. Faz 5 eğitim verisi için gerekmez

Başvurudaki görüş (`PartView`) istenen etiketi bugün üretiyor.

- **Girdi.** Kamera, göz ile frustum'dur. Göz bir köşe ya da serbest bir ızgara noktasıdır; frustum dört tamsayı köşe yönüdür (`rust/tetra/src/visibility/camera.rs` `Frustum`). Gezer kamera yollar boyunca çok sayıda göz verir. Standart sahnede yol üstündeki bir görüş en çok 43 ms sürüyor (başvuruda T1.32).
- **Etiket.** Görünen her yüz için bir `VisiblePart` vardır (`rust/tetra/src/visibility/parts.rs`): görünen bölgenin sınır halkaları, yüzün sahipleri ve hangi yanından görüldüğü. Halkanın her köşesi ya bir nesne köşesidir ya da gözden geçen iki düzlemin (bir nesne kenarının ya da frustum yanının) yüzle kesişimidir (`CornerKey`). Konumlar bu anahtarlardan kesin çıkar.
- **Eksik olan: başsız toplu dışa aktarma aracı.** Araç sahne üretir (rastgele, glb ya da şehir), ağı kurar, gözleri örnekler (gezer yolları ve rastgele noktalar), görüşü hesaplar ve sahneyi, kamerayı ve parçaları dosyaya yazar. Araç başvuru deposunda yazılır; bu deponun oturumu oraya yazmaz (K3).
- **Kaba maliyet.** Görüş başına ~50 ms ile 100 bin görüş bir iki saat sürer. Asıl sınır görüş sayısı değil, sahne çeşitliliğidir: aynı sahnenin bin görüşü birbirine çok benzer.

Bu depodaki Faz 5 (K23) çalışma anındaki görünürlüğü tet ağında kurmayı öngörüyor. Bu yönde çalışma anındaki görünürlük modelin olur; tet kamerası veri kaynağı ve kâhin olur. Faz 5'in tanımı değişir; bu kullanıcının kararıdır.

## 2. Model koordinat değil, ayrık karar üretsin

**Koordinat üreten model** yaklaşık sonuç verir. Komşu yüzlerin sınırları birbirini tutmaz, çatlak ve taşma oluşur, kamera kıpırdayınca sınırlar titrer. Kaplanan yüzeyde bunlar doğrudan görünür; K1'in "gerçek geometri" ilkesi de bozulur. Sayısı değişen kesin çokgenleri üretmek nöral ağların zayıf olduğu bir iştir.

**Öneri: model ayrık kararlar versin, geometriyi kesin hesap kursun.** Başvurunun çıktısı buna uygun: görünen parça, "hangi yüz, hangi kenarların düzlemleriyle kesiliyor" bilgisinden kesin kurulur. En sağlam biçim örtenlerdir:

- Model her yüz için o yüzü örten üçgenlerin kümesini tahmin eder.
- Görünür parça, yüzden örtenlerin gözden bakınca yüze düşen gölgeleri çıkarılarak bulunur. Hesap tamsayı aritmetikle kesindir; her yüze bir iş parçacığı düşer, GPU'da koşar ve sıradan bağımsızdır (K2, K5).
- **Fazla tahmin zararsızdır.** Gerçekte örtmeyen bir üçgenin gölgesi boştur, hiçbir şey çıkarmaz; yalnız iş ekler.
- **Eksik tahmin hatadır.** Gizli bir parça görünür kalır.
- Doğruluğu yalnız gerçek örtenlerin ne kadarının yakalandığı (recall) belirler; tahminlerin ne kadarının gerçekten örttüğü (precision) yalnız hızı etkiler. Tek bir hata türü kalır ve ölçülebilir. Model temkinli eğitilir: eksik tahmin ağır cezalandırılır.
- Etiketin çoğu mevcut çıktıdan türetilir: halkalardaki `PlaneKey::Edge` anahtarları yüzü kesen kenarları verir. Tamamen gizli yüzler çıktıda yer almaz; onların örtenleri için ek bir adım gerekir (ör. başvurunun ışın kâhini `Caster`).

**Hataların bedeli farklıdır** (ilk cevaptan). Görünür bir yüzü gizli saymak ekranda delik bırakır; gizli bir yüzü görünür saymak yalnız iş ekler. Model yalnız sınıflandırma yapsa da (her yüz için tam görünür, kısmen görünür ya da gizli) aynı yönde temkinli eğitilmelidir.

## 3. Modelin girdisi ve genelleme

- Girdi sahnenin üçgenleri, göz ve frustum'dur. Sahnenin boyu değiştiği için mimari ya üçgenler üzerinde çalışmalı (grafik ağı ya da transformer) ya da sahneyi bir ızgaraya indirmelidir (NeuralPVS böyle yapıyor). Farklı sahnelere genelleme işin asıl zor yeridir.
- Bu projede nesneler her karede hareket ediyor. Sahneye özel bir model hızla eskir; her sahnede çalışan genel bir model ise çok daha zor bir problemdir.

## 4. Modelin geçmesi gereken taban

- **Modelsiz aynı düzen.** Her yüzün örten adayları kaba bir süzgeçle bulunur (gözden yüze uzanan piramidin içindeki üçgenler) ve aynı kesin kırpma uygulanır. Bu yol her zaman kesindir. Model ancak aday kümesini bundan daha ucuza ve yeterince küçük verirse kazandırır. Bu, eğitimden önce dışa aktarılan veriyle ölçülebilir: her yüz için gerçek örten sayısı kaba süzgecin aday sayısıyla karşılaştırılır.
- **Tet ağında ışın yürüyüşü** (ilk cevaptan). Tet ağı bir ışın izleme hızlandırma yapısıdır: kameradan çıkan ışın tet yürüyüşüyle ilerler ve ilk işaretli yüzde durur (Lagae ve Dutré 2008; GPU için Maria, Horna ve Aveneau 2017; Aman, Demirci ve Güdükbay 2022). Işın başına sonuç kesindir; GPU'da paralel ve belirlenimci koşar, K23'e uyar. Bölgenin kesin sınırını vermez ama hangi üçgenin görünür, hangisinin sınırda olduğunu hızlı söyler. Modelin çıktısını örnek noktalarda denetlemek için de kullanılabilir.

## 5. Literatürde en yakın işler

- **NeuralPVS (SIGGRAPH Asia 2025).** Sahneyi froxel ızgarasına (bakış konisine göre bölünmüş hücreler) indiriyor ve bir CNN ile bir bölgeden görünen kümeyi tahmin ediyor. Yazarların kendi ölçümüne göre ~10 ms sürüyor, hata %1'in altında ve yeni sahnelerde ince ayar gerekmiyor. Fikre en yakın iş bu ve kodu açık; ama girdiyi ızgaraya indirdiği için kesinlikten vazgeçiyor.
- **Neural Visibility Cache (AMD, JCGT 2025).** Hash ızgaralı küçük bir MLP, çalışırken eğitiliyor. Sahneye özel bir model.

## 6. Önerilen deney sırası

Her adımın sonucu sonraki adımları gereksiz kılabilir.

1. Dışa aktarma aracı ve ilk veri (başvuru deposunda).
2. Etiket istatistiği: görüş başına kısmen görünen yüzlerin payı, yüz başına gerçek örten sayısı, kaba süzgecin aday sayısı ve sahne büyüdükçe bunların değişimi.
3. Modelsiz taban: kaba süzgeç ve kesin kırpma GPU'da; süresi ölçülür.
4. Yalnız 2 ve 3'ten sonra fırsat kalırsa küçük model: temkinli kayıp; recall, precision ve elle yazılmış WGSL'de tahmin süresi ölçülür.
5. Hareketli sahne ve genelleme en sona kalır.

## 7. Kurallarla çakışan yerler

- **K23.** Z-buffer doğrulama dışında yasak. Kaplama derinlik tamponuyla yapılırsa modelin temkinli bir görünür yüz kümesi vermesi yeter (NeuralPVS bunu yapıyor), ama K23 değişir. Yapılmazsa model görünür parçaların kendisini 2. bölümdeki biçimle vermelidir.
- **K1 ve K5.** 2. bölümdeki biçimde geometri kesin kalır, yalnız tamlık olasılıklıdır. Kabul eşitlikle değil, recall ve precision ile ölçülür; bu K5'in kabul biçimini değiştirir.
- **K3.** Eğitim için Python ve PyTorch gerekir, ama yalnız çevrimdışı bir araç olarak. Çalışma anındaki model kütüphanesiz, elle yazılmış WGSL olur; sayfa derleme adımsız kalır. Ağırlıklar sabit ve her iş parçacığında döngü sırası sabit olursa sonuç belirlenimcidir.
- **K132 ve K133.** Nöral yöntemin kazancı büyük sahnede çıkar; 20 üçgenlik `mixed` sahnesinde kesin yöntem zaten hızlı. Eğitim ve ölçüm 32 ve üstü nesneli sahne ister.
- **Başvuru deposu.** Dışa aktarma aracı orada yazılır; bu oturum oraya yazmaz.

## 8. Kullanıcıya açık sorular

1. "Standart yöntemlerle kaplama" derinlik tamponu içeriyor mu?
2. Bu yön Faz 5'in yerini alıyor mu? Alıyorsa K23'ü değiştiren bir karar yazılır.
3. Dışa aktarma aracı başvuru deposunda ayrı bir oturumda mı yazılsın, yoksa bu iş için oraya yazma izni var mı?
4. Eğitim aracı olarak Python ve PyTorch kabul ediliyor mu?

## Kaynaklar

- [NeuralPVS: Learned Estimation of Potentially Visible Sets](https://arxiv.org/html/2509.24677v1) · [proje sayfası](https://windingwind.github.io/neuralpvs) · [kod](https://github.com/windingwind/neuralpvs)
- [Neural Visibility Cache for Real-Time Light Sampling](https://arxiv.org/html/2506.05930v1)
- [Efficient Ray Traversal of Constrained Delaunay Tetrahedralization (Maria, Horna, Aveneau 2017)](https://scitepress.org/Papers/2017/61310/pdf/index.html)
- [Compact Tetrahedralization-based Acceleration Structure for Ray Tracing (Aman, Demirci, Güdükbay)](https://arxiv.org/pdf/2103.02309)
