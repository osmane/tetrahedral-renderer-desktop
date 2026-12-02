# Yapay zekâ görüşü (T3.4e)

Tür S (T3.4e; K81). Görünürlük modelinin görüntüleyicide sınanmasını anlatır: modelin çalışırken yüklenmesi, gezer gözle sorgusu, görüntü kipleri, kesin görüşle fark, canlı ölçü ve karışık cisimler sahnesi. Model ve çıkarımı `model.md`'de, gezer göz `gezer-kamera.md`'de, görevin sonucu `arsiv/gorevler/T3.4e.md`'dedir. Sınaması ve ölçümü "9."dadır. Kod `rust/tetra-viewer/src/ai.rs` (panel, kurallar), `gpu.rs` ve `shaders/scene.wgsl` (çizim, sorgu), `infer.rs` (eşzamansız okuma, ölçü), `dataset.rs` ve `labels.rs` (kesin görüşün yüzleri), `app.rs` (kamera, ölçünün alınışı).

## 1. Dayanak

- **T3.4c2'nin katmanı** (`model.md` "3.1"). Sahnenin yüzleri çekirdek iş parçacığından kaydın sırasıyla gelir (`infer::scene_faces_of`). Sorgu karenin kodlayıcısındadır. Listenin maskesi GPU'da yazılır, katman yüzlerin üçgenlerini maskeyle süzerek çizer; CPU'ya bir şey okunmaz. Standart boyda sorgu ~0,5 ms'dir.
- **Kesin görüş** tet kamerasınındır. Görünen parçalar (`VisiblePart`) kaynak üçgenlerine, onlar da yüzlerine bağlıdır (`etiket-kaydi.md`). Gezerken görüş girdinin en çok 43 ms gerisindedir (`gezer-kamera.md` "6.").
- **Eğitimin dağılımı** (`model.md` "1.").
  - Göz sahnenin büyütülmüş kutusunda ve cisimlerin dışındadır.
  - Açı 60°, en-boy 16:9'dur.
  - Sahneler: şehir (ayrık, zeminli, 100 kutu) ve karışık cisimler (32 cisim); zarf w = 0,01.
  - Tohumlar: eğitim şehirde 1–8, karışıkta 1–32; test ikisinde de 1001 ve 1002 (`dataset::Plan`).
- **Modeller** (`visibility.py --export`). İki yüzlü model (K80) küçük sahnede T3.4b'nin kabulünü verir. Temel model büyük şehirde ilk basamağı korur (`model.md` "3.2"). İkisi de sınanır.

## 2. Panel (T3.4e1)

"Yapay zekâ görüşü" paneli Kamera görüşü panelinin altındadır. Model yokken yalnız yükleme satırını gösterir.

- **Model.**
  - Açılır liste `models/` klasörünün yüz modellerini ada göre gösterir: `weights.npy`'si olan ve `candidates.txt`'si `objects` olmayan alt klasörler (yoksa ya da `front`, `two-sided` ise). Akışın nesne modelleri (T3.4f) listede yoktur, pencere onları çizmez (K84, K91); yol alanından verilirse yükleme reddedilir. Liste açılınca klasör yeniden okunur. Yüklü model klasördense listede o seçilidir, hangi yoldan verildiyse; seçilip yüklenemeyen model seçili görünmez.
  - Klasör, glb örnek klasörü gibi, çalışma klasöründen ve yürütülebilir dosyanınkinden yukarı aranır (`ai::ModelFolder`).
  - Altında yol alanı ve "Yükle" vardır. `models/` git'in dışındadır (`.gitignore`); bugün yüz modelleri `iki-yuzlu-32` ve `temel-32`, akış modelleri `nesne-32` ve `nesne-buyuk-32` oradadır. `--model <dizin>` açılışta aynı yüklemeyi yapar; betikte yüklenemezse betik durur.
- **Yükleme** ana iş parçacığındadır.
  - Ağırlıklar okunur (`infer::Weights::load`), çıkarım pencerenin aygıtında kurulur (`Gpu::set_model`), sahnenin yüzleri yüklenir.
  - Yeni model öncekinin yerini alır; sahne yeniden kurulmaz: GPU çekirdeğin son verdiği yüzleri tutar, yeni model onları alır.
  - Okuma hatası satıra ve uyarılara yazılır; önceki model kalır.
