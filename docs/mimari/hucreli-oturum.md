# Hücreli oturum: sahne hücrelerinin görüntüleyiciye bağlanması (H5)

Tür S (K4, K6, K7, K12, K14, K21, K25, K26). Sahne hücrelerinin (`sahne-hucreleri.md`) görüntüleyicide koşması: hücre dünyalarının iş parçacıkları, oturumun istekleri, Şehir paneli, çekirdek iş parçacığının satırları. Görevi T1.7'dir (bitti; `arsiv/gorevler/T1.7.md`): T1.7a ("1."–"5."), T1.7b (çizim verisi, "6."), T1.7c1 (görüş, "7."), T1.7c2 (paneller, "8."), T1.7d (ölçüm, "9."). Hücre katmanı T1.12'dir ("10."; `arsiv/gorevler/T1.12.md`). Hücre başına ve yalnız değişen hücrenin çizim verisi T1.15'tir ("6."; `arsiv/gorevler/T1.15.md`). Defterin kendisi, üyelik, aktarım ve zardan geçen görüş `sahne-hucreleri.md`'dedir; hücrelerin havuzda zamanlanması ve yüke göre bölme `hucre-zamanlama.md`'dedir (T1.8); burada yazılmaz.

## 1. İş parçacıkları ve dünyaların sahibi

- **Dünyaların sahibi çekirdek iş parçacığıdır** (K21; `rust/tetra-viewer/src/sectors.rs`). Defter de oradadır: plan ve birleştirme orada sıralı koşar (`sahne-hucreleri.md` "4.").
- **Hücreler oturumun havuzunda koşar** (T1.8a; `hucre-zamanlama.md` "2."): görüşün işçileridir, çekirdek iş parçacığı onlardan biridir. Hücrenin kendi iş parçacığı yoktur.
- **Dünya taşınır, ödünç verilmez.** Bir planı uygulamak için her hücrenin dünyası emirleriyle birlikte bir birimdir; onu alan iş parçacığı raporla birlikte geri verir. Aynı anda en çok havuz kadar hücre çalışır; son dünya dönünce adım biter (bariyer). `unsafe` gerekmez (K14).
- **Kareler arasında bütün dünyalar çekirdek iş parçacığındadır.** Tek dünya gibi orada okunur: çizim verisi (T1.7b), görüş ve sayılar (T1.7c).
- **Emri olmayan hücre** o karede çekirdek iş parçacığında kalır, birim üretmez. Raporu boştur; defter onu çalışmamış sayar.
- **Bir dünya 3,8 KB'tır.** Karede iki kez değeriyle taşınır; kutuya alınmaz.
- **Belirlenimcilik** (K4). Hücrenin çağrı dizisi kendi emirleridir. Hücrelerin ağ özetleri, aynı planların bu iş parçacığında sırayla uygulanmasınınkiyle aynıdır (sınandı, "5.").
- **Panik** (K12). Hücrenin birimindeki panik release derlemesinde süreci kapatır; kanca önce kaydı yazar (`thread: pool-1`, ileti, son komutlar; `--panic-test-cell` ile denendi). Geri saran derlemede havuz paniği turdan sonra çekirdek iş parçacığında yeniden kaldırır; yakalama dünyayı yeniden kurar (`kabuk.md` "7.").

## 2. Oturumun istekleri

- **Yeni sahne** (`Request::NewSectors`). Tohum, dünya kutusu, bölme, giriş ve çıkış uzaklığı ve denge eşiklerini alır (`Ledger::new`, `Ledger::set_balance`; Şehir paneli `Balance::STEPS` verir, T1.8b). Her hücre o tohumun yeni dünyasıdır. Oturumun kendi dünyası da o tohumun boş dünyasıdır ve hücreli sahne sürdükçe boş kalır.
- **Hücrelerin taşıdıkları:**
  - `AddObject` ve `AddObjects` defterin yüklemesidir; kimlikler tek dünyanınkidir.
  - `SetPoses` defterin adımıdır. Defterin reddettiği adım tek dünyanın reddidir (kural ve ileti) ve hiçbir şeyi değiştirmez.
  - `SetMode` bütün hücrelere gider.
  - Yarık kipi zarfla (`SetGap` düzey 0 ve w) ya da kapalı; nesne başına zarf genişliği (`SetGapWidth`). Defter kipi ve genişlikleri tutar, her hücreye, kurulan hücreye ve giren nesneye verir (T1.14; `sahne-hucreleri.md` "5.").
  - `View` zarlardan geçen görüştür ("7."); bütün olarak alınır, evreleri (`view_until`) reddedilir.
  - Ölçüm kancası (`FailNextStep`) nesneyi tutan her hücreye gider ("8.").
