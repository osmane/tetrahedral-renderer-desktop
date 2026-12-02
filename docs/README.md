# Belge haritası

Masaüstü uygulamasının belgeleri. Her dosya bugünkü hâli anlatır; gerekçe `docs/kararlar/`'da, tarihçe arşivdedir. Belge düzeni ve ilkeleri `CLAUDE.md`'de.

## Çalışırken

| Dosya | İçerik |
|---|---|
| [kurallar.md](kurallar.md) | Bugün geçerli genel kuralların ve Faz 3'ünkülerin tarihçesiz özeti |
| [tet-agi.md](tet-agi.md) | Tet ağı izi (Faz 0–2): durum, sıra, yol haritası, bekleyenler, açık bulgular ve sorular (K61) |
| [kurallar-tet-agi.md](kurallar-tet-agi.md) | Çekirdeğin ve tet ağı izinin kuralları, `kurallar.md`'nin bölüm numaralarıyla (K61, K62) |
| [test-ve-dogrulama.md](test-ve-dogrulama.md) | Komutlar, test seçimi, aynı ağ denetimi (K4, K10) |
| `gorevler/` | Görev başına dosya (liste `GOREVLER.md`'de ve `tet-agi.md`'de) |
| `bulgular/` | Açık bulgu başına dosya (ilk bulguyla açılır) |
| [kararlar/README.md](kararlar/README.md) | Karar başına dosya ve dizini: kısa ad, kaynak, durum |
| [fikirler.md](fikirler.md) | Gelecekte ele alınabilecek, görevi olmayan konular |

## Mimari

