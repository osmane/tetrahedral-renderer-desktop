# Hareket paneli

Masaüstünün Hareket ve Hareket dizisi bölümleri, Kesişim yarığı bölümü ve Uyarılar ve bildirimler paneli (T0.6; K6, K11). Bölümlerin panellerdeki yeri `paneller.md` "2."dedir. Kod `rust/tetra-viewer/src/motion.rs`, `log.rs`, `worker.rs` ve `panels.rs`'tedir.

## 1. Yerleşim

- **Çekirdek iş parçacığı işi yapar** (`docs/mimari/kabuk.md` "5."). Panel komut gönderir (`Command::Mode`, `Slide`, `Play`); adımı, satırları ve kaydı çekirdek iş parçacığı kurar, durumla panele döner. Ana iş parçacığı dünyaya dokunmaz.
- **Açılar girdidir.** Altı kaydırıcı (öteleme x, y, z; dönme x°, y°, z°) dördeye görüntüleyicide çevrilir: önce x, sonra y, sonra z çevresinde (`motion::pose_of`; açının dördeyi çekirdeğin `axis_angle`'ıdır). Dinlenme kaydırıcıları dinlenme pozunu tam verir. Pozu çekirdek uygular, yuvarlar ve karar verir (K6).
- **Kaydırıcıların pozu çekirdek iş parçacığındadır.** Her nesnenin kaydırıcı değerleri orada tutulur ve değişince panele gider (`Update::poses`). Panel, çekirdek gönderilenleri bitirince seçili nesnenin değerlerini gösterir: reddedilen adımdan sonra duran poz, oynatmada çemberin pozu, dizi adımından sonra nesnelerin pozları. Bir seferde bir adım gider (`docs/mimari/kabuk.md` "5.").
- **Öteleme aralığı** küpün yarı kenarının 1,25 katıdır (dünya birimi; dışı `cerceve-disi` verir); dönme −180 … 180, yarım derece adımla.
- **Gösterilen poz değişiklik değildir.** Kaydırıcı yalnız kullanıcının girdisini aralığa çeker ve ızgaraya oturtur (`egui::SliderClamping::Edits`). egui'nin varsayılanı gösterilen değeri de her karede çeker ve yuvarlar, bunu değişiklik sayar: dizinin aralık dışındaki ya da ızgara dışındaki pozu panelden adım olarak geri giderdi (T0.6b'de 100 adımlık dizide dünyaya 50 adım ekledi). Sınaması `panels.rs`'in birim testidir.

## 2. Güncelleme kipi

- **Seçim:** yerel (varsayılan) ya da her adımda baştan (`World::set_mode`). Seçim panelindir ve her yeni dünyaya verilir. Değişince sonuç satırı ve kayıt kipi yazar ("Güncelleme kipi: …"), ortalama yeniden başlar.
- **Şehir** kipten bağımsız olarak yerel kipin yoluyla tek çağrıda yüklenir (boş dünya baştan kurulmaz); panelin kipi yüklemeden sonra verilir.

## 3. Oynat

- **Çember** (`motion::Circle`): seçili nesne sahnenin merkezi çevresinde yatay bir çemberde gider; çember nesnenin o anki merkezinden geçer, nesne merkezdeyse yarıçapı yarı kenarın çeyreğidir. Her karede çemberde 3° ilerler ve kendi düşey ekseni çevresinde 3° döner; öbür kaydırıcılar kalır.
- **Çekirdek karesinde bir adım.** Oynatma çekirdek iş parçacığındadır; çizim verisi alınmadan sonraki adım atılmaz. Reddedilen adım oynatmayı durdurur; ağ dışı nesne bırakan adım durdurmaz. Başka nesne seçmek ve "Dinlenme pozu" oynatmayı durdurur.

## 4. Satırlar

- **Sonuç satırı** (tek satır; taşan metin kesilir, tamamı ipucundadır): `Adım n · yol · süre · son k adım ort. … ms`, ardından adımın ağ dışı bıraktığı nesneler (`· ağ dışı: …`) ve yarıklı nesneler (`· yarıklı: …`, üçten çoksa sayıları). Yol baştan, yerel, genişletilmiş, derin ya da ağ dışıdır (`StepReport::path`). Ortalama son 20 adımındır. Reddedilen adım kırmızıdır: `Ret (süre): kural`.
- **Örtüşme satırı** (üç satırlık sabit alan): adımdan sonraki örtüşmeler (kesişen `a × b`, içeren `dış ⊃ iç`; `World::overlaps`) ve adımın olayları (`· olaylar: başladı …, bitti …`). Olaylı adımda altın sarısıdır.
- **Yeni sahne** satırı `Adım 0; nesneler dinlenme pozunda.` yapar; nesne seçimini (şehirde ortadaki nesne) ve kaydırıcıları başa alır.