- **Reddedilenler** (`hucre-kapsam`; ağ değişmez):
  - nesne çıkarma, dolu işareti, yarığın düzeyleri (K32);
  - sahne noktaları, kurma, ileri adım ve çevirmeler;
  - çerçeve.

  Defter bunları bilmez (`sahne-hucreleri.md` "11." 5).
- **Biten sahne.** `NewWorld` hücreli sahneyi bitirir. `ClearObjects` de bitirir: geriye tohumun boş dünyası kalır.
- **Ayrılma** (`hucre-plani`). Hücre planın dediğini yapmazsa (bir emri reddedilir ya da eklemesi başka kimlik verirse) hücreler defterden ayrılmıştır. Sonraki her istek aynı hatayla reddedilir; sahne yeniden yüklenir.
- **Panik kancası** (`Request::PanicInCell`): testlerin ve `--panic-test-cell`'in.

## 3. Şehir paneli

- **Hücre seçimi.** Panel 1, 2, 4, 6 ve 12 hücre sunar. Bunlar ölçümlerin bölmeleridir: 1×1, 2×1, 2×2, 3×2, 4×3 (`sahne-hucreleri.md` "9."). 1 tek dünyadır ve varsayılandır; yolu değişmez.
- **Seçim sonraki şehre uygulanır.** Seçim değişince panel çekirdek iş parçacığına bildirir (`Command::Cells`); "Şehri kur" seçili hücrelerle yükler. Seçim panikten sonra da kalır.
- **Bölme.** Zarlar üretecin iki yatay ekseni boyuncadır: y yukarıyken dünyanın x ve z'si. Dilimler, nesnelerin dinlenme konumlarının kutusunu eşit böler. Adımlar bu bölmeye zar ekler ve ekledikleri zarları kaldırır (T1.8b; `hucre-zamanlama.md` "3.").
- **Dünya kutusu da o kutudur.** Tek dünya aynı nesnelerden aynı eşlemeyi kurar (K14; sınandı).
- **Uzaklıklar.** Giriş 0,5, çıkış 2'dir: kâhinin ve ölçümlerin seçimi.
- **Satır** kabul ve retten sonra hücre sayısını ve birden çok hücrede tutulan nesne sayısını yazar. 49 kutuda 2×2 zarlar orta sütunun ve satırın içinden geçer: 12 nesne iki hücrededir.

## 4. Çekirdek iş parçacığında

- **Hücrelerde çalışanlar.**
  - Şehir yükleme.
  - Adım: Hareket panelinin komutu, kaydırıcılar ve "Oynat". Oynatmanın çemberi defterin eşlemesinden ve nesnenin dönme merkezinden kurulur.
  - glb ekleme.
  - Güncelleme kipi.
- **Adımın sonuç satırı.** Adım numarası, süre ve ortalama, ağ dışı nesneler tek dünyadaki gibidir. Yol, hücrelerin yollarının en uzağıdır (yerelden baştana). Sonuna emri olan hücreler ve aktarımlar eklenir: "· 3/4 hücre · aktarım: 2 giriş, 1 çıkış".
- **Örtüşme satırı ve kayıt.** Defterin birleşen örtüşmeleri, olayları ve ağ dışı nesneleri tek dünyanın sözcükleriyle yazılır. Adlar defterden gelir.
- **Nesneler listesi, Denetim, İstatistik** hücrelerdendir ("8.").
- **Tek dünyaya dönenler.** Hareket dizisi ve Sahne panelinin glb açması yeni sahnedir ve tek dünyada yüklenir: dizinin sahne noktaları ve baştan kurma kipi vardır, defter bunları bilmez.
- **Yarık.** Kesişim yarığı bölümünün zarfı ve Nesneler panelinin "Zarf w"si hücrelere gider; satırlar yarıklı nesneleri tek dünyanın sözcükleriyle sayar (yarıklılar evlerinden).
- **Reddedilenler.** Nesne çıkarma, dolu işareti ve yarığın düzeyleri satırında `hucre-kapsam` yazar. Reddedilen yarık seçimi Kesişim yarığı bölümünde seçicinin altında kalır; seçim kendiliğinden değişmez, yeni sahne ya da kabul edilen seçim onu kaldırır (T1.14c).
- **Görüş** hücrelerdedir ("7.").
- **Durum.**
  - Tet ve köşe sayıları hücrelerinkinin toplamıdır.
  - Ağın sürümü hücrelerin sürümlerinin toplamıdır.
  - Ağ özeti, hücre özetlerinin hücre sırasıyla özetidir (FNV-1a).