- **Kip** seçimi: kapalı, model görüşü, kesin görüş, fark ("4."). `--ai-view off|model|exact|diff` açılışta kipi seçer, `--ai-threshold <t>` eşiği.
  - Kip açıkken sahnede küpün kenarları ve kipin yüzleri çizilir, Görünüm panelinin katmanları çizilmez. Katmanların seçimleri değişmez; kip kapanınca katmanlar eskisi gibi döner.
  - Kip açıkken çekirdek iş parçacığı sahnenin yüzlerini de doldurur (`Fill::model`); kapalıyken doldurmaz.
  - Görünüm'deki "Modelin listesi" katmanı model görüşü kipine taşındı. T3.4c2'nin ölçüm betiği (`--shot … --time-frames`) bu kipi ölçer.
- **Eşik.**
  - Üç basamağın düğmesi `thresholds.txt`'nin eşiklerini seçer; iki yüzlü modelde 0,395 / 0,124 / 0,0046, varsayılan ilk basamaktır.
  - Serbest bir kaydırıcı da vardır (logaritmik); kaydırılınca basamak seçimi bırakılır. Ondalık sayısı verilmez: egui'de ondalık sayısı değeri yuvarlar, basamağın eşiğini değiştirirdi.
  - Yeni model seçili basamağı varsa onun eşiğini alır; yoksa kaydırıcı eşiği tutar. İlk model ilk basamaktadır.
  - Eşik bütün kipleri birlikte değiştirir.
- **Sorguyu bekle** (K124; varsayılan kapalı) ve yanında kare bütçesi (ms, başlangıç 8). Kapalıyken model görüşünün uzun sorgusu karelere bölünür ve son biten liste çizilir ("3."); açıkken her kare kendi sorgusunu bekler. `--ai-budget <ms>` bütçeyi verir, `--ai-wait` seçeneği açar; betik, bütçe verilmedikçe bekler.
- **Satır** beş satırlık sabit alandadır. Şunları yazar:
  - reddedilen son yükleme ve nedeni (kırmızı);
  - modelin adı, aday süzgeci (önde ya da iki yüzlü) ve eşik, basamağıyla;
  - eğitimin dışında kalan seçimler ("3."); e3'ten sonra sahnenin eğitimdeki yeri ("7.");
  - son sorgunun aday sayısı, liste boyu ve GPU süresi. Sayı, liste maskesi ve zaman damgaları geçişten sonra kopyalanıp `map_async`'le okunur (`infer::Peek`); kare beklemez, kart zaman damgası vermiyorsa süre yazılmaz. Karelere bölünen sorguda cevabın kaç karede ve kaç ms'de geldiği de yazılır (K124);
  - kesin görüş ve fark kiplerinde sürekli yenileme kapalıysa bunu;
  - son kesin görüşün ölçüsü ve oturumun toplamı ("6.").
- **Hücreli şehirde** kip kullanılamaz (model tek dünyalıdır): kip, eşik ve çerçeve denetimleri kapalıdır; satır, kip ne olursa olsun, nedenini ve Şehir panelinde hücreyi 1 (tek dünya) seçip şehrin yeniden kurulmasını yazar.

## 3. Kamera (T3.4e1)

- **Sorgunun kamerası** ağlı sahnede her zaman tet kamerasıdır; ağsız sahnede z-buffer'lı gezer kameradır (T1.38; `agsiz-sahne.md` "7.").
  - Kameradan bakarken pencerenin kamerasıdır. Gezerken bu, çekirdeğin bildirdiği göz, bekleyen yer değiştirme ve panelin bakışıdır (`gezer-kamera.md` "4."). Model görüşü girdiyi her karede izler.
  - Serbest kamerayla bakarken sorgu sahnede çizilen frustumun kamerasıyla yapılır, pencere yörüngeden bakar ("5.").
- **Denetimler** gezer gözünkilerdir: W, S, A, D, E, Q, fare, tekerlek ve Shift. Kamera görüşü bölümünün seçimleri (göz türü, Görüşü bekle, Duvardan geç, Görünürlüğü sürekli yenile) o bölümündür; yapay zekâ paneli onları değiştirmez.
- **Eğitimin dışı** (`ai::outside_training`). Aşağıdaki durumlarda satır uyarır:
  - gezerken "Duvardan geç" açık: eğitimde göz cismin içine girmez (`labels::inside_an_object`);
  - sorgunun kamerasının açısı 60° değil;
  - en-boyu 16:9'dan 0,005'ten çok ayrılıyor (panelin 1,78'i 16:9'dur);
  - Kesişim yarığı (kendi bölümünde) zarf w = 0,01 değil.
