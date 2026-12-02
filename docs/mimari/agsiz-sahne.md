# Ağsız sahne: tet ağının düğmeyle kurulması

Tür S (K104; T1.38 uyguladı, `arsiv/gorevler/T1.38.md`). Kişinin penceresinde yeni bir sahne ağsız açılır: nesneler ön işlemden geçer, çizilir, listelenir ve izlenir. Tet ağını "Tet ağını kur" düğmesi kurar; pencerenin kendi açılış şehri ağıyla açılır (K137, `paneller.md` "6."). Bu belge iki hâli, ağsız sahnenin verisini, düğmeyi, ağsızken panelleri, kameraları, yapay zekâ görüşünü, sayıları ve zarf uyarısını (T1.37'den; K103) anlatır. Bugünkü yükleme `glb-ve-nesneler.md` "2.", "3."te, şehir `hucreli-oturum.md`'de, karışık cisimler `yapay-zeka-gorusu.md` "7."dedir; görev bitince onlar yeni yolu yazar.

## 1. Dayanak

- **Süre ağdadır.** Ağacın bütününün ayrılması 193 ms, 16.000 yaprağın ağı 39 s ve 425 MB'dir (`girdi-parcalari.md` "7."). Büyük girdiyi görmek için ağ beklenmemelidir.
- **Ön işlem ayrıdır.** `surface::prepare_scene` eşlemeyi bütün konumlardan kurar (K14), her nesneyi ızgaraya oturtur ve yüzey kurallarını sınar; ağa dokunmaz. `World::add_objects` aynı ön işlemi yapar, sonra kesişimleri bulur ve nesneleri yerleştirir.
- **Modelin girdisi yüzeylerdir.** Yüz modeli nesnelerin yüz parçalarını ve üçgenlerini alır (`infer::scene_faces_of`); ağ istemez. Kesin görüş, fark ve ölçü tet kamerasınındır, ağ ister.

## 2. İki hâl

- **Ağsız.** Sahnenin nesneleri ön işlemden geçmiştir; ağ, kesişimler ve kabuklar yoktur. Yeni sahne bu hâlde açılır: glb açma (Sahne paneli, örnek, yol, bırakılan dosya), şehir, karışık cisimler.
- **Ağlı.** "Tet ağını kur" ağı kurmuştur. Ağ canlıdır: ekleme, çıkarma, Dolu, Zarf w, Kesişim yarığı ve hareket bugünkü gibi artımlıdır (K62). Ağı kaldıran düğme yoktur; yeni sahne yine ağsız açılır.
- **Hep ağlı olanlar.** Hareket dizisi ve Sahne'nin nokta sahneleri ağın kendisidir; ağlı ya da boş sahnede bugünkü gibi hemen kurulur. Hareket dizisi ağsız sahneyi bitirir (yeni sahnedir). Nokta sahnesi o sahnenin ağına kurulur: ağsız sahnede "Kur"u kapalıdır.
- **Sahnenin üstündeki satır** (`paneller.md` "5.") ağsız hâlde gözün yerine "tet ağı kurulmadı" yazar; pencere serbest kameradadır.
- **Sahnenin numarası.** Ağsız açılış yeni sahnedir; kurma değildir: panellerin seçimleri (Nesneler'in grubu, listenin açık grupları) kurmadan sonra da durur.

## 3. Ağsız sahnenin verisi

- **Yer.** Çekirdek iş parçacığındadır, oturumun yanında (`bare.rs`, `worker.rs`): yüklemeler sırasıyla (ilk yük ve eklenen dosyalar; glb'nin parçaları ve düğümleri), her girdinin ön işlemi (`Prepared`: rapor ve yüzey ya da ret), eşleme, gruplar ve renkler (`NodeGroup`), sahnenin kaynağı (`labels::SceneSource`). Kimlikler ağdaki gibidir: kabul edilen girdiler yükleme sırasıyla numaralanır.
- **Oturumun dünyası** ağsız açılışta yüklemenin ilk çağrısının bıraktığı gibidir: glb'de nesneler silinir (sahne noktaları kalır), şehirde ve karışık cisimlerde tohumun yeni dünyası. Eski sahnenin ağı bellekte kalmaz.
- **Eşleme kurmanınkidir** (`bare::prepare_load`). Ağsız sahnenin eşlemesi, eşlemesiz bir dünyanın aynı yükte kurduğu eşlemedir: ön işlemin kabul ettiği bütün girdilerin konumları (K14); reddedilen girdi çıkınca eşleme yeniden kurulur (`World::add_objects` gibi). Hücreli şehrin dünyalarının kutusu (`set_frame`) bütün nesnelerinkidir; şehirde ön işlem reddi olmadıkça ikisi aynıdır. Bu yüzden ağsız yüzeyler, aynı nesnelerin ağlı sahnedeki ön işlem yüzeyleriyle bit düzeyinde aynıdır (`bare.rs`'in testi dünyanınkiyle karşılaştırır). Yerleşmede reddedilen ve kutunun ucunda duran bir nesne ağlı sahnenin eşlemesini değiştirebilir; ağsız sahne bunu bilemez.
- **Geometri çekirdektedir** (K6). Eşlemeyi ve yüzeyleri çekirdeğin `SceneMap::from_points`'i ve `prepare`'i kurar (`prepare_scene`'in adımları); görüntüleyici yalnız sonuçlarını tutar.
- **Ekleme.** Ağsız sahneye Nesneler'den eklenen glb'nin parçaları ağsız sahnenin eşlemesiyle hazırlanır; küpün dışına düşen `cerceve-disi` ile reddedilir (ağlı eklemenin kuralı). Ekleme yeni sahne değildir.
- **Çift ön işlem.** Düğme girdileri dünyaya verir, dünya ön işlemi yeniden yapar. Ölçüm "10."dadır.

## 4. "Tet ağını kur"

- **Yeri ve sözcükleri** (kullanıcı, 2026-11-29). Sağ panelin en üstünde, iş satırının altında, bölümlerin üstünde sabit bir şerit; her grupta görünür. Ağsızken: "Tet ağı kurulmadı", sayılar ("8."), "Tet ağını kur" düğmesi; çekirdek çalışırken "Tet ağı kuruluyor…" ve düğme kapalı. Ağlıyken tek satır: "Tet ağı kurulu · N tet".
- **Çağrılar bugünkü yüklemelerinindir** (`worker.rs` `build_mesh`). İlk yük bugünkü yolundan geçer: glb `open_glb` (nesneleri silme, panelin yarığı nesnelerden önce, baştan kurma kipi, tek `add_objects`, sahne noktaları, panelin güncelleme kipi), şehir `load_city` (`measure::setup_requests`, kurma anında Şehir'de seçili hücreler), karışık cisimler `load_clutter` (`measure::objects_requests`). Ağsız sahneye eklenen her dosya ardından Nesneler'in ağa eklemesiyle (`add_parts`) girer. Zincir, aynı komutların ağı hemen kuran bir pencerede verdiği zincirdir; eklenen dosyalar ilk yükün çağrısına katılmaz: katılsaydı dünyanın eşlemesi ilk yükün değil hepsinin olurdu.
- **Kesişim yarığı** ağsız sahnede seçilir, ağa dokunmaz: satırı "<kip>; tet ağı kurulunca uygulanır" yazar, kurma onu nesnelerden önce verir (K54).
- **Ağ aynıdır.** Düğmenin ağı, aynı girdilerin bugünkü yüklemesinin ağıdır; ağ özeti `tests/same_mesh.rs`'te sınanır (glb ve eklenen dosya, yapraklar, tek ve iki hücreli şehir, karışık cisimler; zarf w = 0,1), sabit dosyalar değişmez (K4, K10).
- **Çizim beklemez.** Kurma çekirdek iş parçacığındadır; çizim karesi onu beklemez (K7). Satır işi yazar.
- **Kurmadan sonra** kayıt ve satırlar bugünkü yüklemeninkilerdir: ret, yönü çevrilen parçalar, ağ dışı nesneler, uyarılar (`glb-ve-nesneler.md` "2."). Ağsız açılışın kaydı yalnız ön işleminkidir.
- **Seçimler değişmez.** Kurma panellerde seçilenleri kendiliğinden değiştirmez (kullanıcının tercihi). 400'den çok nesneli şehirde sürekli yenilemenin kapanması bugünkü kuraldır (`kabuk.md` "5."), kurmada uygulanır.

## 5. Ağsızken paneller

| Bölüm | Ağsızken |
|---|---|
| Tet ağı şeridi (bölümlerin üstü) | Düğme ve sayılar ("4.", "8.") |
| Sahne, Şehir | Açar: "Şehri oluştur", karışık cisimlerin "Oluştur"u, glb'nin "Aç"ı; nokta sahnesinin "Kur"u kapalı ("2.") |
| Kesişim yarığı | Seçilir; kurmada kullanılır, zarf uyarısını yeniler |
| Nesneler | Ekler, listeler (ön işlem raporu, yerleşme satırı yok) ve grubu ve parçayı seçer; Dolu, Zarf w, "Nesneyi çıkar" kapalı |
| Görünüm | Yalnız "Nesne yüzeyleri" çizilir; ağ katmanları seçili kalır, çizilmez |
| Kamera görüşü, Hareket, Kurma, Denetim, İstatistik | Kapalı; satırı "Tet ağı kurulmadı: panelin üstündeki "Tet ağını kur" ile kurulur." |
| Hareket dizisi | Diziyi yükler (yeni sahne); adımı dizi yokken bugünkü gibi kapalı |
| Yapay zekâ görüşü | Model görüşü açık; kesin görüş, fark ve ölçü kapalı ("7.") |

- **Kapalı bölüm seçimlerini tutar.** Kapalı denetimlerin değerleri değişmez; ağ kurulunca olduğu gibi geçerlidir. Panellerin penceresiz testi bunu sınar.
- **Kameradan bakış** seçili kalır; ağsızken pencere serbest kameradadır, gezer gözün tuşları tet kamerasını sürmez.
- **Ağ isteyen işler** (Nesneler'de çıkarma, Dolu, Zarf w) ağsız sahnede kapalıdır ("10."). Betikten ya da testten gelen ağ isteyen komut reddedilir, kayıt "<iş>: tet ağı kurulmadı" yazar, sahne değişmez.

## 6. Kameralar

Pencerenin kamerası üç türdür. Seçici (kullanıcı, 2026-11-29) Blender'ın 3B görünümünün üst şeridi gibidir: sahnenin sol üstünde, panellerin örtmediği alanda üç düğme, [Serbest] [Z-buffer gezer] [Tet kamerası]; paneller gizliyken de görünür. Kamera görüşü'ndeki "Kameradan bak" düğmesi kalır, aynı seçimi değiştirir; ağsızken "Tet kamerası" kapalıdır, ipucu "Tet ağı kurulmadı". Tet kamerasının göz türü (köşe gözü, gezer göz; `paneller.md` "3.") ayrı bir seçimdir ve ağ ister.

- **Serbest kamera** bugünkü yörüngedir (`orbit.rs`): fareyle sahnenin çevresinde döner, katmanlar bugünkü gibi çizilir.
- **Z-buffer'lı gezer kamera** (T1.38b). Küp ve yüzeyler çizilir; yüzeyler opak ve derinlik tamponuyla, yüz başına tonla ve ışıkla: model görüşünün boru hattıdır (`vs_model`), bütün yüzler listede (`gpu.rs` `Solid`; model yüklü olmasa da). Öbür katmanlar seçili kalır, çizilmez. Yüzler çekirdeğin modele verdiği yüzlerdir (`Fill::model`): ağsız sahnede ön işlem yüzeyleri, ağlıda temsiller. Gezer gözün denetimleriyle yürür: W, S, A, D, E ya da Boşluk, Q ya da C, Shift; sağ tuş basılıyken fare bakar, sahneye tıklama fareyi yakalar, Esc bırakır; tekerlek kendi hızını değiştirir (`roam.rs`). Göz pencerenindir: çekirdeğe gitmez, ağda aranmaz, duvardan geçer. İlk seçildiğinde pencerenin o anki kamerasının yerinden ve yönünden başlar, sonra bırakıldığı yerde kalır; dikey açısı Kamera görüşü'nün görüş açısıdır (60°, modelin eğitimindeki; T1.38c). Ağlı ve ağsız sahnede çalışır. Sahnenin üstündeki satır "z-buffer gezer x, y, z" yazar.
- **Seçim tektir.** "Tet kamerası" Kamera görüşü'nün "Kameradan bak"ıdır; biri seçilince öbür tür bırakılır. "Sığdır" serbest kamerayı seçer. Tür değişince öbür panellerin seçimleri değişmez (`panels.rs`'in testi).
- **Kameradan bak** tet kamerasının gözündendir, ağ ister (`kabuk.md` "6.").
- **Görüntüleme.** Z-buffer pencerenin çizimidir; tet kamerasının görüşü değildir ve onun yerine geçmez (K22, K28, K104).
- **Kare.** Çizim karesi saniyede en az 60'tır (K7). Ölçüldü (T1.38b; 2026-11-29, dikey eşlemesiz, 200 karenin aralıkları): standart sahnede (gömülü 200 kutu, w = 0,1) ortanca 0,47 ms, en uzun 0,81 ms; ağsız ağaçta (531.360 üçgen) ortanca 0,57 ms, en uzun 1,10 ms. Tampon kartın sınırını aşarsa bugünkü kural geçerlidir: sığmayan katman çizilmez (`buyuk-sehir.md` "3.").

## 7. Yapay zekâ görüşü ağsız sahnede

- **Sorgunun kamerası** (T1.38c). Ağsız sahnede z-buffer'lı gezer kameradır; ağlı sahnede bugünkü gibi tet kamerasıdır (`yapay-zeka-gorusu.md` "3."; K81, K104). Z-buffer'lı kameradan bakarken pencere modelin kamerasından bakar: eğitimin çerçevesi (16:9) tet kamerasındaki gibi çizilir, listelenmeyen yüzler çizilmez. Serbest kamerayla bakarken sorgu z-buffer'lı kameranın son duruşuyla yapılır; frustumu dışarıdan, gözden görüntünün köşelerine 0,15 birimlik dört ışın ve kenarlarıyla çizilir (`gpu.rs` `frustum_lines`, görüntüleme dönüşümü). Kamera hiç yerleşmediyse sorgu yoktur, satır söyler.
- **Yüzler** ağsız sahnenin ön işlem yüzeyleridir (`infer::scene_faces`; ağlı sahne `scene_faces_of` ile aynı işlevi temsillerle çağırır). Ağlı sahnede kesişim ve kabuk yüzeyleri değiştirebilir (`World::representation`). Ayrık, zeminli şehirde nesneler birbirine değmez, yüzler aynıdır: `tests/bare.rs` 100 kutuda yarık kapalı, w = 0,01 ve w = 0,1'de yüzleri bit düzeyinde aynı bulur. Ölçüldü (T1.38c; 2026-11-29): kaydın (`--export-labels`, varsayılan sahne) 150. karesinin pozunda ağlı sahnenin tet kamerası ve ağsız sahnenin z-buffer'lı kamerası aynı kamerayla sorar (`--record-pose` ile `--eye-at` ve `--zbuffer-at`), `yuz-o1` (85 aday, 57 yüz) ve `temel-yerel-32` (85 aday, 39 yüz) listeleri aynıdır (betiğin listesinin karması). Değen ya da örtüşen nesnelerde fark olabilir: ağsız sahnede satır bunu her zaman yazar.
- **Kapalı kipler.** Kesin görüş, fark ve ölçü ağ ister; seçiliyse kip seçili kalır, sorgu yapılmaz, satır nedenini yazar.
- **Eğitimin dışı** (`ai::outside_training`) aynıdır. Ağsız sahnede "Duvardan geç" maddesinin yerine göz bir cismin içindeyse uyarı yazılır: paneller z-buffer'lı kameranın yerini çekirdek iş parçacığına bildirir (`Command::Inside`, biri bitmeden öbürü gitmez), o da ağsız sahnenin girdileriyle `labels::inside_among`'i sorar (`inside_an_object`'in sınaması, dinlenme pozunda).

## 8. Sayılar ve zarf uyarısı

T1.37'nin işidir (K103); K104 onayı kaldırdı.

- **Sayılar.** Şeritte kurmadan önce düğüm (grup), nesne (parça), ret ve üçgen sayısı görünür. Sahne boyunu (20 bin üçgen; K7) aşan sahnede sayılar sarıdır ve "sahne boyunun (20 bin üçgen) üstünde" yazar; düğme ikinci kez sormaz.
- **Zarf uyarısı** (`bare::Envelope`, `objects::envelope_text`). Kural T1.35'in ölçümlerindendir (`girdi-parcalari.md` "7."): ağ dışı kalan yapraklar önceki yapraklardan en çok 2,06 w uzaktaydı. Kabul edilen açık parçanın sınır kutusunun en uzun kenarı 2w'yi aşmıyorsa parça zarftan küçüktür. Zarflı kipte açık parçaların yarıdan çoğu küçükse uyarı yazılır. Önerilen w, açık parçaların en uzun kenarının %10'luk dilimindeki değerin 2√3'e bölümüdür (zarfın bir noktayı kesebileceği en uzak yer), tek anlamlı basamağa aşağı yuvarlanır. Yaprak örneğinde w = 0,1'de 96 parçanın 92'si küçüktür, öneri 0,01'dir (T1.35: orada ağ dışı yok); w = 0,01'de uyarı yoktur. Uyarı şeritte sabit yükseklikli alanda ve kayıttadır; açılışta, eklemede ve Kesişim yarığı seçilince yenilenir; seçim kendiliğinden değişmez.
- **Kurmadan sonra** ağ dışı nesnelerin sayısı bugünkü gibi kayda ve satıra yazılır.

## 9. Betik ve aynı ağ

- **Betik ağı hemen kurar** (K104): `--shot`, `--measure-frame`, `--measure-sequence`, `--export-labels`, eğitim verisi ve öbür başsız kipler (`docs/test-ve-dogrulama.md` "1."). Çıktıları değişmez.
- **Kişinin penceresi.** `--glb`, `--city`, `--clutter` betiksiz verilince sahne ağsız açılır.
- **Ağsız karenin yakalanması.** `--no-mesh` betiği ağsız açar: kare, düğme, sayılar yakalanır. `--zbuffer` pencereyi z-buffer'lı kamerayla açar (serbest kameranın yerinden), `--zbuffer-at x,y,z` ve `--zbuffer-look yaw,pitch` yerini ve yönünü verir; standart sahnede ve ağsız ağaçta yakalandı (T1.38b).
- **Aynı ağ denetimi** (`tests/same_mesh.rs`). Ağsız açılış, ekleme ve düğme zinciri, aynı komutların ağı hemen kuran çekirdek iş parçacığındaki zinciriyle aynı ağ özetini verir; o zincirin kâhini aynı çağrıların `World`'e doğrudan verilmesidir. Kurmadan sonra eklenen dosya bugünkü yoldan girer.
- **Öbür testler.** `bare.rs`'in birim testleri: eşleme ve yüzeyler aynı girdileri alan dünyanınkidir (bozuk girdi, kutunun ucundaki boş yüzey, küp dışındaki ekleme dahil); kimlikler yükleme sırasıyladır. `tests/bare.rs`: yapraklar ağsız açılır (sayılar, satır, kayıt, yalnız yüzey dizileri ve modelin yüzleri, yerleşmesiz liste), ağ isteyen komut reddedilir, düğme ağı kurar ve sahnenin numarası kalır; ekleme sahnenin eşlemesiyle hazırlanır, küp dışındaki reddedilir; şehir ağsız açılır, hareket dizisi ağsız sahneyi bitirir. `panels.rs`: ağsızken bölümler bütün gruplarda komut göndermez ve seçimlerini tutar; sahnenin üstündeki satır.
- **Betiklerin çıktıları** (T1.38a; 2026-11-29): `--glb --shot` (yapraklar, w = 0,1), `--city --measured-eye --compare`, `--measure-frame` ve `--export-labels` HEAD'in ikilisininkiyle aynıdır (süreler dışında).

## 10. Açık noktalar

- **Çift ön işlem ve ağacın açılışı** (ölçüldü, T1.38a; 2026-11-29, ölçüm makinesi, release, `--no-mesh --glb … --shot`, iki koşu). B-19'un ağacı (105 düğüm, 245.759 parça, 531.360 üçgen) ağsız açılır: açılış (okuma, parçalara ayırma, ön işlem) 0,97–0,98 s, bunun ön işlemi 0,75–0,76 s; betiğin bütünü pencereyle 2,7 s; tepe çalışma belleği 700 MB (küçük bir glb ile pencerenin kendisi 230 MB). Kare saniyede 60'tır (dikey eşleme). Düğmenin ikinci ön işlemi bu 0,75 s'dir; ağın kurulması dakikalardır (K103): belirgin değildir, hazırlanmış girdiyi alan bir yol önerilmedi. Bütün ağaçta "Tet ağını kur" koşulmadı.
- **Ağsız sahnede çıkarma, Dolu, Zarf w.** Kimlik sırası ve aynı ağ için tanım ister; ilk alt görevde kapalıdır, gerekirse sorulur.
- **Düğmelerin adları** (kullanıcı, 2026-11-29). "Şehri kur" "Şehri oluştur", karışık cisimlerin "Kur"u "Oluştur" oldu; "kur" sözcüğü yalnız "Tet ağını kur"da ve ağı hemen kuran nokta sahnesinde kalır.
- **Hücreli şehir** ağsız sahnede tek dünya gibi çizilir; hücreler kurmada oluşur.