- **Çizim** hücrelerin ağlarındandır ("6.").

## 5. Sınama

- **Oturum** (`rust/tetra-viewer/tests/sectors.rs`). 49 kutuluk ayrık şehir y yukarı yüklenir, 2×2 ve 3×2 hücrede. Tek dünyayla aynı 62 adımı atar:
  - ortadaki nesne döner;
  - bir kutu çatıların üstünde x ve z boyunca zarlardan geçip döner;
  - iki kutu orta sütunun üstünde birbirinin içinden geçer.

  Her adımdan sonra şunlar tek dünyanınkidir: her kopyanın temsili, örtüşmeler, temaslar, ağ dışı nesneler ve olaylar. Değişiklikler yereldir. 2×2'de 8 giriş, 8 çıkış, 1 yeniden ekleme ve 2 olay olur. Hücre özetleri aynı planların bu iş parçacığında sırayla uygulanmasınınkidir.
- **Ret ve bitiş** (aynı dosya). Reddedilen istekler ağı değiştirmez. Defterin reddettiği adım tek dünyanınkidir. Baştan kurma kipi bütün hücrelere gider. Eklenen nesne sıradaki kimliği alır. `ClearObjects` ve `NewWorld` sahneyi bitirir.
- **Çekirdek iş parçacığı** (`tests/worker.rs`).
  - Şehir 2×2 hücreye yüklenir. Satırı, listesi ve özeti bu iş parçacığındaki oturumunkidir.
  - Adım ve kaydırıcılar satırı yazar; zardan geçen kutu aktarımı yazar; oynatma çalışır.
  - Reddedilenler satırlara düşer ve ağı değiştirmez.
  - Dizi ve tek hücreli şehir tek dünyaya döner.
  - Hücrenin paniği yakalanır ve dünya yeniden kurulur.

## 6. Çizim verisi (T1.7b)