- **Eğitimin çerçevesi** (seçenek, varsayılan açık; `--no-training-frame` açılışta kapatır).
  - Kip açıkken kameradan bakılınca 16:9'luk en büyük kutu çizilir (`ai::training_box`): sahne geçişi kutuya sınırlanır, kalan panellerin altında karartılır.
  - "Çerçeve panellerin arasında" (varsayılan açık; `Panels::scene_rect`): kutu açık panellerin örtmediği alanın ortasına sığar, paneller gizlenince pencereye yayılır. Paneller 160 pikselden azını bırakıyorsa ya da seçenek kapalıysa kutu pencerenin ortasındadır ve açık paneller yanlarını örter. Tet kamerasının en-boyu kutununkidir (`labels::ASPECT`); kesin görüş de o frustumla alınır.
  - Dış bakışta kutu yoktur: pencere yörüngeden bakar.
  - Seçenek kapalıyken en-boy pencereninkidir.
- **Sorgu yinelenmez.** Kamera ve eşik son sorgununkiyle aynıysa sorgu koşmaz; yeni model ya da yeni sahne (çekirdeğin doldurduğu yüzler) yeniden sorar. Liste belirlenimcidir, aynı kalır (`model.md` "3."). Büyük şehirde sorgu 8–52 ms'dir ("3.2"); hareket ederken kare bu süreyi taşır, satır onu yazar.
- **Uzun sorgu karelere bölünür** (T3.4r5; K124; `okuyan-model-cikarim.md` "7."). Model görüşü kipinde, "Sorguyu bekle" kapalıyken: kare sorgudan bütçesine sığanı alır, pencere son biten listeyi çizer; liste kameranın gerisinden gelir (4.000 blokta alçak uçuşta 0,24–0,48 s). Sorgu başladığı kamerayla biter; kısa sorgu bölünmez. Kesin görüş ve fark kipleri bekler: listeleri kesin görüşün kamerasınındır.
- **Bekleyen karede, büyük sahnede kare sorgusunu bekler** (T3.4o; `gpu::WAITED_FACES`). 20.000'den çok yüzlü sahnede, sorgu taşıyan karenin ardından gelen kare yüzeyden doku istemeden önce sorgunun bitmesini bekler. wgpu o dokuyu en çok 1 s bekler ve Windows'ta Vulkan yolunda zaman aşımı aygıtı kayıp sayar (B-20); çok adaylı sorgu daha uzun sürer (örnek ağaç uzaktan: 1,2 s). Daha küçük sahnede beklenmez: bekleme kareyi ~0,3 ms uzatır.
- **Kayıp aygıt.** GPU aygıtı kaybolursa pencere nedenini panik kaydına yazıp kapanır (K12).

## 4. Kipler

- **Model görüşü** (e1). Listedeki yüzlerin üçgenleri opak ve derinlik testiyle, T3.4c2'nin çizimiyle (yüz başına ton) çizilir (`vs_model`). Önündeki yüz listede değilse ya arkası görünür ya da delik kalır.
- **Kesin görüş** (e2). Son kesin görüşün görünen yüzleri aynı biçimde çizilir. İki kip arasında geçince model ile kesin görüş aynı çizimle karşılaştırılır. Görünüm'ün "Kamera görünürlüğü" katmanı ise parçaları kendi renkleriyle çizer.
- **Çizim.** Bir boru hattı üç kipi de çizer: gölgelendirici yüzün liste ve görünen maskelerine ve kipin uniform'una bakar (`AiShows`: liste, görünen, ikisi).
- **Fark** (e2).
  - Listedeki yüzlerle kesin görünen yüzlerin birleşimi derinlik testiyle çizilir. Her pikselin en öndeki yüzü görünen bir yüzdür; görüntü kesin görüşünkidir, GPU kâhininin piksel farkları kadar (`kabuk.md` "10.6").
  - Renkler: görünür ve listede olan yüz yüzün tonunda, görünür ama listede olmayan (kaçan) yüz kırmızı. Kırmızının izdüşen alanı K73'ün yüz düzeyinde kaçırdığı alandır.
  - Listede olup görünmeyen (fazla) yüzler önden görülmez; dış bakışta sarıdır ("5.").
