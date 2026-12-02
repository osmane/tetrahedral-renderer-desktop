# Kararlar

Kararların kaydı: her karar bir dosyadır; sıradaki numara `GOREVLER.md`'nin başındadır. Yazılmış bir karar dosyası değiştirilmez, yalnız `Durum:` satırı güncellenir. Bugün geçerli kuralların özeti `docs/kurallar.md`'dedir: önce o okunur, gerekçe için karar dosyasına bakılır.

Bu dizindeki K numaraları bu projenindir. Eski kayıtlarda "kaynak K45" biçiminde anılanlar başka bir projenin kararlarıdır ve tarihçedir (K62).

**Durum değerleri.** Geçerli: hükmü bugün uygulanır. Kısmen: bir kısmı başka bir kararla kalktı, kalanı geçerli. Değişti: yerini anılan karar aldı. Geçersiz: tamamen kalktı. Beklemede: uygulanması başka bir işe bağlı.

**Kaynak.** Kaynak, kullanıcının sözü ve tarihidir. Karar Claude'un varsayılanıysa "Claude varsayılanı" yazılır; kullanıcı değiştirene kadar geçerlidir.

**Yeni karar.** `docs/kararlar/K<n>.md`: önce `# K<n> — <kısa ad>` başlığı, sonra `Kaynak:` ve `Durum:` satırları, ardından (1) bağlam, (2) karar, (3) sonuçlar. Bu dizine bir satır eklenir, değiştirdiği kararların `Durum:` satırı güncellenir ve `docs/kurallar.md` düzeltilir.