## 5. Uyarılar ve bildirimler

- **Ayrı panel**, pencerenin solunda, sahnenin üstünde (`log.rs`); sekmesiyle gizlenir; gizliyken gelen uyarıları sekmesi sayar (`paneller.md` "1."). En yeni kayıt üsttedir, liste panelin içinde kayar; son 500 kayıt tutulur. Başlık uyarı ve bildirim sayılarını verir (atılanlar dahil); "Temizle" boşaltır. Yeni sahne (şehir, dizi) listeyi yeniden başlatır.
- **Türler ve renkleri:** yükleme, kip ve yarık seçimi bildirimdir; örtüşme olayı altın sarısı bildirim; basamaktan inen bileşen turuncu (`genişletilerek yerleşti`, `ızgaranın altındaki ek noktalarla`, `ağ dışı kalan`; nedeniyle), ağ dışı nesne pembe, ret kırmızı, yüzey, okuyucu ve kamera uyarıları sarıdır. Etiket kaydırıcı adımında dünyanın adımı (`Adım n`), dizide dizinin adımıdır (`Dizi adımı k`).
- **Şehrin retleri** en çok sekizi kayda yazılır; kalanı bir kayıtta sayılır.

## 6. Hareket dizisi (T0.6b)

- **Yükleme** (`Command::Sequence`). Çekirdeğin dizileri (`tetra::scenes::motion_scene`, 100 adım; adlar çekirdekten): dizinin tohumuyla yeni dünya, nesneleri tek çağrıda baştan kurma kipinde, sonra panelin kipi ve rastgele sahne noktaları. `hareket.txt` bu yoldan yazılmıştır: baştan kurma kipinde adımları satırlarını verir.
- **Adım k** (`SequenceTo`, `SequenceBy`, `PlaySequence`) dizinin k'ncı adımının pozlarıdır (her adım hareket eden bütün nesnelerin pozunu verir; her adıma doğrudan gidilir); 0 bütün nesneleri dinlenme pozuna getirir. ◀ ve ▶ bir adım, kaydırıcı karede bir kez, "Oynat" çekirdek karesinde bir adım gider (sonda baştan başlar); sonda ve "Örtüşme olayında dur" açıkken olaylı adımda durur. Reddedilen adım ağı değiştirmez, satırında ret ve kural yazar; oynatma sürer.
- **Satır** iki satırlık sabit alandadır: yüklemede ad, nesne, sahne noktası ve adım sayısı ile süre; adımda `Adım k · yol · süre · ortalama …`; retle `Adım k: ret (süre): kural` (kırmızı). Dizi adımından sonra kaydırıcılar nesnelerin pozlarını gösterir (dördey x, y, z açılarına çevrilir, `motion::sliders_of`); Hareket panelinin sonuç ve örtüşme satırları da yenilenir. Şehir ve yeni dünya diziyi bitirir; nokta sahnesi bitirmez.
- **Aynı ağ.** Panelin yoluyla, çekirdek iş parçacığında, baştan kurma kipinde yedi dizinin 700 adımı `hareket.txt`'nin satırlarını verir (`tests/same_mesh.rs`).

## 7. Kesişim yarığı (T0.6c)