- **Aynı poz** (e2). Kesin görüş gezerken geride kalır. Kesin görüş ve fark kiplerinde sorgu son kesin görüşün kamerasıyladır (en-boyu dahil, olduğu gibi) ve pencere o kameradan bakar; bu "Görüşü bekle"nin davranışıdır, seçimi değişmez. Model görüşü kipi her kareyi izler. Sürekli yenileme kapalıysa kesin görüş istenince alınır; satır bunu söyler. Kip açılınca çekirdek iş parçacığı bir görüş alır: yüzleri o görüşle gelir.
- **Yüz maskesi** (e2). Kesin görüşün görünen yüzleri sahnenin yüz sırasıyla (`infer::scene_faces_of`) görüşün çizimiyle gelir (`ViewDraw::faces`) ve GPU'ya maske olarak yüklenir (`Gpu::set_seen_faces`). Çizim modelin maskesiyle birlikte iki maskeyle süzer; CPU'ya bir şey okunmaz.

## 5. Dış bakış

- Serbest kamerayla bakarken tet kamerasının frustumu, gözü ve kipin yüzleri yörüngeden görünür. Frustum ve göz son görüşün çiziminden gelir; Görünüm'ün "Kamera görünürlüğü" katmanı çizilmez.
- Fark kipinde renkler şöyledir: görünür ve listede sahnenin renginde, kaçan kırmızı, fazla sarı. Listenin kesinliği yalnız burada gözle görülür.
- Sahnenin kalan yüzleri bağlam için soluk çizilir (e1): gri, %16 opak, derinlik yazmadan, listedekilerden sonra (`vs_model_rest`). Listedekilerin arkasında kalanlar görünmez.

## 6. Ölçü (T3.4e2)

- **Satır.** Ölçü kesin görüş başına alınır ve satıra şunlar yazılır:
  - aday sayısı ve liste boyu (sorgunun satırında);
  - görünen yüzler ve listedekileri;
  - kesinlik: listedeki yüzlerin görünenleri / liste (boş listede "-");
  - yakalama: görünen yüzlerin listedekileri / görünenler;
  - doğru alan (K73): listedeki görünen yüzlerin izdüşen alanı / görünen yüzlerinki.
- **Oturumun toplamı.** Görüş sayısı, doğru alanın ortalaması ve en kötü %5'inin ortalaması. Bunlar K59'un basamaklarıyla yan yana yazılır (ilk basamak %90 / %75). Her kesin görüş bir kez sayılır. "Ölçüyü sıfırla" düğmesi toplamı siler; model ya da eşik değişince de silinir.
- **Hesap.**
  - Görüşten sonra, kip açıkken (`Fill::model`), çekirdek iş parçacığı kaydın karesini bellekte kurar: export'un kare metni yazılır, `read`'in kare okuyucusuyla geri okunur (`labels::view_frame`). Yüz başına izdüşen alan `arrays`'in hesabıyla alınır (`dataset::frame_faces`, `screen_area`; `dataset::view_faces`). Kaydın sahne bilgisi (`labels::Scene`) ağ değişmedikçe tutulur.
  - Göz ızgara noktası değilse (ağın iki noktası arasına yerleşmiş bir köşe) kare kurulmaz, ölçü alınmaz.
  - Sayılar `infer::Measure`'dır; doğru alan eşliğin `correct_area`'sının hesabıdır. Hesaplar ikinci kez yazılmaz (K6).
- **Okuma.** Sorgunun sayısı ve liste maskesi eşzamansız okunur (`map_async`; `infer::Peek`); okunan cevap sorulduğu kamera ve eşikle etiketlidir (`gpu::AiAnswer`). Cevabın kamerası kesin görüşünküne, eşiği panelinkine eşitse ölçü alınır (`app.rs` `measure`). Çizim karesi beklemez. Model görüşü kipinde ölçü yalnız sorgunun kamerası kesin görüşünkiyle aynıyken alınır (örneğin "Görüşü bekle" ile).
- **Eşlik.** Bir test görüşünün pozunda satırın sayıları `--infer`'in o görüş için verdikleridir (`--infer <bölünme> <dışa yazım> --view <k>`; pozu `--record-pose <kayıt> <kare>` verir; "9.").

## 7. Sahne (T3.4e3)