- **Biçim aynıdır** (`draw.rs` `sectors_draw`). Hücreli sahnenin çizim verisi tek dünyanınkinin dizileridir; ana iş parçacığı ve GPU değişmez. Çekirdek iş parçacığı hücreli sahnede onu doldurur.
- **Hücre başına** (T1.15; `sectors_draw_on`). Her hücrenin ağ dizileri kendi numaralarıyla bir parçadır (`cell_piece`). Parçalar ve yüzeyler görüşün havuzunda birer birimdir, büyüğü önce (K26). Çekirdek iş parçacığı parçaları hücre sırasıyla, numaraları kaydırarak art arda koyar: sözcükler iş parçacıklarına bağlı değildir (K4). `sectors_draw` aynı işi tek iş parçacığında, saklamadan yapar; kâhinin yoludur.
- **Yalnız değişen hücre** (T1.15; `KeptPieces`). Parça şu anahtarla saklanır: hücrenin damgası (`Sectors::stamp`; yeni dünyada ve bölme değişince yenilenir), ağın sürümü, alt kutusu, istenen diziler, hücrenin genel kimlikleri ve evleri. Anahtarı değişmeyen hücre yeniden doldurulmaz; nesnenin evi değişince anahtar değişir. Yüzeyler her doldurmada yazılır.
- **Ağın dizileri hücre hücre art arda gelir.** Bir hücrenin köşe numaraları önceki hücrelerin köşe sayısı kadar kayar. Konumlar ve köşe bayrakları her hücrenin bütün köşeleridir.
- **Tetler** nesne olarak çizilmez; kenarları çizilir. Her hücrenin ağı bütün küpü döşer (`sahne-hucreleri.md` "2."). Bir hücre, köşelerinin ağırlık merkezi alt kutusunda olan tetlerinin kenarlarını çizer; zarın üstündeki merkez küçük numaralı hücrenindir. Her yer bir kez, tek bir ağdan çizilir; zarlarda iki ağın tetleri dişli birleşir. Karar çekirdektedir ve tamsayıdır: dört köşenin toplamı zarın dört katıyla karşılaştırılır; derin köşe, çizim verisinin koyduğu ızgara noktasıyla sayılır (`GridSplit::cell_of_tet`; K6). Parça her tetin hücresini bir kez bulur.
- **Kenarlar** çizilen tetlerin kenarlarıdır; derecesi hücrenin ağındaki tet sayısıdır. Kenarın anahtarı tek sözcüktür: küçük köşe, büyük köşe ve çizilen tetin bayrağı.
- **İşaretli yüzler ve ağdaki kısıt kenarları** nesnenin evinin ağındandır. Bir nesnenin hepsi tek bir ağdan, bir kez çizilir. Nesne genel kimlikle yazılır; yüz numarası evin ağınındır. Kısıt kenarının nesnesi ilk kanadının nesnesidir.
- **Yüzeyler tek dünyanınkidir.** Temsiller, kısıt kenarları ve ağ dışı nesneler her nesne için bir kez, evinin dünyasından ve genel kimlik sırasıyla yazılır (`draw.rs` `Source`). Ortak yüzü ilk sahibi çizer. Yarıklı nesnenin kabuğu evinin ağından, parçalarıyla çizilir (T1.14).
- **Sayılar.** Tet sayısı ve ağın sürümü durum satırınınkidir: hücrelerinkinin toplamı.
- **Sınanan** (`rust/tetra-viewer/tests/sectors.rs` `a_city_in_cells_draws_what_the_single_world_draws`). 49 kutuluk şehir 2×2 ve 3×2 hücrede, yüklenince ve gezintinin her yedinci adımında (kutu zarların üstünden geçer, iki kutu birbirinin içinden geçer):
  - yüzey dizileri tek dünyanınkilerle sözcük sözcük aynıdır;
  - ağın her dizisi, hücrelerin kendi çizim verisinin (`mesh_draw`; kâhini çekirdeğin paketleri) kaydırılmış ve seçilmiş hâlidir;
  - işaretli yüzü olan nesneler tek dünyanınkilerdir.

  Tetin hücresi çekirdeğin birim testindedir (`sectors.rs` `a_tet_is_drawn_by_the_cell_of_its_centroid`).
- **Saklanan parçalar sınanır** (T1.15; `check_kept`). Havuzda saklanan parçalarla doldurma, tek iş parçacığında baştan doldurmayla sözcük sözcük aynıdır: ayrık 49 kutu her adımda (istenen diziler bir adımda değişir), standart sahne (gömülü 49 kutu, zarf) 2×2 ve 3×2'de, küçük genel sahne (24 + 2 gövde, zarf) 2×2'de, bölme ve birleştirmede. Genel sahne `check_draw`'dan da geçer.
- **Yakalanan kare** (`--cells <n>`; `docs/test-ve-dogrulama.md` "4."). 200 kutuluk şehir tek dünyada, 4 ve 6 hücrede, yalnız yüzeylerle: sahne alanı piksel piksel aynıdır. Paneller hücre sayısını yazar. Tek dünyanın doldurması değişmedi (`--measure-draw`, 1.600 kutuda bütün diziler 11,2 ms).

## 7. Görüş (T1.7c1)

- **Göz.** Hücrelerin köşeleri hücre hücre numaralanır: çizim verisinin numaralarıdır (`Sectors::vertex`). Kamera görüşü panelinin gözü bu numaradır; küp köşeleri 0–7 hücre 0'ınkilerdir. Görüş gözün ızgara noktasından alınır (`SectorView`; `sahne-hucreleri.md` "6.").
  - Numarası olmayan ya da boş köşe `kose-yok`, derin köşe `kamera-gecersiz`dir.
  - Göz, onu kapalı alt kutusunda tutan en küçük hücrenin ağında köşe değilse çekirdek `kose-yok` verir (`sahne-hucreleri.md` "6.2").