- **Seçim** (`Command::Gap`, `motion::Gap`; `World::set_gap_mode`): kapalı, kesilen üçgenler çıkar (düzey 0), hücre düzeyi 1–6, zarf (w = 0,01, 0,03, 0,1 dünya birimi; düzey 0 ve zarf sınırı). Seçim kendi bölümündedir (Görüş grubu, Şehir'in altında): sahne kurulurken de nesneler hareket ederken de geçerlidir, sahne ve nesneler değişince kalır. Değişince her nesneye yeniden bakılır, ağ ve yüzeyler yeniden çizilir, göz anahtarıyla izlenir; sonuç satırı (`Kesişim yarığı: seçim · yarıklı: … · süre`) ve kayıt seçimi ve yarıklı nesneleri yazar, örtüşme satırı olaysız yenilenir, ortalama yeniden başlar.
- **Bölümün satırı** (`Status::gap_line`; tek satır) kipin sahneye son verilişini yazar: `seçim · yarıklı: …`, seçimde süresiyle, yüklemeden sonra süresiz. Kip kapalı ve yarıklı nesne yokken yükleme bir şey yazmaz. Sahnenin reddettiği seçim satırda kırmızı kalır (T1.14c); yeni sahne ya da kabul edilen seçim onu kaldırır.
- **Yeni sahne.** Şehir seçimi yeni dünyadan ya da hücreli sahneden sonra, nesnelerden önce alır (T1.29, K54; B-11): kabuklar nesnelerle bir kez kurulur ve ağ ölçüm araçlarınınkidir (`measure::setup_requests`). Açılan glb sahnesinde dünya kipini tutar; hücreli şehrin bıraktığı boş dünya kipi nesnelerden önce alır (`glb-ve-nesneler.md` "2."). Dizi, yeni dünyalı istekler ve panikten sonraki dünya seçimi yüklendikten sonra alır; `yarik.txt` bu sırayla yazılmıştır: önce nesneler ve sahne noktaları, sonra kip. Açık kip kayda yazılır; hücrelerin reddettiği düzey yüklemeden sonra satırda ve kayıtta yazar.
- **Çizim** (`draw.rs` `surfaces`). Yarıklı nesnenin yüzeyi kabuğudur (`World::representation`); kabuk girdi üçgenlerine kırpılmış parçalarıyla çizilir (`tetra::intersect::drawn`): her parça tek bir girdi üçgenindedir, parçanın kabuk köşesi olmayan köşeleri kabuğun köşelerinden sonra gelir. Parçanın rengi girdi üçgeninin dinlenme parçasındandır. Kâhin yüzey paketidir (`tests/draw.rs`): parça başına üçgenlenen zarfta bir kabuk üçgeni birden çok girdi üçgenine yayılır (düzlemdeş üçgenli kutu yüzleri). Kamera görüşünün hücreleri kabuğun kendi üçgenlerinin dinlenme parçalarıyla boyanır.
- **Aynı ağ.** Yarık kipinde dizinin onar adımları panelin yoluyla, çekirdek iş parçacığında `yarik.txt`'nin 80 satırını verir (`tests/same_mesh.rs`).
- **Açılış** (K101; `Gap::at_start`). Kişinin penceresi bölümü "zarf, w = 0,1" ile açar; betik seçeneksiz kapalı açar. Kip komut satırının yüklediği sahneden önce verilir.
- **Pencere seçeneği** `--gap <off | 0–6 | e<w>>` bölümü o seçimle açar (`main.rs`); gömülü şehirde kutular zemini kestikleri yerde yarıklı açık kabuktur.

## 8. Panelin ayrıntıları

- **◀ ve ▶** eş aralıklı yazıyla (Hack) yazılır: egui'nin orantılı yazı tiplerinde bu iki simge yoktur.
- **Nesne seçimi** sayı kutusu ve adıdır; yeni şehirde ortadaki nesnededir (T0.2'den).
- **Kayıt paneli** egui'nin sol panelidir; kayıtlar yalnız renkleriyle ayrılır.

## 9. Ölçüm (T0.6a, T0.6b)

Kare ölçümü (`--measure-frame 1600`; `docs/test-ve-dogrulama.md` "4."): ayrık 1.600 kutuluk şehir, ortadaki kutu 3 s oynatılır (çember, "3."), görüşsüz. Pencere 1.280 × 800, sahne 680 piksel (iki panel), RTX 3060, Vulkan, dikey eşleme kapalı. Ölçüldü (2026-11-14).

| Oynatma, 1.600 kutu | Değer |
|---|---|
| Çekirdek karesi | 146 adım / 3 s: saniyede ~49 |
| Adım, ortanca | 7,2 ms (kutu komşularının içinden geçer) |
| Çizim verisi, ortanca | 11,1 ms |
| Çizim karesi: ortanca, %99, en uzun | 0,67 / 1,31 / 1,95 ms |
| Paneller (egui) | 0,35 ms (boşta 0,23) |

- Çekirdek karesi eşiğin (saniyede 20) üstündedir; karenin çoğu çizim verisinin doldurulmasıdır (`docs/mimari/kabuk.md` "6." "Değişenle orantılı değildir").
- Çizim çekirdeği beklemez: en uzun kare 2 ms'nin altındadır.

Dizinin ölçümü (`--measure-sequence <dizi>`): dizi yüklenir ve "Örtüşme olayında dur" kapalıyken sonuna kadar oynatılır (100 adım), yerel kip, görüşsüz; pencere ve kart yukarıdaki gibi. Ölçüldü (2026-11-14).

| Dizi | Üçgen, tet | Süre (100 adım) | Çekirdek karesi | Adım, ortanca | Çizim karesi: ortanca, en uzun |
|---|---|---|---|---|---|
| balls-through | 640, 3.014 | 2,4 s | saniyede ~42 | 13,1 ms | 0,52 / 1,57 ms |
| swarm | 152, 3.723 | 1,2 s | saniyede ~84 | 11,1 ms | 0,52 / 1,32 ms |
| box-in-box | 24, 1.282 | 0,58 s | saniyede ~170 | 1,5 ms | 0,53 / 1,60 ms |

- Dizilerin sahnesi küçüktür (ağ 1–4 bin tet); adımı kesişimin ve yerel güncellemenin işi belirler, çizim verisi 0,2–0,4 ms'dir.