- **Karışık cisimler** Sahne panelinde kurulur: cisim sayısı (varsayılan 32), içbükey cisim sayısı (varsayılan 0), tohum ve "Kur" (`Command::Clutter`). Sahne eğitiminkidir (`labels::training_clutter`, `tetra::scenes::Clutter`) ve eğitimin istekleriyle yüklenir (`measure::objects_requests`: yeni dünya, yarık, nesneler; `load_objects_with` de onları kullanır). Kesişim yarığı Hareket panelinin seçimidir; kurma onu değiştirmez. Panelin güncelleme kipi yüklemeden sonra verilir. `--clutter <cisim> [--concave <n>] --seed <n>` açılışta ve atışta aynısını yapar.
  - İçbükey sayısı 0 iken sahne ilk eğitim verisininkidir (T3.4a); oturumlu eğitimin sahnesinde cisimlerin dörtte biri içbükeydir (32'de 8; `oturumlu-egitim.md` "3."). Cisim sayısından büyük sayı cisim sayısına iner.
  - Şehir ve Sahne panellerinin tohumu dokuz basamağa kadardır (`panels::MAX_SEED`): oturumların tohumları öyledir (`city1600-1000401`).
- **Sahnenin kaynağı.** Çekirdek iş parçacığı şehri ve karışık cisimleri eğitim verisinin adıyla tutar (`labels::SceneSource`; `Status::source`); başka sahnede (glb, hareket dizisi) kaynak yoktur. Yüklemeden sonra nesneler adım atmış, eklenmiş ya da çıkarılmışsa kaynak "değişti" diye işaretlenir.
- **Sahnenin yeri** (`ai::Trained`: `place`, `name`, `line`). Satır sahnenin adını (`city-3`, `clutter-1001`, `city1600-1000401`) ve yüklü modelin eğitimindeki yerini yazar:
  - "eğitim sahnesi": modelin eğittiği sahne;
  - "taze sahne (eşiği seçen)": oturumun eğitime girmeyen, eşiğin seçildiği sahnesi (T3.4j);
  - "test sahnesi";
  - "görülmemiş sahne": eğitimin bir sahnesiyle aynı tür ve boyda (şehirde düzen ve kutu sayısı, karışıkta cisim ve içbükey sayısı), başka tohumlu;
  - "eğitimin dışında": başka tür ya da boy, kaynağı olmayan sahne, nesneleri değişmiş sahne. Yalnız puanlayan sahneler de (6.400 ve 25.600 blok, 200 cisim) buradadır: model o boyda eğitilmedi.
- **Planın kaynağı.** Dışa yazımın `plan.txt`'sidir (`visibility.py` `plan_of`): sahne başına bir satır, bölünme (`train`, `fresh`, `test`), ad ve sahnenin `scenes.txt`'deki sözcükleri (`train clutter-1000501 clutter 32 1000501 e0.01 c8`).
  - Devam eden model (`--resume`) devam ettiği modelin eğitim ve taze sahnelerini de taşır (K87). `--load` ile yeniden yazılan dışa yazım, ağırlıkların yanındaki planı korur.
  - Dosyası olmayan dışa yazım ilk plandandır (`dataset::Plan::default`; T3.4a'nın modelleri): şehirde ayrık, zeminli, 100 kutu, tohum 1–8, karışıkta 32 cisim, tohum 1–32; test 1001, 1002.
  - Okunamayan plan yüklemeyi reddeder: neden satıra ve günlüğe yazılır, önceki model kalır.

## 8. Açık noktalar

- **Kısayol.** Kipler arası geçiş için bir tuş henüz yok; gezinme tuşlarıyla çakışmayan bir tuş e1'de seçilebilir.
- **İki model aynı anda** karşılaştırılmaz: aynı pozda model değiştirilir. Yan yana görünüm alınmadı (K81).
- **Büyük sahnede cevap geç gelir.** Sorgu karelere bölünür (K124; "3."): kare akıcıdır, liste sorgunun süresi kadar geriden gelir ve arada yeni görünen yüzler eksik kalır. Cevabı kısaltan modelin yapısıdır (`okuyan-model-cikarim.md` "6."; T3.4s, T3.4t).

## 9. Sınama ve ölçüm (T3.4e1)

- **Penceresiz testler.** `ai.rs`: klasörün listesi (yalnız ağırlığı olanlar, ada göre; listedeki model hangi yoldan verildiyse), çerçevenin yeri ve en-boyu, eğitimin dışını söyleyen satır, hücreli şehir, basamağın yeni modelde korunması, reddedilen yükleme. `panels.rs`: kip açılıp kapanınca paneller yalnız `Fill` gönderir, Görünüm'ün ve Kamera görüşünün girdileri aynı kalır, kaydırıcı basamağın eşiğini yuvarlamaz.
- **T3.4c2'nin pozu** (city-1'in ilk eğitim görüşü): `--city 100 --layout apart-floor --gap e0.01 --eye-at 0,0.087,0 --look -140.9,-20 --through --model models/<model> --ai-view model --no-training-frame --shot <png>`. Sahne bölgesi (680 × 800) T3.4c2'nin karesiyle iki modelde de piksel piksel aynıdır: liste aynıdır. Temel model 57 aday, 50 yüz; iki yüzlü 117 aday, 56 yüz. Çerçeveyle (16:9) iki yüzlü model 163 aday, 79 yüz listeler.
- **Çalışırken yükleme** (`--load-model <dizin>`, panelin yüklemesi). Temel modelle açılıp yoldan iki yüzlü modeli (`models/` dışındaki bir dışa yazım), sonra olmayan bir dizini yükleyen kare iki yüzlü modelin karesiyle aynıdır. Satır hatayı ve iki yüzlü modeli yazar; sahne yeniden kurulmadı, sorgu bir kez koştu.
- **Model yokken** yüzeylerin karesi aynı pozda T3.4c2'ninkiyle aynıdır (sahne bölgesi).
- **Kameralar.** Kameradan bakarken sorgunun kamerası serbest gözünkidir; dış bakışta son görüşünkidir (panelin en-boyu 1,78). `--measure-frame 100 --layout apart-floor --gap e0.01 --model models/iki-yuzlu-32 --ai-view model` evre başına sorguları yazar: gezinme evresinde 3.132 karede 3.127 sorgu, çatının kamerasından durağan bakışta 2.689 karede 0, 500 noktanın kurulmasında 101 yüklemede 101. Görüşten önce (frustum yok) sorgu yoktur.
- **Ölçüm** (RTX 3060, Vulkan, GPU boşken; pencere 1280 × 800, sahne bölgesi 680 × 800; aynı göz; `--no-vsync --time-frames 300`, model her karede sorgulanır; iki koşu):

| Durum | Aday | Kare ms: ortanca | %95 | Modelin geçişi ms: ortanca | en uzun |
|---|---:|---:|---:|---:|---:|
| İki yüzlü model, çerçeveyle | 163 | 0,68 | 0,80–0,82 | 0,49 | 0,52–0,53 |
| İki yüzlü model, çerçevesiz | 117 | 0,69–0,70 | 0,79–0,89 | 0,46 | 0,49–0,50 |
| Temel model, çerçeveyle | 82 | 0,67–0,68 | 0,75–0,96 | 0,44 | 0,46–0,47 |
| Model yok, yalnız yüzeyler | – | 0,58 | 0,63–0,67 | – | – |

- Kare 60 kare/s'nin bütçesinin (16,7 ms) yirmide birinden azdır (K7). Kipin payı kare başına ~0,1 ms'dir. T3.4c2'de aynı gözde kare 0,56, yalnız yüzeylerle 0,52 ms'ydi. Gezinme evresinde kip açıkken kare ortancada 0,90 ms, %99'da 1,75 ms'dir.

### 9.1 T3.4e2

- **Penceresiz testler.** `tests/dataset.rs`: küçük planın dört kaydının (iki bölünme, iki tür, 12 poz) her karesinde çekirdek iş parçacığının verdiği yüzler ve alanları (`dataset::view_faces`) eğitim dizilerininkilerdir, bit bit. `ai.rs`: oturum her kesin görüşü bir kez sayar, satırın ölçüsü ve toplamı, yeni model toplamı siler.
- **Eşlik.** İki yüzlü model, ilk basamak: `--record-pose`'un verdiği pozda `--through --ai-view exact` atışının ölçüsü `--infer … --view k`'nınkidir, altı ondalığa kadar. Pencerenin bakışı dizilerinkidir (f32).

| Görüş (test bölünmesi) | Aday | Liste | Görünen (listede) | Kesinlik | Yakalama | Doğru alan |
|---|---:|---:|---:|---:|---:|---:|
| city-1001, kare 40 (40) | 49 | 15 | 14 (14) | 0,9333 | 1 | 1,000000 |
| city-1001, kare 150 (150) | 312 | 43 | 38 (32) | 0,7442 | 0,8421 | 0,994669 |
| clutter-1001, kare 40 (640) | 221 | 54 | 47 (47) | 0,8704 | 1 | 1,000000 |
| clutter-1001, kare 200 (800) | 1.131 | 223 | 171 (161) | 0,7220 | 0,9415 | 0,998507 |

- **Kamera görüşü panelinin açıları** (T3.4e3'te bulundu). Bakışın kaydırıcıları (0,1° adımlı) gösterilirken açıyı adımına yuvarlıyor ve kamerayı yeniden gönderiyordu: kaydın pozu 0,01°'ye kadar kayıyordu. T3.4e2'nin şehir görüşlerindeki eşlik bu kaymış pozdaydı (sayılar ve iki ondalıklı alan tutuyordu); karışık görüş 640'ta bir aday ayrıldı ve neden bulundu. Kaydırıcılar artık yalnız elle girileni adımlar (`SliderClamping::Edits`); tablo düzeltmeden sonradır.
- **Fark kipi** (görüş 150). Eşik 0'da liste bütün adaylardır (312): 38 görünen yüzün hepsi listede, kırmızı yoktur; kare kesin görüşün karesinden 260.440 pikselin 30'unda ayrılır (kenarlarda derinlik eşitlikleri). Eşik 2'de liste boştur: görünenlerin hepsi kırmızıdır, doğru alan %0. İlk basamakta uzaktaki küçük kaçan yüzler kırmızıdır (%0,53).
- **Aynı poz.** `--measure-frame … --ai-view diff`'in gezinme evresinde sorgular kesin görüşleri izler: 3.542 karede 2.656 görüş, 2.656 sorgu (model görüşünde her kare). Dış bakışta fazla yüzler sarı, kaçanlar kırmızıdır.

### 9.2 T3.4e3

- **Penceresiz testler.** `tests/dataset.rs`: Sahne panelinin yolundan (çekirdek iş parçacığı; önce `Command::Gap` zarf w = 0,01, sonra `Command::Clutter`) kurulan karışık cisimlerin yüzleri, küçük planın eğitim ve test kayıtlarının (8 cisim, tohum 1 ve 1001) yüzleriyle bit bit aynıdır; kaynağı eğitimin adıyladır. `ai.rs`: sahnenin yeri (eğitim, test, görülmemiş, eğitimin dışı; değişmiş nesneler) ve satırın sözleri. `panels.rs`: ince verilmiş bakış açısı çizilince değişmez, kamera gönderilmez.
- **Oturumun planı** (T3.4j). `ai.rs`: `plan.txt`'nin sahneleri bölünmeleriyle (eğitim, taze, test), planda olmayan tohum, başka boy ve içbükeysiz sahne; bozuk satırın hatası satır numarasıyla; dosyasız dışa yazım ilk plandandır. `tests/dataset.rs`: Sahne panelinin içbükeyli sahnesinin yüzleri küçük oturumun (8 cisim, 2 içbükey) kayıtlarınınkiyle bit bit aynıdır; içbükeysiz kurulan aynı tohum başka sahnedir.
- **Pencere.** clutter-1001'in iki test görüşü panelin yüklemesiyle kuruldu ("9.1"'in tablosu); satır "Sahne: clutter-1001 · test sahnesi" yazar. 32 cisimli sahne 152 ms'de yüklenir (34 nesne, 25.011 tet).

### 9.3 Büyük şehirde gezinme (T3.4h1)

- **Ölçüm** (`--measure-frame <blok> --layout apart-floor --gap e0.01`, modelle `--model models/<model> --ai-view model`; RTX 3060, Vulkan, GPU boşken, bir koşu). Kare ölçümünün gezinme evresi: W 3 s basılı, fare saniyede 30° döndürür (`gezer-kamera.md` "6."). Rapor yürüyüşün karelerini ayrıca yazar ("the walk (keys held)"): evre, yürüyüşten sonra çekirdeğin görüşleri yetişene dek boş karelerle sürer. Modelin tablosu evre başına sorguları, beklemeden okunan cevapların aday sayısını ve GPU geçişini (zaman damgası), yanında çekirdeğin görüşlerini yazar.
- Model kipi eğitimin çerçevesiyle (16:9) bakar; modelsiz satırlarda tet kamerasının en-boyu sahne bölgesinindir (0,85): kesin görüşleri öbür satırlarınkiyle karşılaştırılmaz. 6.400 blokta göz yürüyüşün başında duvarda durur; yürüyüş bakışın dönmesidir.

| Şehir | Model | Yürüyüşün kareleri | Kare ms: ortanca / %95 / %99 | Modelin geçişi ms: ortanca / %95 | Aday: ortanca / en çok | Kesin görüş ms: ortanca / %95 |
|---|---|---:|---|---|---|---|
| 100 | yok | 3.651 | 0,78 / 1,07 / 1,34 | – | – | 0,08 |
| 100 | temel | 3.098 | 0,90 / 1,39 / 1,72 | 0,39 / 0,55 | 24 / 303 | 0,08 / 1,88 |
| 100 | iki yüzlü | 3.126 | 0,91 / 1,34 / 1,72 | 0,43 / 0,57 | 72 / 606 | 0,07 / 1,85 |
| 1.600 | yok | 3.754 | 0,74 / 1,16 / 1,48 | – | – | 0,13 |
| 1.600 | temel | 3.055 | 0,89 / 1,48 / 1,85 | 0,73 / 1,18 | 399 / 4.803 | 2,53 / 13,05 |
| 1.600 | iki yüzlü | 1.243 | 2,24 / 3,40 / 4,05 | 2,05 / 3,25 | 1.199 / 9.606 | 2,62 / 13,96 |
| 6.400 | yok | 2.195 | 1,30 / 1,82 / 2,26 | – | – | 0,13 |
| 6.400 | temel | 216 | 14,0 / 18,6 / 19,3 | 13,9 / 18,2 | 4.368 / 19.204 | 0,28 / 0,50 |
| 6.400 | iki yüzlü | 36 | 78,6 / 125,7 / 127,6 | 88,0 / 128,6 | 11.995 / 38.409 | 0,38 / 4,41 |

- **Hızın sorunu modeldedir.** Model her karede sorgulanır, kare onu bekler; kesin görüş çekirdeğin iş parçacığındadır, kare onu beklemez (eğitim verisi toplanırken ise her görüş beklenir, `model.md` "1."). 100 ve 1.600 blokta model kareye 0,1–1,5 ms ekler. 6.400 blokta kare temel modelle 60 kare/s'nin sınırındadır (%99'u 19 ms), iki yüzlü modelle saniyede ~13 karedir. Kesin görüş aynı yürüyüşte ortancada 0,3–0,4 ms'dir; evrede bir kez 2,7 s süren bir görüş vardır (hangisi olduğu ölçülmedi).