| Dosya | İçerik |
|---|---|
| [mimari/README.md](mimari/README.md) | Mimari belgelerin dizini ve türleri |
| [mimari/olcum-tabani.md](mimari/olcum-tabani.md) | Masaüstünün ölçüm tabanı: makine, süreler, bellek ve sığan sahne, beklenenler |
| [mimari/kabuk.md](mimari/kabuk.md) | Kabuk: Rust'ta yerel görüntüleyici (K6), araçlar, çekirdeğe bağlantı, iş parçacıkları, çizim verisi, masaüstünün ölçümleri |
| [mimari/paralellik.md](mimari/paralellik.md) | Çok çekirdek ve GPU |
| [mimari/sahne-hucreleri.md](mimari/sahne-hucreleri.md) | Sahne hücreleri: sahnenin paralel dünyalara bölünmesi, aktarım, zardan geçen görüş (K13) |
| [mimari/hucreli-oturum.md](mimari/hucreli-oturum.md) | Hücreli oturum: sahne hücrelerinin görüntüleyiciye bağlanması, hücre dünyalarının sahibi, Şehir panelinin hücreleri (T1.7), hücre katmanı (T1.12) |
| [mimari/hucre-zamanlama.md](mimari/hucre-zamanlama.md) | Hücrelerin işçi havuzunda zamanlanması, adımdaki poz sayısına göre bölme ve birleştirme (T1.8) |
| [mimari/paneller.md](mimari/paneller.md) | Paneller: düzen, sekmeler, bölüm grupları, sayı alanı, sahnenin üstündeki satır, kalan durum |
| [mimari/hareket-paneli.md](mimari/hareket-paneli.md) | Hareket paneli: kip, kaydırıcılar, oynatma, satırlar, Uyarılar ve bildirimler, hareket dizisi, kesişim yarığı (T0.6) |
| [mimari/girdi-parcalari.md](mimari/girdi-parcalari.md) | Girdi parçaları: glb düğümünün kenarlarından bağlı tet nesnelerine ayrılması, düğümün grup olarak kalması (K102) |
| [mimari/agsiz-sahne.md](mimari/agsiz-sahne.md) | Ağsız sahne: tet ağının düğmeyle kurulması, z-buffer'lı gezer kamera, ağsız sahnede yapay zekâ görüşü (K104) |
| [mimari/glb-ve-nesneler.md](mimari/glb-ve-nesneler.md) | glb okuma ve Nesneler paneli: okuyucu, Sahne panelinin glb yüklemesi, Nesneler paneli (T0.7) |
| [mimari/kurma-denetim-istatistik.md](mimari/kurma-denetim-istatistik.md) | Kurma, Denetim ve İstatistik panelleri: adım adım kurma, denetim düzeyleri, sayılar (T0.8) |
| [mimari/konili-taskin.md](mimari/konili-taskin.md) | Koni taşıyan taşkın: görüşün örtülü adaylarının taşkında elenmesi, gösterim, tamlık, iki tarama, ölçüm (T1.9) |
| [mimari/ortme.md](mimari/ortme.md) | Örtme: görünen yüzeylerin arkasına geçmeyen görüş, aday başına kesin örtü ve iş birimleri, kesin koniler, ölçüm (T1.11) |
| [mimari/kesit-dizini.md](mimari/kesit-dizini.md) | Kesit dizini: kamaların kesit kurulumunun ölçümü, aday üçgenlerin kutu ağacı, budama (T1.10) |
| [mimari/gorus-duzenlemesi.md](mimari/gorus-duzenlemesi.md) | Görüşün düzenlemesi: izin doğrularının yalnız dokunduğu üçgenleri bölmesi ve uyum geçişi (T1.5), kalabalık üçgenin bölgelere bölünmesi (T1.23), doğruların düzlem öbekleri (T1.25b) |
| [mimari/gorus-evreleri.md](mimari/gorus-evreleri.md) | Görüşün evreleri: içi, büyümesi, hızın adayları ve aşamaları (T1.25) |
| [mimari/zarf-compute.md](mimari/zarf-compute.md) | Zarfın çok çekirdeğe alınması: compute shader araştırmasının tespitleri, ölçümleri ve önerileri (K33, B-1) |
| [mimari/zarf-birimi.md](mimari/zarf-birimi.md) | Zarflı bağımlılık birimi: hücrenin bütün bileşen yerine tuttuğu kapanış, örnek uygulama ve ölçümü (T1.16, T1.21) |
| [mimari/zarf-siniri.md](mimari/zarf-siniri.md) | Zarfın sınırı: satır başına iş olmadan aynı kabuk (T1.18a) ve satırsız sınırın tasarımı (T1.18b) |
| [mimari/ag-yazimi.md](mimari/ag-yazimi.md) | Ağ yazımının paralelliği (P3): ölçüm, kâğıt ve hücrelerle karşılaştırma (T1.19) |
| [mimari/zarda-acik-duvar.md](mimari/zarda-acik-duvar.md) | Zardan geçen görüşte açık duvarlar (B-14): ön deney, tasarım ve uygulama (T1.24) |
| [mimari/gezer-kamera.md](mimari/gezer-kamera.md) | Gezer tet ağı kamerası: ağda bulunan serbest göz, klavye ve fareyle gezinme, çarpışma (T1.32) |
| [mimari/buyuk-sehir.md](mimari/buyuk-sehir.md) | Büyük şehrin sınırları: sınırsız kutu sayısı, GPU tamponları, ölçülen sınırlar ve sırası (T1.31) |
| [mimari/yerinde-tasima.md](mimari/yerinde-tasima.md) | Zarflı sahnede yerinde taşıma ve kabuğun parça düzeyinde güncellenmesi: öneri, ön ölçüm, C'nin tasarımı ve ölçümü (T1.26, T1.27; K48) |
| [mimari/yerinde-tasima-tasarim.md](mimari/yerinde-tasima-tasarim.md) | Yerinde taşıma (T1.27): yalnız zarflı kipte kabuk, sınamalar, ek noktaların afin yeri, taşıma işlemi, hücreler, sabit dosyalar, ölçüm |
| [mimari/sehir-zemini.md](mimari/sehir-zemini.md) | Ayrık, zeminli şehir: ayrık şehrin nesneleri ve altlarında değmeyen tek parça zemin, mesafe, zeminin üçgenleri (K55, T1.30) |
| [mimari/zarf-hizi.md](mimari/zarf-hizi.md) | Zarflı örtüşmenin hızı: standart sahne, genel örtüşme sahnesi, ölçüm tabanı, iş yolları ve kabul ilkeleri (K32, K33) |
| [mimari/etiket-kaydi.md](mimari/etiket-kaydi.md) | Tet kamerasının etiket kaydı (T3.1): komut, biçim, A, B ve C'nin girdisi, ölçüm |
| [mimari/akis-ve-pop-in.md](mimari/akis-ve-pop-in.md) | Asset akışı ve pop-in: Faz 3'ün hedefi (K69), z-buffer'ın zorlandığı sahneler, ilk ölçümün önerisi (T3.6) |
| [mimari/hiz-payi.md](mimari/hiz-payi.md) | Kusursuz etiketle hız payı (T3.2a): çizim yollarının GPU süresi ve doğruluğu |
| [mimari/noral-gorunurluk.md](mimari/noral-gorunurluk.md) | Nöral görünürlük (Faz 3): ilk tur uzlaşısı; amaç, veri, çizim yolları, kabul, iş sırası (K58–K60) |
| [mimari/model.md](mimari/model.md) | Görünürlük modeli (T3.4): eğitim verisi, ilk model ve eşiğin seçilişi, GPU'da çıkarım (K71–K80) |
| [mimari/oturumlu-egitim.md](mimari/oturumlu-egitim.md) | Yüz modelinin oturumlu eğitimi (T3.4j): kümeler, hücreler ve tohumlar, pozlar, içbükey cisimler, süre tahmini (K87, K96, K97) |
| [mimari/oturum-zinciri.md](mimari/oturum-zinciri.md) | Oturumlu eğitimin zinciri (T3.4j): oturum başına satır, basamaklar, eşlik, önceki modelle karşılaştırma (K98, K100) |
| [mimari/fp16.md](mimari/fp16.md) | Yüz modelinin FP16 dönüşümü (T3.4k): yalnız ağırlıklar FP16, kalite, bellek ve süre (K94) |
| [mimari/akis-modeli.md](mimari/akis-modeli.md) | Akış modeli (T3.4f): nesne düzeyinde görünürlük, adaylar, etiket ve kayıp, yükleyicinin önceliği (K84); büyük şehrin verisi (K85); çizgi K91 ile kapandı |
| [mimari/model-beklentisi.md](mimari/model-beklentisi.md) | Modelden beklenen ve bugünkü durum: beklenti (K108–K117), elle yazılmış parçalar, büyük sahne ölçümleri, konuşulan adımlar, öğrenilen elemenin (T3.4p) ve sahnesine eğitilen modelin (T3.4q) tanıları, yeni modelin ilk sürümü (T3.4r; K113, K114, K117) |
| [mimari/okuyan-model.md](mimari/okuyan-model.md) | Seçtiğini okuyan model (T3.4r; K113–K122): modelin yüklemede yazdığı sahne notu, sorgunun turları, katman yapısı, istekler, puan, kararların eğitimi, eğitim aracı, sınama, açık noktalar, sıradaki adımlar |
| [mimari/okuyan-model-olcek.md](mimari/okuyan-model-olcek.md) | Okuyan modelin büyük sahneye taşınması (T3.4s–T3.4u; K125–K127, K132–K134): dikkatin biçimi, yükleme ön işlemi, çok düzeyli not ve boyu taşımayan girdiler, temsilci küçük sahneler, sabit havuz, kayıtlı veri, değişen sahne |
| [mimari/okuyan-model-cikarim.md](mimari/okuyan-model-cikarim.md) | Okuyan modelin GPU çıkarımı (T3.4r2; K123): dışa yazım, notun yüklemede yazılması, sorgunun GPU'daki turları, sınırlar, eşlik ve süre; 4.000 ve 6.400 blokta pencerede ölçüm; sorgunun karelere bölünmesi (K124); çok düzeyli modelin çıkarımı ve z-buffer ölçüsü (T3.4t3) |
| [mimari/okuyan-model-olcumleri.md](mimari/okuyan-model-olcumleri.md) | Seçtiğini okuyan modelin ölçümleri (T3.4r; K113–K122): notlu biçimin ön koşuları ve eğitimleri, zor görüşler, büyük sahneler, iş ağırlığı, cevap süresi ve sorgunun işi |
| [mimari/okuyan-model-olcumleri-2.md](mimari/okuyan-model-olcumleri-2.md) | Okuyan modelin ölçümleri, 9.15'ten sonrası (T3.4s): 256 özet, zor görüşlerin kararları, sürdürmenin getirisi |
| [mimari/dikkat-tanisi.md](mimari/dikkat-tanisi.md) | Akış modelinin dikkatinin tanısı ve yerel dikkat (T3.4g; K88) |
| [mimari/yapay-zeka-gorusu.md](mimari/yapay-zeka-gorusu.md) | Yapay zekâ görüşü (T3.4e): modelin görüntüleyicide gezer gözle sınanması, kipler, kesin görüşle fark, canlı ölçü (K81) |

## Depo yerleşimi

| Yer | İçerik |
|---|---|
| `rust/` | Rust çalışma alanı (`Cargo.toml`, release profili) |
| `rust/tetra/` | Çekirdek: bu deponun kodu (K9); kuralları `kurallar-tet-agi.md` "2."dedir (K62) |
| `rust/tetra-viewer/` | Görüntüleyici kasası: çekirdeğe doğrudan bağlıdır (K6); modülleri `mimari/kabuk.md` "8."dedir, aynı ağ denetimi `tests/same_mesh.rs`'tedir |
| `tools/test/fixtures/` | Sabit dosyalar: aynı ağ ve aynı görüş denetiminin kâhini (K10) |
| `tools/test/belgeler.test.mjs` | Belge testi |
