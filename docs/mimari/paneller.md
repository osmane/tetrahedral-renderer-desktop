# Paneller

Görüntüleyicinin panellerinin düzeni ve ortak davranışı (K6). Kod `rust/tetra-viewer/src/panels.rs`, `widgets.rs` ve `settings.rs`'tedir. Bölümlerin içeriği kendi belgelerindedir: Hareket ile Uyarılar ve bildirimler `hareket-paneli.md`, Nesneler ve glb `glb-ve-nesneler.md`, Kurma, Denetim ve İstatistik `kurma-denetim-istatistik.md`, yapay zekâ görüşü `yapay-zeka-gorusu.md`, gezer göz `gezer-kamera.md`, hücreler `hucreli-oturum.md`.

Arayüzde bir seçim açık kaldığında Blender'ın kalıbı örnek alınır: kenardaki sekmeler, oklu sayı alanları, yan panelin grup sekmeleri.

## 1. İki panel, sahnenin üstünde

- **Sahne bütün pencereye çizilir** (`Panels::show`). Sağdaki bölümler paneli ve soldaki Uyarılar ve bildirimler paneli onu daraltmaz, örter; hafif saydamdır. Fare panelin üstündeyken sahneye gitmez.
- **Sekme.** Her panelin iç kenarında oklu küçük bir sekme vardır: tıklanınca panel kendi kenarına kayarak gizlenir, sekme pencerenin kenarında kalır ve paneli geri getirir. `--hide-panels` pencereyi iki panel gizli açar (yakalanan karede sahnenin bütünü).
- **Genişlik.** Panelin iç kenarı sürüklenerek genişletilir: bölümler paneli 352–640, kayıt paneli 180–640 nokta (başlangıçta 352 ve 270). En dar hâlinden içeri sürüklemek paneli gizler; genişliği sürüklemeden önceki hâlinde kalır. Kenara basış panelindir, sahneyi döndürmez (`Panels::at_edge`).
- **Gizli panel de izler** (`follow_camera`). Kameranın çekirdekten gelen hâli ve kameradan bakışın en-boyu her karede izlenir; bölümün ya da panelin görünmesi gerekmez.
- **Uyarı sayacı.** Kayıt paneli gizliyken gelen uyarılar sayılır: sekmesi sarıya döner ve sayıyı gösterir (99'dan çoğu "99+"). Bildirimler sayılmaz. Panel açılınca ya da yeni sahne kaydı baştan başlatınca sayaç sıfırlanır.

## 2. Bölüm grupları

- **Tet ağı şeridi** (T1.38). Bölümlerin üstünde, her grupta: ağsızken sayılar, zarf uyarısı ve "Tet ağını kur"; ağlıyken tet sayısı. Ağsızken ağ isteyen bölümler kapalıdır. Sahnenin sol üstünde pencerenin kamera şeridi vardır: Serbest, Z-buffer gezer, Tet kamerası (`agsiz-sahne.md` "4.", "5.", "6.").

- **Üç grup** (`GROUPS`), bölümler panelinin dış kenarında, adları yukarı doğru okunan sekmelerle. Bir anda bir grubun bölümleri görünür; sekmenin ipucu bölümlerini sayar.

| Grup | Bölümleri |
|---|---|
| Görüş | Şehir, Kesişim yarığı, Görünüm, Kamera görüşü (görünürlük tespiti), Yapay zekâ görüşü |
| Hareket | Hareket, Hareket dizisi, Nesneler |
| Araçlar | Sahne, Kurma, Denetim, İstatistik |

- **Kesişim yarığı** ilk gruptadır, Şehir'in altında: seçim sahne kurulurken de nesneler hareket ederken de geçerlidir (`hareket-paneli.md` "7.").
- **Bölüm** bir yöntemdir (`section_*`) ve başlığıyla açılıp kapanır. Yeni bölüm `Section`'a bir değer, `GROUPS`'ta bir yer ve ayar dosyası için bir anahtar ekler.
- **Görünmeyen bölüm iş istemez.** İstatistik'in sayıları yalnız bölümü görünürken istenir: grubu seçili, paneli ve başlığı açıkken. Ölçüm betikleri (`--measure-frame`, `--measure-sequence`) İstatistik'in grubuyla açılır: istatistik geçişi de ölçülür.
- **Kullanıcının tercihleri sürer:** liste ve durum satırı sabit yükseklikli alanda kayar; bir işlem panellerde seçilenleri kendiliğinden değiştirmez.

## 3. Kamera görüşü bölümü

- **Göz türüyle başlar** ("Tür" kutusu; `EYES`): köşe gözü (göz ağın bir köşesinde) ya da gezer göz (`gezer-kamera.md` "4."). Yalnız seçili türün seçenekleri görünür.
- **Köşe gözünde:** köşe numarası, "Rastgele" ve üç ölçüm gözü (köşe, çatı, sokak; kamerayı ölçümün kurduğu gibi kurar ve görüşünü alır). Yeni köşe numarası, "Rastgele" gibi, bakışı küpün merkezine çevirir ("Merkeze bak" basılır); göz ve bakış çekirdeğe tek istekte gider, görüş çevrilmiş kameradan alınır (`Panels::choose_eye`).
- **Gezer gözde:** hız, "Duvardan geç", "Görüşü bekle" ve konum satırı.
- **Ortaklar** altında durur: bakış, "Merkeze bak", görüş açısı ve en-boy, sürekli yenileme, kameradan bakış, GPU karşılaştırması, satırlar. Yeni bir tür `EYES`'a bir satır, bölüme bir dal ekler.
- **Düğmeler.** "Serbest kameranın yönünü al" bakışın iki açısını pencerenin serbest kamerasının yönünden alır. Karşılaştırma eski görüşü değil, ağın ve kameranın bugünkü hâlinin görüşünü sınar; gerekiyorsa önce görüşü alır.

## 4. Sayı alanı

- **İki ucunda ok** (`widgets.rs` `Number`). Oka tıklama değeri bir adım değiştirir, alanın her yerinde sürükleme kaydırır, ortasına tıklama yazdırır. Alan egui'nin sürüklenen değeridir; oklar üstüne çizilir ve oradaki tıklamayı alır, oktan başlayan sürükleme yine alanındır.
- **Kaydırıcılı alanda** kaydırıcı ile alan aynı değeri taşır; adı alanın sağındadır.
- **Yalnız kullanıcının girdisi oturtulur:** aralığa çekilir, ızgaraya ve gösterilen ondalığa yuvarlanır. Gösterilen değer olduğu gibi kalır (kaydın pozu, dizinin adımı): çekirdeğe komut gitmez.
- **"Zarf w"** metin alanıdır, ok almaz: boş bırakılınca kipin genişliği geçerlidir.

## 5. Sahnenin üstündeki satır

- **Ne yazar** (`Panels::hud_line`): kare hızı; göz (köşe gözü ve numarası, ya da gezer göz ve konumu, duvarın önündeyse o da); pencerenin baktığı kamera (serbest ya da tet ağı kamerası); çekirdek çalışıyorsa işi. Çekirdek çalışırken satır sarıdır.
- **Nerede.** Panellerin örtmediği alanın sol altında, tek satır; alana sığmayan ucu kesilir. Paneller gizliyken de görünür.
- **Boyanır, denetim değildir:** üstündeki fare sahnenindir.

## 6. Kalan durum

- **Dosya** `tetra-viewer-panels.txt`'dir: ikilinin klasöründe, orası yazılamazsa geçici klasörde (`settings.rs`; panik kaydı gibi). Satır başına `anahtar = değer`: iki panelin açık ya da gizli oluşu, genişlikleri, seçili grup, kapalı bölümler.
- **Okuma ve yazma** (`app.rs` `keep_panels`). Kişinin açtığı pencere dosyayı açılışta okur. Paneller değişince, değişiklik yarım saniye durduktan sonra ve pencere kapanırken yazar: sürüklenen kenar bir kez yazılır.
- **Betik okumaz ve yazmaz** (`--shot`, ölçümler): karesi panellerin bırakıldığı hâle bağlı değildir.
- **Uymayan değer** bugünkü panellere getirilir: genişlik aralığına çekilir, olmayan grup ve bilinmeyen anahtar atlanır. Dosya silinince paneller ilk hâliyle açılır.
- **Yazılamazsa** kayda bir uyarı düşer; aynı değişiklik için yinelenmez.
- **Tutulmayanlar:** panellerde seçilen değerler (katmanlar, kamera, model, eşik) ve pencerenin boyu.
- **Açılış** (K137, K138; `Panels::start_window`). Kişinin penceresinde seçimler her açılışta aynıdır: Şehir "ayrık, zeminli", 200 kutu, tohum 1; yalnız "Kamera görünürlüğü" katmanı; köşe gözü 7, bakış küpün merkezine ("Merkeze bak" basılı); pencere tet kamerasından bakar. Komut satırında sahne yoksa bu şehir açılır ve ağı kurulur. Betik `Panels::new`'in hâliyle (bütün katmanlar, merkeze bakan göz, serbest kamera) açılır.

## 7. Sınama

- **Penceresiz testler.** Paneller 1280 × 800 noktalık bir pencerede çizilir, komutları sayılır (`panels.rs`): bölümler kullanılmadan komut göndermez; gösterilen poz ve bakış adım ya da kamera göndermez; gizli panel pencerenin en-boyunu izler ve İstatistik'i istemez; her bölüm tek bir gruptadır; ayarlar panellere gider ve geri gelir, kapalı bölüm çizilince kapalı kalır, uymayan değer düzeltilir; gizli kayıt panelinin sayacı; eğitim çerçevesinin panellerin arasına sığması ve kenara basış; sahnenin üstündeki satırın sözcükleri.
- **Sayı alanı** (`widgets.rs`): gösterilen değer değişmez, girdi aralığa ve ızgaraya oturur. **Ayar dosyası** (`settings.rs`): metin geri okunur, okunmayan satır değeri olduğu gibi bırakır.
- **Pencerede denenen** (2026-11-29; dil 2026-12-02: üç grubun İngilizce ve `--language tr` ile Türkçe kareleri): dosyadaki hâl okundu (gizli panel, grup, kapalı bölümler), aralık dışı genişlik düzeltilip yarım saniyede geri yazıldı, pencere kapanınca süreç temiz çıktı. Kareler: grup sekmeleri, satır, sarı sekme ve sayacı, panellerin arasındaki çerçeve.
- **Elle denenir:** sekmelerin ve okların tıklanması, kenarın sürüklenmesi, grup sekmeleri; betikle sürülmez.
- **Betiğin grubu.** `--group view|motion|tools` pencereyi o bölüm grubuyla açar (Türkçe adlar `gorus|hareket|araclar` da okunur; T1.39) (`Panels::show_group`): `--shot` ilk grubun dışındaki bir bölümü de yakalar. Nesneler'in grup seçicisi ve grup satırı (T1.34b) yaprak örneğiyle böyle yakalandı (2026-11-29).

## 8. Dil (K136; T1.39)

- **Varsayılan İngilizce, seçilince Türkçe.** Çevrilen: bölüm ve grup adları, düğmeler, seçenekler, ipuçları, satırlar, sahnenin üstündeki satır, pencerenin kamera şeridi, Uyarılar ve bildirimler ile çekirdek iş parçacığının yazdığı durum satırları. Türkçe kip bugünkü metindir, sözcüğü sözcüğüne. Çekirdeğin (`tetra`) iletileri zaten İngilizcedir; satırın içinde olduğu gibi kalır.
- **Seçim.** Araçlar grubunun sonundaki "Interface" (Türkçede "Arayüz") bölümünde "Language / Dil" kutusu: English, Türkçe. Kutunun adı iki dilde yazılır; yanlış dilde kalan kişi de bulur. Dil değişince başka seçim değişmez.
- **Değişince.** Panellerin kendi metni aynı karede değişir. Çekirdek iş parçacığının yazdığı satırlar bir sonraki işlemde, kayıttaki satırlar yazıldıkları dilde kalır: geriye dönük çeviri kaydı yapılandırılmış tutmayı ister, değmez.
- **Kalır.** Ayar dosyasında `language = en|tr` ("6."); yoksa İngilizce. Betik dosyayı okumaz: penceresi İngilizce açılır, `--language tr` Türkçe açar (Türkçe karenin yakalanması). Başsız koşuların ve ölçümlerin çıktısı her zaman İngilizcedir; araçların okuduğu metin dile bağlı değildir.
- **Sayılar.** Türkçede ondalık bugünkü gibidir (zarf w ve genişlik virgülle); İngilizcede nokta.
- **Biçem.** Bölüm adı, düğme ve kutu Blender'daki gibi baş harfleri büyük yazılır (Build Tet Mesh, Look Through Camera); satır ve ipucu cümle düzenindedir. İngiliz yazımı: colour, centre, neighbour. Yüzde İngilizcede "90%", Türkçede "%90". İngilizce satır sağ paneli en dar genişliğinin ötesine itmez (kitaplığın çizilen metin testi denetler).
- **Yazım** (`lang.rs`). `Lang` süreç boyunca tek değerdir (atomik; her iş parçacığı okur): metinler iki dilde yan yana yazılır, `t!("English", "Türkçe")` ve biçimli olanı `tf!(…)`; sabitler `Text`'tir. Eksik çeviri derlenmez; dış bağımlılık yoktur (K8). `tf!`'in İngilizce metninde tek başına 1'den sonraki ad tekildir ("1 node", "1 visible part"; `agree`, adlar `NOUNS`'ta); sayıya uyan fiil yerinde seçilir ("1 part was flipped"). Türkçede sayıdan sonra ad zaten tekildir. Yeni metin iki dilde yazılır.
- **Sınama.** Kitaplığın ve öbür test dosyalarının testleri İngilizce koşar ve İngilizce satırları bekler; dil süreç boyunca tek değer olduğu için Türkçeye geçiş kendi test dosyasındadır (`tests/language.rs`): bölüm adları, sahnenin üstündeki satır ve bir çekirdek satırı Türkçe, seçimler aynı.
- **Terimler.** Aynı kavram her yerde aynı sözcükle çevrilir:

| Türkçe | İngilizce |
|---|---|
| tet ağı; Tet ağını kur | tet mesh; Build Tet Mesh |
| Görüş, Hareket, Araçlar (gruplar) | View, Motion, Tools |
| Görünüm; Kamera görüşü; Yapay zekâ görüşü | Display; Camera View; AI View |
| Kesişim yarığı; yarık, yarıklı; zarf | Intersection Gap; gap, gapped; envelope |
| Kurma; Denetim; İstatistik | Build; Audit; Statistics |
| Uyarılar ve bildirimler | Warnings and Notifications |
| köşe gözü; gezer göz; serbest göz | vertex eye; roaming eye; free eye |
| Serbest; Z-buffer gezer; Tet kamerası; Kameradan bak | Free; Z-buffer Roam; Tet Camera; Look Through Camera |
| görünen parça; halka; silüet; iz; tanık ışını; taşkın; aday | visible part; ring; silhouette; trace; witness ray; flood; candidate |
| hücre; zar; hayalet demet; devir; aktarım | cell; membrane; ghost bundle; hand-over; transfer |
| örtüşme; ret; adım; dinlenme pozu; güncelleme kipi | overlap; refused; step; rest pose; update mode |
| dolu; içi boş; grup; parça; düğüm; yönü çevrilen | solid; hollow; group; part; node; flipped |
| ayrık; zeminli; gömülü; karolu | apart; floored; sunk; tiled (zeminli düzen: grounded) |
| Karışık cisimler; içbükey; tohum | Mixed bodies; concave; seed |
| okuyan model; çok düzeyli; basamak; eşik | reading model; multi-level; tier; threshold |
| çekirdek; çizim verisi; kare/s | core; draw data; fps |
| ek nokta; kendiliğinden | Steiner points; present |
| parça (nesnenin raporunda; glb grubunda) | facet; part |
| Arayüz; Dil | Interface; Language |