**Yerel dikkatli modellerle** (T3.4h3; `models/temel-yerel-32`, `models/iki-yuzlu-yerel-32`; aynı ölçüm, sıranın sayma sınırı 4.096 adaydayken):

| Şehir | Model | Yürüyüşün kareleri | Kare ms: ortanca / %95 / %99 | Modelin geçişi ms: ortanca / %95 | Aday: ortanca / en çok | Kesin görüş ms: ortanca / %95 |
|---|---|---:|---|---|---|---|
| 100 | temel yerel | 2.266 | 1,25 / 1,85 / 2,30 | 1,03 / 1,53 | 22 / 303 | 0,70 / 2,79 |
| 100 | iki yüzlü yerel | 2.133 | 1,33 / 1,96 / 2,51 | 1,04 / 1,49 | 70 / 606 | 0,86 / 2,72 |
| 1.600 | temel yerel | 2.179 | 1,32 / 1,81 / 2,32 | 1,12 / 1,57 | 399 / 4.803 | 3,50 / 17,18 |
| 1.600 | iki yüzlü yerel | 1.709 | 1,68 / 2,24 / 2,89 | 1,51 / 1,99 | 1.201 / 9.606 | 2,75 / 15,23 |
| 6.400 | temel yerel | 957 | 2,91 / 4,63 / 4,93 | 2,67 / 4,30 | 2.840 / 19.204 | 0,10 / 28,97 |
| 6.400 | iki yüzlü yerel | 323 | 8,32 / 14,23 / 15,32 | 7,95 / 13,94 | 8.266 / 38.410 | 0,29 / 0,67 |

- 6.400 blokta kare temel modelle 14,0'dan 2,9 ms'ye, iki yüzlüyle 78,6'dan 8,3 ms'ye iner; iki modelde de %99'u 60 kare/s'nin bütçesindedir (16,7 ms). Standart sahnede (100 blok) kare 1,3 ms'dir, bütçenin onda birinden az (K7); dikkatli modellerden ~0,4 ms uzundur: az adayda yerel dikkatin gönderimleri baskındır (`model.md` "3.5"). Göz her koşuda başka yerde durur (kutular ölçümün önceki evrelerinde oynar): aday sayıları koşudan koşuya değişir.
- Büyük şehirde temel modelin dışa yazımındaki eğitim eşiği (0,917) görünenlerin bir kısmını kaçırır; kaydırıcıda 0,05–0,1 önerilir (`model.md` "3.5").