- **Gözün izlenmesi** (`camera.rs` `Scene`). Göz hücresinde anahtarıyla tutulur; anahtarın nesnesi genel kimliğiyle de saklanır. Nesne hücreden çıkarsa göz onu tutan ilk hücrede anahtarıyla bulunur; numarası o hücreninkidir. Merkeze bakan kamera gözün yeni yerinden çevrilir.
- **Rastgele göz** kendi hücresinin gözü olan köşelerden seçilir: ızgara noktasıdır ve onu kapalı alt kutusunda tutan en küçük hücreye aittir (`Ledger::cell_of`).
- **Ölçüm gözleri** (`cells_eye_view`). Küp köşeleri hücre 0'dandır. Çatı ve sokak gözü ortadaki nesnenin evindeki yerleşmesinden seçilir: tek dünyanınkiyle aynı ızgara noktasıdır.
- **İşçiler.** Kamalar ve düzenlemeler tek ağınkiler gibi görüşün işçilerine dağılır (`pool.rs`, `SectorWork`); taşkın çekirdek iş parçacığındadır. Dünyalar kareler arasında çekirdek iş parçacığındadır ve orada okunur ("1."). `unsafe` eklenmedi (K14).
- **Çizim verisi** (`draw.rs` `cells_view_draw`) tek dünyanınkinin biçimindedir; konumları çekirdek hesaplar (K6).
  - Görünen hücre, evinin ağının bir yüz kaydıdır. Görülen sahibi orada bulunur ve genel kimliğiyle yazılır; rengi tek dünyanınkidir.
  - Görünen hücreler yüz kimliği sırasıyla dizilir (`seen_cells`): sıra evlere ve hücre sayısına bağlı değildir. Tek dünya onları ağının sırasıyla verir (kamera paketi).
  - Çekirdek hücrelerin evlerini ve izlerin parçalarını verir (`SectorView::homes`, `traces`).
  - Silüetin uçları evinin ağının köşeleridir.
  - Frustumun küpten çıkışı kamera paketininkidir (`inspect::frustum_ends`).
- **Satır.** Önce tek dünyanın sözcükleri gelir, sonra hücrelerinkiler: "…; taşkın 1234 tet; 4 hücre (gözde 1), 512 hayalet demet, 87 devir; 12.3 ms". Aday ve silüet sayısı hücreli taşkınındır: kapı tutucudur (`sahne-hucreleri.md` "6.4").
- **GPU kâhini** (`oracle.rs`). Her nesnenin yüzeyi bir kez, evinden çizilir; ortak yüzü ilk sahibi çizer. Görünen hücreler çizim verisinin adlarıyladır.
- **Sınanan** (`tests/sectors.rs` `a_city_in_cells_sees_what_the_single_world_sees`). 49 kutuluk şehir 2×2 ve 3×2 hücrede, dört ölçüm gözünden ve çatıların üstünden zarı geçen kutunun tepe köşesinden (dört adım):
  - göz aynı ızgara noktasıdır; kamera ve frustum aynıdır;
  - görünen parçaların sınır çizgileri f32 bitleriyle aynıdır; parça, içten görülen ve halka sayıları aynıdır;
  - izler aynıdır;
  - görünen hücrelerin alanı renk başına aynıdır. Hücreler başka kesilebilir: düzenleme yüzün evinin ağındaki üçgenlerinden başlar;
  - kâhinin yüzeyleri sözcük sözcük aynıdır, hücreleri kimlik başına aynı alanı örter;
  - görüş 1 ve 3 işçide aynı çizimi verir.

  Silüet çizgileri hücreli taşkınınkilerdir: 49 kutuda tek ağınkinin 1,0–2,6 katıdır.