| Karar | Kısa ad | Kaynak | Durum |
|---|---|---|---|
| [K1](K1.md) | Masaüstü uygulaması web uygulamasını temel alan ayrı bir uygulamadır | Kullanıcı | Kısmen (K62) |
| [K2](K2.md) | Belge düzeni, çalışma akışı ve adlar kaynak projeden alınır | Claude varsayılanı | Kısmen (K62, K139, K140) |
| [K3](K3.md) | İlk platform Windows x64; ölçümler kaynak projenin ölçüm makinesinde | Claude varsayılanı | Geçerli |
| [K4](K4.md) | Masaüstü, web sürümüyle aynı ağı verir; kâhin kaynak projenin sabit dosyalarıdır | Claude varsayılanı | Kısmen (K10) |
| [K5](K5.md) | Çekirdek, kaynak projeden git alt modülüyle bağlanır | Kullanıcı | Değişti (K9) |
| [K6](K6.md) | Kabuk Rust'ta yerel görüntüleyicidir; çekirdek doğrudan bağlanır | Kullanıcı | Kısmen (K62, K72) |
| [K7](K7.md) | Nihai hedef 25 milyon üçgen ve ötesi; ilk evrelerde sahne 10–20 bin üçgen | Kullanıcı | Kısmen (K32) |
| [K8](K8.md) | Tasarım ölçütü: yerel sistemin olanakları ve en az ara katman | Kullanıcı | Geçerli |
| [K9](K9.md) | Proje bağımsızdır: çekirdek kopyalanır ve burada geliştirilir; alt modül yoktur | Kullanıcı | Kısmen (K62) |
| [K10](K10.md) | Aynı ağ: başlangıçta kaynak projenin sabit dosyaları, sonra bu projenin kâhini | Kullanıcı | Geçerli |
| [K11](K11.md) | Faz 0'da paneller şu sırayla yazılır: Görünüm, Kamera görüşü, Hareket, glb ve Nesneler, Kurma ve öbürleri | Kullanıcı | Kısmen (K13, K16) |
| [K12](K12.md) | Çekirdeğin paniği süreci kapatır; ileti ve son komutlar dosyaya yazılır | Kullanıcı | Geçerli |
| [K13](K13.md) | Çok çekirdek ve sahne hücresi görevleri (T1.1–T1.3) Faz 0'ın kalan panellerinden önce alınır | Kullanıcı | Kısmen (K18) |
| [K14](K14.md) | Görüntüleyicide `unsafe` yalnız görüşün işçi havuzundadır; gerekçesi yorumdadır | Kullanıcı | Geçerli |
| [K15](K15.md) | T1.1'in kama eşiği varsayılan işçi sayısında okunur | Kullanıcı | Geçerli |
| [K16](K16.md) | Görüşün düzenlemesi görevleri (T1.4, T1.5) T1.3'ten önce alınır | Kullanıcı | Geçerli |
| [K17](K17.md) | T1.5 görüşün hücrelerini değiştirir; kâhin görünen parçalardır, `kamera.txt` yenilenir | Kullanıcı | Kısmen (K42) |
| [K18](K18.md) | T0.6 (Hareket panelinin kalanı) T1.3'ten önce alınır | Kullanıcı | Geçerli |
| [K19](K19.md) | Faz 0'ın kalan panelleri sahne hücrelerinin sonraki aşamalarından önce; aşamalar H3, H5, H4 sırasıyla | Kullanıcı | Geçerli |
| [K20](K20.md) | Zardan geçen görüşün kâhini aynı düzlemi adlandıran iki kenar anahtarını eş sayar | Kullanıcı | Geçerli |
| [K21](K21.md) | Çekirdekte yüzeyler `Arc` ile paylaşılır; dünya iş parçacıkları arasında taşınabilir | Kullanıcı | Geçerli |
| [K22](K22.md) | Görüşün örtülü adayları taşkında elenir (T1.9), kamaların kesitleri dizinlenir (T1.10); sıra T1.9a, T1.7b–d, T1.9b–d, T1.10, T1.8 | Kullanıcı | Kısmen (K23, K28) |
| [K23](K23.md) | Koni taşıyan taşkın görüşe alınır (T1.9b–d); T1.9b T1.7c'den önce | Kullanıcı | Geçerli |
| [K24](K24.md) | Çekirdeğin yerel ağ kâhini aynı düzlemi adlandıran iki kenar anahtarını eş sayar (K20'nin genişlemesi) | Kullanıcı | Geçerli |
| [K25](K25.md) | T1.7'nin yakalanan kare ölçütü kameradan bakışın karesiyle okunur | Kullanıcı | Geçerli |
| [K26](K26.md) | T1.7 kapanır; aynı anda çalışan hücrelerin sınırı T1.8'de belirlenir | Kullanıcı | Geçerli |
| [K27](K27.md) | T1.10'a süre eşiği konmaz; kazanç ölçülüp yazılır | Kullanıcı | Geçerli |
| [K28](K28.md) | Görünürlük tespiti görünen yüzeylerin arkasına geçmez; örtme görevi T1.11 | Kullanıcı | Geçerli |
| [K29](K29.md) | Örtü görüşün işçilerinde aday başına iş birimi olarak koşar; işi dışbükey birimlerle azalır | Kullanıcı | Geçerli |
| [K30](K30.md) | Örtünün eleme olan gözlerdeki süresi K28'in sözüyle okunur; T1.11 kapanır | Kullanıcı | Geçerli |
| [K31](K31.md) | T1.8'in dengesiz kare eşiği: bölmeden sonra tek dünyanın en az 2 katı hız | Kullanıcı | Geçerli |
| [K32](K32.md) | Standart sahne gömülü şehirdir; örtüşmede yalnız zarf; iyileştirmeler şehrin dışına genellenir | Kullanıcı | Geçerli |
| [K33](K33.md) | Zarflı örtüşmenin hızı: hücrelere zarf, büyük bileşenin bölünmesi, kabukların iş parçacıkları (T1.13–T1.19) | Kullanıcı | Geçerli |
| [K34](K34.md) | T1.15'in hız eşiği: tek kutunun oynatması 4 hücrede tek dünyanın en az %75'i | Kullanıcı | Geçerli |
| [K35](K35.md) | Denge bölmeyi yalnız sıcak hücrenin yükünü azaltınca yapar (T1.20) | Kullanıcı | Geçerli |
| [K36](K36.md) | Zarflı hız görevlerinde yalnız kabulün gerektirdiği deney ve ölçüm; hedef hücrelerde hareket eden gövdeler | Kullanıcı | Geçerli |
| [K37](K37.md) | T1.20 genel sahnedeki ölçümüyle kapanır; kalan fark T1.21'indir | Kullanıcı | Geçerli |
| [K38](K38.md) | Zarflı kipte hücre kendi bölgesini ve kapanışını tutar; hücre dünyasında yerel kimlik genel kimliktir (T1.21) | Kullanıcı | Geçerli |
| [K39](K39.md) | Satırsız sınır ertelenir; T1.18 (a) ve (b) ile kapanır, sıradaki T1.19 | Kullanıcı | Geçerli |
| [K40](K40.md) | Ağ yazımının paralelliği (P3) uygulanır: T1.22 | Kullanıcı | Kısmen (K41) |
| [K41](K41.md) | T1.22 (a) ve (b) ile kapanır; paralel yol kapalı kalır | Kullanıcı | Geçerli |
| [K42](K42.md) | T1.23 görüşün hücrelerini değiştirir: kalabalık üçgen bölgelere bölünür | Kullanıcı | Geçerli |
| [K43](K43.md) | Zardan geçen görüş açık nesneleri taşır: T1.24, önce tasarım | Kullanıcı | Kısmen (K44) |
| [K44](K44.md) | Tet kamera görüşünün kalan hızı (T1.25) sıradaki görevdir; T1.24 ondan sonra | Kullanıcı | Kısmen (K45) |
| [K45](K45.md) | T1.25 dört aşamayla sürer (b–e); eşik 50 ms ve 800 kutuda en çok 5 kat | Kullanıcı | Kısmen (K46) |
| [K46](K46.md) | T1.25 f aşamasıyla sürer (halkanın içi, bağ ve silüetler işçilerde, gerekirse yapraklar); eşik 50 ms kalır | Kullanıcı | Kısmen (K47) |
| [K47](K47.md) | T1.25 eşik tutmadı kaydıyla kapanır; kamaların hızı ayrı araştırma; sıradaki T1.24 | Kullanıcı | Kısmen (K48) |
| [K48](K48.md) | Zarflı adımın iki önerisi görevdir: T1.26 (C'nin süre ölçümü) sıradaki, T1.27 (yerinde taşıma) T1.24'ten sonra; T1.27'nin kabulü | Kullanıcı | Geçerli |
| [K49](K49.md) | C'nin uygulaması (T1.26b) açılır, T1.24'ten sonra gelir; eşik üst sınırın yarısıdır | Kullanıcı | Kısmen (K50) |
| [K50](K50.md) | B-15'in düzeltmesi T1.28'dir ve T1.26b'den önce gelir; T1.26b ile T1.27'nin metinleri tamamlanır | Kullanıcı | Kısmen (K51) |
| [K51](K51.md) | T1.28 ertelenir; yazılan düzeltme geri alınır, oturum durur | Kullanıcı | Geçerli |
| [K52](K52.md) | Kabuğun parça düzeyinde güncellenmesinin tasarımı kabul edildi; uygulama T1.26b2a–d ile | Kullanıcı | Geçerli |
| [K53](K53.md) | İlk basamak tutmazsa yakındaki kısmen çıkmış kabuklar bütün çıkar ve basamak yeniden denenir (T1.26b2e) | Kullanıcı | Geçerli |
| [K54](K54.md) | B-11'in düzeltmesi T1.29'dur: pencere şehri yarığı nesnelerden önce vererek yükler | Kullanıcı | Geçerli |
| [K55](K55.md) | Ayrık, zeminli şehir: ayrık şehrin nesneleri, 0,01 altında iki üçgenli tek parça zemin | Kullanıcı | Geçerli |
| [K56](K56.md) | Şehrin kutu sayısının sınırı kalkar; büyük şehrin sınırları ölçülür ve pencerede görünür | Kullanıcı | Geçerli |
| [K57](K57.md) | Gezer tet ağı kamerası: göz ağda bulunan bir noktadır, ağa yazılmaz; klavye ve fareyle sürülür | Kullanıcı | Geçerli |
| [K58](K58.md) | Faz 3 nöral görünürlüktür: görünür geometriyi model verir, tet kamerası eğitim verisi ve kâhindir; Faz 3 sıradaki iştir | Kullanıcı | Geçerli |
| [K59](K59.md) | Nöral görünürlüğün kabulü: önce hız; başlangıç doğruluğu %90, eşikler basamakla yükselir | Kullanıcı | Kısmen (K70, K73) |
| [K60](K60.md) | Nöral görünürlüğün sahneleri: 100 bloklu ayrık zeminli şehirle başlar; K7'nin sınırı sürer, büyütme sorulur | Kullanıcı | Kısmen (K71) |
| [K61](K61.md) | Belgeler iki izdedir: genel ve Faz 3 oturum başında, tet ağı izi (Faz 0–2) kendi dosyalarında | Kullanıcı | Geçerli |
| [K62](K62.md) | Belgeler web uygulamasını anmaz; çekirdeğin kuralları bu depodadır | Kullanıcı | Geçerli |
| [K63](K63.md) | Faz 3'ün sahnesi: Şehir "ayrık, zeminli", Kesişim yarığı "zarf, w = 0,01" | Kullanıcı | Geçerli |
| [K64](K64.md) | Belgeler dışlanan projeyi ve tartışma notlarını anmaz; Faz 3'ün esası mimari belgedir | Kullanıcı | Geçerli |
| [K65](K65.md) | Tek seferlik istisna: dışlanan projenin adı ve notların eski yolları K58, K59, K64 ve iki arşiv kaydından silindi | Kullanıcı | Geçerli |
| [K66](K66.md) | Eğitim ilerledikçe gizli bölgelerin eğitim verisindeki payı azalır; ne kadar, süreçte ölçümle karar verilir | Kullanıcı | Değişti (K67) |
| [K67](K67.md) | Eğitim verisi sahne ve görünen alanlardır; görünmeyen alanların verisi eğitime girmez | Kullanıcı | Geçerli |
| [K68](K68.md) | Hız payı 20 bin üçgenin üstünde de ölçülür; eğitim verisi hücre içermez, hareketli sahnenin verisi kalır | Kullanıcı | Geçerli |
| [K69](K69.md) | Faz 3'ün hedefi: z-buffer'ın zorlandığı sahnelerde, asset akışında ve pop-in'de üstünlük | Kullanıcı | Kısmen (K91) |
| [K70](K70.md) | Akış payının ölçümü: benzetim, alana orantılı asset, Z1–Z3; akış kapısı; T3.2b T3.6'dan sonra | Kullanıcı | Kısmen (K91) |
| [K71](K71.md) | Model: tet kamerasının kesin geometrisiyle eğitilir, görünen yüzeyleri çizime hazır verir, etkileşimli kamerada ve genel sahnelerde çalışır | Kullanıcı | Geçerli |
| [K72](K72.md) | K6'nın geometri kuralı tet ağı ve tet kamerası içindir; nöral görünürlüğün modeli GPU'da koşar | Kullanıcı | Geçerli |
| [K73](K73.md) | Modelin doğruluğu geometriyle ölçülür; model piksel değil görünen yüzeyleri döndürür | Kullanıcı | Geçerli |
| [K74](K74.md) | Eğitim verisinin miktarı, modelin yetersizliği ölçülmeden artırılmaz | Kullanıcı | Kısmen (K85, K87, K91) |
| [K75](K75.md) | T3.4'ün araçları ve başlangıç verisi: PyTorch 2.0.1 ile eğitim, elle WGSL çıkarım; şehir ve karışık cisimler; tür başına 8 + 2 sahne | Kullanıcı | Kısmen (K77, K85, K87, K91) |
| [K76](K76.md) | Karışık cisimlerin genellemesi için önce model: çift yanlılığı; veri aynı kalır | Kullanıcı | Geçerli |
| [K77](K77.md) | Karışık cisimlerin eğitim sahneleri 8'den 32'ye çıkar | Claude, kullanıcının yetkisiyle | Geçerli |
| [K78](K78.md) | Eşik, eğitim sahnelerinin kat dışı puanlarında seçilir | Claude, kullanıcının yetkisiyle | Kısmen (K79, K87, K91) |
| [K79](K79.md) | Eşik, testin boyundaki sahne gruplarının %95'inde basamağı tutar | Claude, kullanıcının yetkisiyle | Geçerli |
| [K80](K80.md) | Adaylar iki yüzlüdür: göze dönüklük süzgeçten çıkar, öznitelikte kalır | Claude, kullanıcının yetkisiyle | Kısmen (K96) |
| [K81](K81.md) | Model görüntüleyicide "Yapay zekâ görüşü" panelinde, tet kamerasıyla sınanır; T3.4e T3.4d'den önce | Kullanıcı | Kısmen (K104) |
| [K82](K82.md) | Akış kapısı beklenen alan politikasının üstüne kurulur; şehirde temel model | Kullanıcı | Kısmen (K84, K91) |
| [K83](K83.md) | Akış kapısı tutmayınca en iyi biçimle 25.600 blok ve yol tahmini ölçülür; kabul sonra konuşulur | Kullanıcı | Geçersiz (K84, K91) |
| [K84](K84.md) | T3.4d kapı tutmadı kaydıyla kapanır; akış kapısı için nesne düzeyinde bir akış modeli eğitilir (T3.4f) | Kullanıcı | Kısmen (K90, K91) |
| [K85](K85.md) | Akış modelinin eğitimine derin örtülü büyük şehir girer (1.600 blok, sokak düzeyinde pozlar) | Kullanıcı | Kısmen (K87, K91) |
| [K86](K86.md) | Akış modelinin eğitim sahneleri büyütülmez; büyük sahneler yalnız puanlar, poz iki adımda artar, iyileşme yoksa altyapı yanlıştır | Kullanıcı | Değişti (K87) |
| [K87](K87.md) | Akış modeli oturumdan oturuma silinmeden eğitilir; her oturumda yeni şehirler ve pozlar (100, 300, 500, 1.600 blok ve karışık cisimler) | Kullanıcı | Kısmen (K88, K91, K96, K98) |
| [K88](K88.md) | Akış modelinin dikkati ekranda üstüne binen adaylarla sınırlanır | Kullanıcı | Kısmen (K91, K93, K110) |
| [K89](K89.md) | T3.4g5'in süre koşulu; üçüncü basamak karışıkta tutmayınca kayıtla kapanır | Kullanıcı | Geçerli |
| [K90](K90.md) | Yerel dikkat yüz modeline de uygulanır; pencere akış modelini de gösterir | Kullanıcı | Kısmen (K91, K110) |
| [K91](K91.md) | Tek model yüz modelidir: geometriyle eğitilir, kabulü doğruluktur; akış modeli ve akış kapısı kalkar, K87'nin düzeni yüz modelinindir | Kullanıcı | Geçerli |
| [K92](K92.md) | T3.4h'nin süre koşulu ve eğitimi; oturumun kararları Claude'un önerisiyle | Kullanıcı | Geçerli |
| [K93](K93.md) | Yerel dikkatin komşuluğu kutuların bir paydan çok örtüşmesidir | Claude, kullanıcının yetkisiyle | Geçerli |
| [K94](K94.md) | FP16'nın iki yolu modellerle değerlendirilir (T3.4k) | Kullanıcı | Kısmen (K96, K118) |
| [K95](K95.md) | T3.4h, iki yüzlü modelin eşliği bir yüzle tutmadığı kaydıyla kapanır; giderilmesi T3.4j'dedir | Kullanıcı | Kısmen (K96) |
| [K96](K96.md) | T3.4j T3.4k'dan önce gelir; oturumlu eğitimde zor örnekler önceliklidir, eklemeler eğitimi en çok %10 uzatır, iyileşme hücrelerin en kötü %5'iyle ölçülür | Kullanıcı | Kısmen (K97, K98, K99) |
| [K97](K97.md) | T3.4j'de süre bütçesinin aşımı eğitimi durdurmaz, uyarıdır; süre önceden tahmin edilir, hazırlık tahmine göre yapılır | Kullanıcı | Geçerli |
| [K98](K98.md) | Oturumlu eğitimde iki model aynı uzunlukta listeyle karşılaştırılır | Kullanıcı | Geçerli |
| [K99](K99.md) | Oturumlu eğitimin pozları bağımsızdır; kısa poz dizileri kalkar | Kullanıcı | Geçerli |
| [K100](K100.md) | İlk oturum belirgin iyileşme sayılır; K98'in kuralı değişmez | Kullanıcı | Geçerli |
| [K101](K101.md) | Kişinin penceresi Kesişim yarığını zarfla (w = 0,1) açar | Kullanıcı | Geçerli |
| [K102](K102.md) | glb düğümü kenarlarından bağlı parçalara ayrılır; her parça bir nesne, düğüm bir gruptur | Kullanıcı | Geçerli |
| [K103](K103.md) | glb yüklemesi önce sayıları gösterir, büyük dosyayı onayla yükler; zarf parçalardan genişse uyarır | Kullanıcı | Kısmen (K104) |
| [K104](K104.md) | Pencerede yeni sahne ağsız açılır, tet ağı düğmeyle kurulur; ağsız sahne serbest ve z-buffer'lı gezer kamerayla izlenir | Kullanıcı | Kısmen (K137) |
| [K105](K105.md) | `yuz-o3`'ün eşliği eşiğe 6·10⁻⁷ yakın bir yüzle tutmaz; kayıtla kalır, ölçüt gevşetilmez; en iyi oturum modeli `yuz-o2` | Claude, kullanıcının yetkisiyle | Geçerli |
| [K106](K106.md) | Oturumlu eğitimin zinciri K87 ile kapanır; yeni altyapıdan önce kapasite tanısı (T3.4l) | Claude, kullanıcının yetkisiyle | Uygulandı (T3.4l) |
| [K107](K107.md) | Kapasite sınır değil; yeni altyapıdan önce karışık sahnelerin çeşitlilik tanısı (T3.4m) | Claude, kullanıcının yetkisiyle | Uygulandı (T3.4m) |
| [K108](K108.md) | Modelin avantajı çok nesneli sahnede asset akışına karşı aranır; tet kamerası yalnız eğitim verisinin kaynağıdır; beklentinin deneyi ertelenir | Kullanıcı | Kısmen (K110) |
| [K109](K109.md) | Model akış benzetiminde ölçülmez; beklenti: o anki kamera verilir, görünen geometri alınır, cihaz onu boyar; ön hazırlık yok | Kullanıcı | Geçerli |
| [K110](K110.md) | Süzmeyi ve zaman kazandırdığı düşünülen ön hazırlığı model kendisi öğrenir; elle yazılmış dört parça kalıcı kabul değildir; sıradaki iş sorgu süresidir | Kullanıcı | Kısmen (K132) |
| [K111](K111.md) | Sahnesine eğitilen model küçük bir sahnede bir kez ölçülür (T3.4q); yeni altyapının seçimi tanıdan sonra | Kullanıcı | Uygulandı (T3.4q) |
| [K112](K112.md) | Yeni modelde elle yazılmış ön süzgeç kodu yoktur; ilk sürümü küçük sahnelerle eğitilir | Kullanıcı | Kısmen (K122) |
| [K113](K113.md) | Yeni model sahne verisi üzerinde ne yapacağına kendisi karar verir; elle yazılmış parça yoktur; puana yaptığı iş de girer | Kullanıcı | Kısmen (K114, K115, K132) |
| [K114](K114.md) | Yeni modelin girdisi yalnız kameradır; model sahne verisinin okuyacağı kısmını kendisi seçer; sahnenin tamamı hiçbir adımda modelden geçmez | Kullanıcı | Kısmen (K117, K132) |
| [K115](K115.md) | Yeni model bugünkü modellerle karşılaştırılmaz | Kullanıcı | Geçerli |
| [K116](K116.md) | Yeni model sahnenin cisim dizinine sıra numarasıyla uzanır; kararlarını ölçümde de çeker | Kullanıcı | Değişti (K117, K121) |
| [K117](K117.md) | Cisim numarasıyla istek kalkar; model sahneyi yüklemede bir kez okuyup kendi notunu yazar; girişe sahnenin sabit boylu bilgisi eklenir | Kullanıcı | Kısmen (K132) |
| [K118](K118.md) | FP16'ya geçiş yeni model olgunlaşınca yapılır; T3.4k'nın kalanı bekler | Kullanıcı | Geçerli |
| [K119](K119.md) | Yeni modelin eğitiminde görüşlerin %60'ı zor görüşlerdir: görüş düzeyinde, yeni sahnelerden, veri fazla artmadan; bitirme düzeltmesiyle aynı eğitimde | Kullanıcı | Kısmen (K127) |
| [K120](K120.md) | Yeni modelin iki mimari adımı kabul edildi: görme için ayrı katmanlar ve iki düzeyli not | Kullanıcı | Kısmen (K132) |
| [K121](K121.md) | Yeni modelin ölçümünde karar en olası olandır; eğitimde çekilir | Kullanıcı | Geçerli |
| [K122](K122.md) | Yeni model büyük sahnelerde de sınanır ve eğitilir: büyük şehirlerin ve çok üçgenli karışık sahnenin zor görüşleri sahne başına en çok 50, küçük şehir eğitimden çıkar; cevap süresi doğruluk kadar önemlidir | Kullanıcı | Geçerli |
| [K123](K123.md) | Görüntüleyici okuyan modeli kullanır; eski modeller kullanılmaz | Kullanıcı | Geçerli |
| [K124](K124.md) | Model görüşünde pencere uzun sorguyu beklemez: sorgu karelere bölünür, son biten liste çizilir (deneme) | Kullanıcı | Geçerli |
| [K125](K125.md) | Yeni modelin sıradaki işleri: dikkatin biçimi, çok düzeyli not, sonra büyük sahneye benzeyen küçük sahnelerle eğitim | Kullanıcı | Kısmen (K132) |
| [K126](K126.md) | Eğitimde "daha büyük şehir" blok sayısıyla değil geniş zeminle yapılır; büyük şehirlerin yeni tet ağı pozları hazırlanmaz | Kullanıcı | Kısmen (K134) |
| [K127](K127.md) | Eğitimlerde poz sayısı artmaz: öğrenilen pozlar yeni zor pozlarla değiştirilir | Kullanıcı | Geçerli |
| [K128](K128.md) | Dikkatin yeni biçimiyle (64 özet, kamera satırı) eğitime aynı modelden devam edilir | Kullanıcı | Geçerli |
| [K129](K129.md) | Özet biçiminin eğitimi bir kez daha sürer; 100 bloklu şehir T3.4s'in durma koşuluna girmez | Kullanıcı | Geçerli |
| [K130](K130.md) | T3.4s'in açığına şehre özgü çare aranmaz: sorun genelleştirilir, model tanılanır | Kullanıcı | Geçerli |
| [K131](K131.md) | Okuyan modelin puanında görünen yüzün kaybı görüşün görünen ağırlığına bölünerek eğitilir (deneme) | Kullanıcı | Geçerli |
| [K132](K132.md) | T3.4s kapanır; çok düzeyli not boyu taşımayan girdilerle eğitilir; koordinatlar göze göre; yüklemede bir kez çalışan O(n) ön işlem kabul | Kullanıcı | Geçerli |
| [K133](K133.md) | Tet ağının kurulamadığı boyda doğruluk z-buffer'ın kimlik görüntüsüyle ölçülür; T3.5 nesne eklemeyi ve silmeyi de kapsar | Kullanıcı | Kısmen (K135) |
| [K134](K134.md) | Göze göre koordinat kameranın eksenlerine çevrilir; büyük sahnenin sorunları temsilci küçük sahnelerle eğitime girer; nihai tasarım belgelenir | Kullanıcı | Geçerli |
| [K135](K135.md) | Z-buffer'ın kimlik görüntüsüyle doğrulamanın sınırı 250 bin üçgendir | Kullanıcı | Geçerli |
| [K136](K136.md) | Arayüzün varsayılan dili İngilizcedir; sağ panelden Türkçeye geçilir; belgeler şimdilik Türkçe | Kullanıcı | Geçerli |
| [K137](K137.md) | Kişinin penceresi zeminli 200 kutuluk şehirle, ağı kurulu, yalnız kamera görünürlüğüyle ve tet kamerasından bakarak açılır | Kullanıcı | Kısmen (K138) |
| [K138](K138.md) | Kişinin penceresi köşe gözü 7'den merkeze bakarak açılır | Kullanıcı | Uygulandı |
| [K139](K139.md) | Depo GitHub'da yayınlanır: kökte İngilizce README, ticari olmayan kullanım lisansı, modeller depoda yok | Kullanıcı | Geçerli |
| [K140](K140.md) | GitHub'daki geçmiş bugünkü hâlin tek commit'iyle başlar; eski geçmiş yereldir, e-posta GitHub'ın noreply adresidir | Kullanıcı | Geçerli |
| [K141](K141.md) | README projenin tarihçesini anar: 2000'lerin fikirleri, 2008'in Visual Basic uygulaması ve ata proje | Kullanıcı | Geçerli |