- **Çekirdek iş parçacığında** (`tests/worker.rs`). Çatı gözünün satırı ve kamerası tek dünyanınkidir. Kaydırıcılarla zarı geçen kutunun tepe köşesindeki göz anahtarıyla izlenir: numarası değişir, kamerası tek dünyanınkidir. Rastgele göz görüş verir. Kâhinin yüzeyleri aynıdır.
- **Yakalanan kare** (`--cells <n> --show surfaces,view --measured-eye …`; 200 kutu, çatı ve köşe gözü, tek dünya, 4 ve 6 hücre).
  - Kameradan bakınca (`--through`) sahne alanı piksel piksel aynıdır.
  - GPU kâhini her karede sınır dışında fark vermez (çatı 4 / 4, köşe 13 / 11 / 11 sınır pikseli).
  - Serbest kameradan bakınca 4 ve 6 hücrenin karesi aynıdır; tek dünyanınkinden çatıda 27, köşede 589 piksel ayrılır. Ayrılan yerlerde iki yüzün görünen hücreleri ekranda üst üste gelir: hücreler derinlik yazmaz, sonra çizilen görünür ve iki sahne onları başka sırayla çizer. Kâhin ve kameradan bakış aynıdır; T1.7'nin ölçütü kameradan bakışın karesidir (K25).

## 8. Paneller (T1.7c2)

- **Nesneler listesi** (`objects::cell_list`).
  - Her nesnenin raporu tek dünyanınkidir: temsil her hücrede aynıdır.
  - Altında onu tutan hücreler, bileşeninin evi ve evinin ağındaki yerleşmesi yazar: "  hücre 0, 1 (ev 0): kenarlar: …".
  - 30'dan çok nesnede önce hücrelerin satırı gelir, sonra her hücrenin toplamı (tuttuğu nesneler, oradaki yerleşmeleriyle), sonra son eklemenin nesneleri.
  - glb eklemesinin uyarıları nesnenin evindendir.
- **Denetim** (`stats::cells_audit_words`). Her hücrenin ağı L1 ya da L2'de denetlenir. Satır hepsini, sonra her hücreninkini sayar: "L2: 0 hata, 12 uyarı · hücre başına: 0/3, 0/4, 0/2, 0/3". Listede her ihlal hücresini söyler; bütün hücrelerin hataları önce gelir.
- **İstatistik** (`MeshStats::of_cells`). Her hücrenin sayıları çekirdeğin verdiğidir.
  - Sayımlarda toplamdan sonra parantez içinde hücre başına sayılar gelir. Son işlem en büyüğüdür, iç kenar derecesi yalnız hücre başınadır, ağ özeti hücre özetlerinin özetidir.
  - İki satır eklenir: hücre başına nesne ve adımlardaki aktarımlar (giriş, çıkış, yeniden ekleme; yükleme sayılmaz).
  - Panelin ilk satırı hücre sayısını yazar.
- **Kayıt.** Adımın ve eklemenin kayıt satırları tek dünyanın sözcükleridir. Ağ dışı nesneler ve olaylar defterdendir. İlk basamaktan inen bileşen, inildiği her hücre için hücresiyle yazılır: "Adım 1 · hücre 2 · yerel yerleşme başarısız oldu, …". Her ağ kendi yerleşmesine karar verir.
- **Adımın yolunun kâhini.** Satırın yolu hücrelerin yollarının en uzağıdır ("4."). Kâhini aynı planların bu iş parçacığında uygulanmasıdır ("5."); ağlar farklı olduğu için tek dünyanınkiyle aynı olması gerekmez. Sınananlarda aynıdır:
  - gezintinin her adımı her hücrede ve tek dünyada yereldir;
  - ölçüm kancası ortadaki nesnenin ilk basamağını tek dünyada ve onu tutan dört hücrede düşürür; hepsi genişletilerek yerleştirir.
- **Ölçüm kancası** (`Request::FailNextStep`) nesneyi tutan her hücreye, oradaki yerel kimliğiyle gider: o hücrenin nesneyi yerleştiren sonraki adımı düşer.
- **Sınanan** (`tests/sectors.rs`). 9 kutu 2×1 hücrede, 49 kutu 2×2 hücrede; yüklenince ve 24 adımdan sonra:
  - raporlar tek dünyanınkidir, yerleşmeler evinkidir, hücre toplamları hücrelerin nesnelerinindir;
  - L1 ve L2 her hücrede hatasızdır, her ihlal hücresini söyler;
  - sayılar her hücrenin `MeshStats::of`'udur ve toplanır; aktarımlar adımlarınkilerin toplamıdır.

  Kancalı adımda dört hücre de ilk basamaktan iner, bileşen ortadaki nesneyi içerir, sözcükler tek dünyanınkidir, temsiller aynıdır.
- **Çekirdek iş parçacığında** (`tests/worker.rs`). Denetim ve İstatistik panelleri hücrelerdendir. glb eklemesi listeye nesnenin satırlarını ekler. Kancalı adımın satırındaki yol tek dünyanınkidir; kayıtta dört hücre yazar.

## 9. Ölçüm (T1.7d)

- **Pencere olmadan** (`--measure-cells [kutu…]`; aşağıdaki satırlar T1.13'ten beri `--layout apart --gap off` ile yinelenir; `--measure-core` de sonunda yazar; `measure.rs` `cells_rows`). Şehir pencerenin yüklediği gibi (y yukarı) Şehir panelinin her hücre seçeneğine yüklenir. Ölçülenler:
  - toplu yükleme (en iyisi 3);
  - ortadaki nesnenin adımı;
  - şehre yayılmış 200 kutunun aynı karede adımı (6 adım, ortanca; tek dünyada tek `set_poses`);
  - bütün dizilerin doldurulması.
- **Pencerede** (`--measure-frame <kutu> --cells <n>`). Betiğin "step 200 boxes together" evresi 3 s boyunca çekirdek her boşaldığında yayılmış 200 kutuya sıradaki adımı verir; satırlar kare aralıklarını ve çekirdeğin sürelerini yazar.
- **Sonuç** (ölçüldü; 1.600 kutuluk ayrık şehir, 19.200 üçgen; release; pencerede RTX 3060, Vulkan; pencere olmadan iki koşu, pencerede 12 hücre iki, öbürleri bir koşu).

| Hücre | Yükleme, pencere olmadan | Pencerede | 200 kutunun adımı, pencere olmadan | Pencerede | En uzun kare (adım evresi) |
|---|---|---|---|---|---|
| 1 (tek dünya) | 531–536 ms | 544 ms | 203–206 ms | 200 ms | 2,3 ms |
| 2 (2×1) | 1,70–1,71 kat | – | 1,13–1,16 kat | – | – |
| 4 (2×2) | 2,83–2,98 kat | 3,4 kat (161 ms) | 2,20–2,32 kat | 2,4 kat (82 ms) | 3,1 ms |
| 6 (3×2) | 3,92–3,97 kat | 4,2 kat (129 ms) | 3,45–3,58 kat | 4,0 kat (50 ms) | 2,6 ms |
| 12 (4×3) | 6,74–6,92 kat | 6,4–6,7 kat (82–85 ms) | 4,48–4,73 kat | 4,6 kat (44 ms) | 17,1–19,1 ms |

- **Okunuşu.**
  - Kazanç T1.2'ninkine yakındır (4 hücrede yükleme 2,89–2,92, adım 2,52–2,53 kat; `sahne-hucreleri.md` "9.").
  - 2×1 hücrede adım yalnız 1,13–1,16 kat hızlanır (T1.2'de 1,28–1,32).
  - Bir kutunun adımı hücrelerde 0,46–0,56 ms, tek dünyada 0,68–0,71 ms'dir.
  - 1.600 kutuda 2 ve 4 hücrede iki hücrede tutulan nesne yoktur (zarlar sokaklardan geçer); 6 hücrede 70, 12 hücrede 80'dir.
- **Çizim karesi çekirdeği beklemez** (K7): 1, 4 ve 6 hücrede dikey eşlemesiz evrelerin en uzun karesi 4,7 ms'nin altındadır (yükleme, oynatma, adımlar, görüşler, başlangıç hariç). 12 hücrede 200 kutunun adımı sürerken en uzun kare 17–19 ms'dir: hücrelerin iş parçacıkları bütün mantıksal işlemcileri doldurur (B-6); sınırı T1.8'dedir (K26).
- **Çizim verisi** hücrelerde tek dünyanınkinin ~2 katıydı: 1.600 kutuda 20–25 ms, tek dünyada 12 ms (B-5). T1.15'ten sonra 4 hücrede 3,2 ms, tek dünyada 12,7 ms (`--measure-cells 1600 --layout apart --gap off`, bir koşu).
- **T1.8'den sonra** hücreler havuzda koşar ve adımla bölünür: 12 hücrede en uzun kare 4,7 ms'dir, 4 hücrede yayılmış 200 kutunun adımı 45 ms'dir (`hucre-zamanlama.md` "5.").
- **Zarfla** (T1.14) standart sahnenin ve genel sahnenin hücre ölçümü `zarf-hizi.md` "4."tedir. Yakalanan kare (gömülü 200 kutu, zarf, yalnız yüzeyler) tek dünyada ve 4 hücrede sahne alanında piksel piksel aynıdır.

## 10. Hücre katmanı (T1.12)

- **Ne gösterir.** Görünüm panelinin "Hücreler: renkli cam ve zarlar" katmanı hücreli sahnede her hücrenin alt kutusunu kendi renginde yarı saydam cam olarak, zarları kenar çizgileriyle çizer. Varsayılanı kapalıdır; `--show cells` de açar. Tek dünyada çizecek bir şey yoktur.
- **Hücre, işlemci çekirdeği değildir.** Hücreler her karede havuzun boşalan iş parçacığına gider (`hucre-zamanlama.md` "2."): katman iş parçacığını değil hücreyi gösterir.
- **Veri** (`draw.rs` `cells_glass`). Çekirdek iş parçacığı çizim verisine ekler:
  - her hücrenin kapalı alt kutusu (`GridSplit::sub_box`; dış hücreler küpün yüzlerine varır), hücre başına 36 köşe, hücre sırasıyla;
  - alt kutuların küpün kenarı olmayan kenarları, çizgi olarak ve her biri bir kez: bölme dilimlerin çarpımıdır, komşu hücreler kenarlarını paylaşır.

  Yalnız görüntüleme dönüşümü yapılır (K6). Veri katmandan bağımsız doldurulur (en çok 64 kutu): katmanı açmak çekirdeğe sorulmaz. Bölme değişince yeni bölmeyi izler.
- **Renk.** Hücre c'nin rengi `hsl(c · altın oran + 0,55; 0,9; 0,5)`, örtmesi 34/255; zar çizgileri açık gri, 160/255.
- **Çizim** (`gpu.rs`). Karışan katmanların sonundadır.
  - Önce yüzeylerin yalnız derinliği yazılır (`Depth::Only`): yüzeyin arkasındaki cam ve zar gizlenir, önündeki onu renklendirir. Sonraki katmanlar derinliğe bakmaz.
  - Camın yalnız kameraya bakan yüzleri çizilir: yüzler dışarıdan saat yönünün tersine döner, arka yüz atılır. Bir bakış her hücreden bir kat geçer.
  - Zar çizgileri derinlikle sınanır, derinlik yazmaz. Kesme düzlemi camı kesmez.
- **Sınanan** (`tests/sectors.rs` `a_city_in_cells_draws_its_cells_as_glass`). 49 kutuluk şehir 2×2 ve 3×2 hücrede, yüklenince ve gezintiden sonra:
  - her hücrenin camı alt kutusunun görüntü köşelerindedir, kendi rengindedir, altı yüzü ikişer üçgendir ve dışa döner; renkler ayrıdır;
  - zar çizgileri tekrarsızdır ve her biri bir zarın üstündedir; sayıları ızgaranın küp kenarı dışındaki parçalarınınkidir (2×2'de 13, 3×2'de 22);
  - cam, dizilerin hepsiyle ve hiçbiriyle aynıdır; tek dünyanın camı yoktur.

  Bölme ve birleştirme testi (`a_city_in_cells_splits_and_merges_on_the_pool`) her adımda camı yeni bölmeyle denetler.
- **Yakalanan kare** (`--city 200 --cells <n> --show surfaces,cells --shot …`). 4 hücrede renkler ayrı seçilir. 12 hücrede dış hücreler seçilir; birçok hücreden geçen bakışta renkler karışır.
