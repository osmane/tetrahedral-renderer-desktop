# Sahne hücreleri: sahnenin paralel dünyalara bölünmesi

Tür S (K4, K7, K8, K9, K13). Bir sahnenin, her biri kendi ağını tutan ve kendi çekirdeğinde güncellenen dünyalara bölünmesi: zaman eşlemesi, dünyalar arasında nesne aktarımı, bütün dünyaları gören kamera görüşü, yüke göre bölme. `paralellik.md`'nin P3 ve P4'ü için ikinci yoldur. H1 testte kuruldu ve ölçüldü (T1.2; `rust/tetra/tests/sectors.rs`). H2 uygulandı (T1.3): defter çekirdektedir (`rust/tetra/src/sectors.rs`); sürücüsü, kâhini ve ölçümü testtedir. H3, zardan geçen görüş, çekirdektedir (T1.6). "2."–"6." ve "8." H1–H3'ün bugünkü hâlidir. H5 görüntüleyiciye bağladı (T1.7; `hucreli-oturum.md`), H4 hücreleri işçi havuzunda zamanlar ve yüke göre böler (T1.8; `hucre-zamanlama.md`): bütün aşamalar bitti.

Her sayının türü yanında yazar.

**Terim.** Sahne hücresi (kısaca hücre) bu kâğıtta sahnenin bir dünyasıdır. Görüşün düzenleme hücresi (`visibility::parts::Cell`) ve yarığın hücre düzeyi başka şeylerdir; kodda sahne hücresinin adı bu yüzden `sector`'dır. Zar, iki hücrenin alt kutuları arasındaki düzlemdir (`membrane`).

## 1. Dayanak

- **Ağ tek yazarlıdır** (`paralellik.md` "4."). P3'ün "planlar paralel, yazma tek elden" yolu ölçülmedi. Hücrede her ağın tek yazarı kalır: kilit ve yazma sırası sorunu doğmaz.
- **Adım yereldir.** 200 kutudan 1.600 kutuya 0,81 ms'den 0,95 ms'ye çıkar (ölçüldü; `kabuk.md` "10.1"). Bölme tek adımı hızlandırmaz; kazanç, aynı karedeki adımların ayrı çekirdeklerde atılmasındandır.
- **Dünya kendi iş parçacığında yaşayabilir.** Çekirdekte paylaşılan değişken durum yoktur: hücreler kendi iş parçacıklarında kuruldu; ağ özetleri iki paralel koşuda ve tek iş parçacığındaki sıralı koşuda aynıdır, tek hücre tek dünyanın özetini verir (T1.2). Kabuk kurma ölçümünde her iş parçacığı kendi dünyasını yükledi: 6 iş parçacığında 4,5–4,9 kat (ölçüldü; `zarf-compute.md` "6.").
- **Pozlar girdidir.** Fizik yoktur: bir hücre, adımın içinde öbürünün sonucunu beklemez.
- **Görüş ağı yalnız okur.** Kamalar 6 işçide 3,1–4,1 kat hızlanır (ölçüldü; `olcum-tabani.md` "4.").

## 2. Hücre

- **Hücre bir `World`'dür:** kendi ağı, kendi nesne kimlikleri, kendi iş parçacığı.
- **Eşleme ortaktır.** Bütün hücrelere aynı dünya kutusu verilir (`World::set_frame`). Eşleme o kutunun saf işlevidir (`grid.rs` `SceneMap::from_points`); bir nesne her hücrede aynı ızgara noktalarına yuvarlanır: her bölmede her nesnenin hazırlanmış yüzeyi ve temsili tek dünyadakiyle birebirdir, adımlardan sonra da (T1.2). Her hücre aynı küpü ağlar ve yalnız kendi nesnelerini tutar. Yüklemlerin sayı genişliği bütçesi değişmez.
- **Bölme uzaydadır.** Dünya kutusu eksenlere dik zarlarla alt kutulara ayrılır; her hücrenin bir alt kutusu vardır.
- **Bölme sahnenin girdisidir** (K4). İş parçacığı sayısından türemez; iş parçacığı sayısı yalnız aynı anda kaç hücrenin koşacağını belirler.
- **Zar ağda yüzey değildir.** Defter kaydıdır: geçişi, tamsayı kutularının zar düzlemiyle karşılaştırılması tetikler. Ağa konan bir zar, değen her nesnenin ortağı olurdu. Zeminli şehirde bölünmemiş zeminin yaptığı budur: bütün kutular zeminle tek bileşendir ("11." 1).
- **Katman çekirdektedir** (K6). Bölme, üyelik, genel kimlikler ve raporların birleştirilmesi çekirdeğin bir modülüdür: saf defter, G/Ç'siz, saatsiz. İş parçacığı açmaz: hücre başına komut listesi verir, hücre başına rapor alır (`sectors::Ledger`; T1.3a). Hücrenin dünyası listesini `sectors::carry_out` ile uygular. İş parçacıklarını test ya da kabuk açar (`paralellik.md` "4.").

## 3. Üyelik

- **Birim paylaşım bileşenidir.** Bir nesnenin temsili bileşenindeki nesnelere bağlıdır; yol ve k bileşen başına seçilir. Bileşenler arasında denetim gerekmez.
- **Kural.** Hücre, alt kutusuna değen her bileşeni bütün tutar. Birden çok alt kutuya değen bileşen o hücrelerin hepsindedir.
- **Zarflı kipte kapanış** (T1.21, K38; `zarf-birimi.md`). Yarık kipi zarfla açıkken hücre bileşenleri değil, kendi nesnelerini (kutusu giriş uzaklığıyla alt kutusuna değenler; çıkış uzaklığı tutar) ve onların kapanışını tutar. Ev nesne başınadır: kutu merkezinin düştüğü hücre. Kendi nesnesinin sonucu tek dünyanınkidir (`Ledger::owns`); kapanıştan gelenlerinki olmayabilir, hücre onları çizmez ve raporlamaz.
- **Değmek.** Bileşenin kutusu (nesnelerinin kutularının birleşimi) `REACH` = 2⁷ ve giriş uzaklığı kadar büyütülünce hücrenin kapalı alt kutusuna değer. Temsil, kutunun 2⁷ büyütülmüşünün içindedir: değmeyen bileşenin yüzeyi alt kutuya girmez.
- **Zarlar ızgaradadır.** Bölme dünya biriminde verilir (eksen başına zarlar; `sectors::Split`); defter zarları dünya kutusunun eşlemesiyle ızgaraya çevirir ve tamsayı kutularla karşılaştırır. Dış hücreler küpün yüzlerine açıktır.
- **Bileşenler katmanda bulunur.** Katman bütün nesnelerin tamsayı kutularını tek bir kutu dizininde tutar ve bileşenleri çekirdeğin bugünkü kuralıyla çıkarır (`intersect::components`, `COMPONENT_GAP`). Kutu, nesnenin pozundaki hazırlanmış yüzeyinin kutusudur ve dünyanın işlevlerinden gelir (`prepare_posed`, `object_box`; K6). Adımda yalnız kutusu değişen nesnelerin bileşenleri çözülür ve yeniden bulunur. Defterin bileşeni dünyanınkinin üst kümesidir: yerleşemediği için ağ dışı kalan nesne defterde bağlar.
- **Kutusuz nesne.** Pozunda hazırlaması reddedilen nesnenin kutusu ve bileşeni yoktur; tutulduğu hücrelerde kalır.
- **Ev.** Her bileşenin bir evi vardır: en küçük genel kimlikli nesnesinin kutu merkezinin düştüğü alt kutu; merkez zarın üstündeyse küçük numaralı hücre. Ev bileşeni tutar. Örtüşmeleri, temasları ve ağ dışı nesneleri yalnız ev raporlar; öbür hücrelerde bileşen konuktur. Olayları defter birleşen örtüşmelerden çıkarır ("8.").
- **Sonuç.** Alt kutunun içinde hücrenin ağı tamdır: o alt kutuya değen her yüzey o ağdadır. Görüşün zardan geçişi buna dayanır ("6.").

## 4. Kare

1. **Plan.** Katman adımın pozlarından yeni kutuları, bileşenleri ve üyelik değişikliklerini çıkarır; hücre başına komut listesi verir (çıkar, ekle, poz ver).
2. **Yazma.** Her hücre kendi listesini uygular; görüntüleyicide havuzun bir iş parçacığında (`hucre-zamanlama.md` "2.").
3. **Bariyer.** Bütün hücreler bitince adım biter. Kare süresi en yavaş hücreninkidir; hızlanma, sürelerin toplamının en yavaşına oranıdır.
4. **Okuma.** Ağlar donmuştur; görüşün iş birimleri işçilere dağılır ("6.").

- **Çizim karesi beklemez** (K7).
- **Belirlenimcilik.** Her hücrenin çağrı dizisi pozların ve bölmenin işlevidir; iş parçacıklarının zamanlaması diziyi değiştirmez.
- **Küçük iş.** Adım ~1 ms'dir. Hücrelerin iş parçacıkları kalıcıdır; kanalla uyandırma ve bariyer kare başına 0,02 ms'dir (2–12 hücre; ölçüldü, T1.2).
- **Defterin payı.** Plan ve birleştirme ana iş parçacığında sıralıdır: 1 / 10 / 32 kutunun adımında plan 0,01 / 0,10–0,11 / 0,26–0,29 ms, birleştirme 0,01 ms'nin altındadır (ölçüldü, T1.3c).

## 5. Aktarım

- **Giriş.** Bir bileşen bir alt kutuya giriş uzaklığında değmeye başlayınca nesneleri o hücreye eklenir: dinlenme pozunda (`World::add_objects`), aynı karede pozuyla (`World::set_poses`). Dünyanın davranışı değişmez: adımdan sonraki temsil yalnız pozlara bağlıdır.
- **Çıkış.** Çıkış uzaklığında da değmeyince çıkarılır (`World::remove_object`).
- **Komut sırası.** Hücrenin karedeki listesi çıkarmalar, bir ekleme ve bir adımdır (`sectors::Order`). Adımda poz alan nesnenin pozu onu tutan her hücreye gider.
- **Kimlik sırası** ("11." 2; K38). Hücrenin dünyası nesneleri genel kimlikleriyle numaralar: tutmadığı kimlik boş yuvadır (`World::add_objects_at`). Sıra kendiliğinden genel sıradır; yeniden ekleme yoktur (T1.21; önce yerel kimlikler artan en uzun diziden sonra yeniden ekleniyordu).
- **Ağ dışı nesne.** Tek dünya her adımda ağ dışı nesnelerin hepsini yeniden dener. Ağ dışı nesnesi olan hücre bu yüzden her adımda adım atar: kendi pozu yoksa o nesnelerden birine pozunu yeniden verir.
- **İkisi de yereldir.** Hücrenin her değişikliğinin yolu raporundadır (`SectorReport::paths`). Çatıların üstündeki bir kutunun girişi (ekleme ve adım) hücrenin işine 1,6–1,7 ms, çıkışı 1,2–1,6 ms ekler; kutunun kendi adımı 2,0–2,8 ms'dir (ölçüldü, T1.3c; "9.").
- **Pay.** Giriş ve çıkış ayrı uzaklıklarda tetiklenir (giriş ≤ çıkış): zarın üstünde duran ya da iki uzaklık arasında gidip gelen nesne taşınmaz. İki uzaklık bölmeyle birlikte girdidir (`Ledger::new`). Çıkış uzaklığı büyüdükçe aktarım azalır, kopyalar artar ("9.").
- **Genel kimlik.** Genel kimlik, nesneye tek dünyanın verdiği kimliktir; hücrenin dünyasında da kimliği odur (K38). Katman hangi hücrenin hangi nesneyi tuttuğunu tutar (`Ledger::held`, `Ledger::ids`); raporlar çevrilmeden birleşir.
- **Zarf** (T1.14). Defter yarık kipinin zarfını (w) ve nesne başına genişlikleri tutar. Kipin değişmesi her hücreye bir emirdir (`Order::Gap`); kurulan hücre onu dünya kutusundan sonra, nesnelerden önce alır; giren nesnenin genişliği eklemeden sonra gider (`Order::Width`). Kabuğu hücrenin dünyası kurar: bileşenindeki pozlara, genişliklere ve ağ dışı nesnelere bağlıdır, hücre bileşeni bütün tutar; kopyalar tek dünyanınkidir. Yarıklı nesneleri ev raporlar.
- **Eşleme dışı.** Dünya kutusunun küpünden çıkan nesne tek dünyadaki gibi reddedilir: defter adımı hücrelere göndermeden dünyanın kurallarıyla reddeder (`poz-gecersiz`, `cerceve-disi`).

## 6. Görüş

Uygulandı (T1.6; çekirdek değişikliği, K9, K19): genel kimlikler ve hücreli taşkın (`rust/tetra/src/visibility/through.rs`, `SectorFlood`), kama (`SectorFlood::wedge`), görüş (`parts.rs` `SectorView`) ve tanık ışını (`SectorFlood::first_cut`). Tek ağın taşkını, kaması ve düzenlemesi aynı koddan sınırsız ve zarsız geçer; tek ağda görüşün kamaları ve düzenlemeleri işçilere dağılır (P1; T1.1). Yöntemin adımları ve sözcükleri tek ağın görüşünündür (`rust/tetra/src/visibility/parts.rs`; taşkın `konili-taskin.md`, örtü `ortme.md`, düzenleme `gorus-duzenlemesi.md`); burada yalnız zardan geçiş yazılır.

### 6.1 Dayanak

- **Alt kutunun içinde ağ tamdır** ("3." sonuç). Alt kutuya değen her yüzey hücrenin ağındadır ve temsili tek dünyanınkidir. Alt kutunun bir noktasını içeren her nesne de oradadır: bölgeler (sahip kümeleri) de tamdır. Alt kutunun dışında ağ eksiktir: başka hücrelerin nesneleri yoktur.
- **Kural.** Bir ağ yalnız kendi alt kutusundaki olaylara karar verir. Görüşün üç yürüyüşü (frustumlu taşkın, kama demeti, tanık ışını) alt kutunun sınırında durur ve komşu hücrenin ağında sürer. Zar ağa yüzey olarak konmaz ("2.").
- **Zar, ışının geldiği hücrenindir.** Önceki ağ zardaki olaya (işaretli yüz, kenar, köşe) karar verir; sonraki ağ zarın kesin ötesinden başlar. Zarın hemen iki yanındaki bölge iki ağda aynıdır: oradaki noktaları içeren nesne zara, dolayısıyla iki alt kutuya da değer.
- **Işının hücresi.** Göz birden çok alt kutudaysa (zarın üstünde) gözden çıkan ışın, ilk noktalarını kapalı alt kutusunda tutan en küçük numaralı hücrenindir: zar boyunca giden ışın küçük numaralı hücrenindir. Bir hücreden çıkan ışın, çıkıştan hemen sonraki noktalarını kapalı alt kutusunda tutan en küçük numaralı hücreye geçer.
- **Işın zarı tek yönde geçer.** Göz sabittir; xₖ = m zarını ışınlar yalnız gözün yanından öbür yana geçer ve dışbükey bir alt kutuya bir kez girip bir kez çıkar. Hücreler dalga dalga işlenir: eksen başına hücrenin dilimiyle gözün dilimi (göz zarın üstündeyse iki dilim) arasındaki adımların toplamı dalga numarasıdır; gözü içeren hücreler sıfırıncı dalgadır. Hücrenin önceki komşuları, gözü kesin dış yanında bırakan her zarının öbür yanındaki hücrelerdir. Bir dalganın hücreleri birbirinden bağımsızdır.
- **Birleştirme gerekmez.** Öndeki hücrede duran demet zara ulaşmaz; örtme kendiliğinden doğrudur, derinlik karşılaştırılmaz.

### 6.2 Göz, kapsam, okunan

- **Göz** bulunduğu alt kutunun hücresinin ağında köşedir; zarın üstündeyse küçük numaralı hücrenin. Öbür ağlarda yalnız konumdur. Gözü içeren öbür hücrelerin ağlarında konumu bulunur (`walk::locate`): onu içeren tetler (ağın köşesiyse yıldızı) başlangıçtır ve bölgeleri o ağınkidir; göz orada bir yüzeyin üstündeyse iki bölgededir.
- **Kapsam.** Göz ızgara noktasıdır: öbür ağlarda konum ve yürüyüşün ucudur (`Endpoint::Point`); derin göz reddedilir. Açık nesneler (zarfın kabukları) tek ağdaki gibi duvardır: hücreli kama açık kuralları hücre başına uygular, tanık ışını dilim kuralıyla zardan bölge taşır (T1.24b; `zarda-acik-duvar.md` "4.").
- **Okunan.** Görüş defterden bölmeyi, kimlik tablolarını ve evleri; hücrelerden ağı ve yerleşmeleri okur (`&Mesh`, `&[Placement]`: iş parçacıkları arasında paylaşılır). Görüş ağları değiştirmez. Dünya ve defter iş parçacıkları arasında taşınabilir (K21); görüntüleyicide hücre dünyaları çekirdek iş parçacığında okunur (T1.7c1; `hucreli-oturum.md` "7.").

### 6.3 Genel kimlikler

- **Nesne:** tek dünyanın kimliği (`Ledger::ids`, `Ledger::held`).
- **Yüz:** (nesne, sıra), yani ilk sahibinin genel kimliği ve yüzün o nesnenin temsilindeki sırası (`Placement::facets`). Temsil her hücrede aynıdır, sırası da; ağdaki yüz numarası boş kayıt listesine bağlıdır ve hücreden hücreye değişir. Ortak yüzün ilk sahibi her ağda aynı nesnedir: bileşenin yerel sırası genel sıradır ("5.").
- **Bölge:** sahip kümesinin genel kimliklerle hâli. Görüş her kümeye bir numara verir; her ağ yerel küme numarasını ona bir kez çevirir. Bölgeler bu numaralarla karşılaştırılır.
- **Anahtarlar** genel kimliklerle kurulur (`PlaneKey::Edge`, `CornerKey::Vertex`, sahipler). Halkanın en küçük köşesi, kenar adlarının en küçüğü ve sıralar bu kimliklerle seçilir: yerel kimliklerin sırası bileşenler arasında genel sırayı izlemez. `PlaneKey::Other`'ın sayısı ağa özgüdür (kök numarası, düzenlemedeki doğru sırası).
- **Silüet:** uçlarının anahtarları (özgün kenarın uçları) ve ön yüzünün kimliği; kök numarası ağa özgüdür.
- **Tek dünyada** çeviriler birimdir; bugünkü görüş ve sabit dosyalar değişmez.
- **Kodda** (T1.6b1): `FacetId` ve ağın her yüz kaydının kimliği (`facet_ids`; yerleşmelerden, ilk sahibin sırasıyla), silüetin düzleminin anahtarı (`silhouette_key`); bölge numaraları görüşün karşılaştığı sırayladır, her hücrenin sahip kümesi bir kez çevrilir. Anahtarların halkalarda ve parçalarda kullanılması T1.6b3'ündür.

### 6.4 Frustumlu taşkın

- **Hücre başına** bir taşkın, dalga sırasıyla.
- **Sınır.** Taşkın, dört köşesi alt kutunun aynı düzleminin kesin dış yanında olan teti almaz (tutucu; frustumun sınaması gibi).
- **Başlangıç.** Gözün hücresinde gözün yıldızı (bugünkü gibi); gözü içeren öbür hücrelerde konumunun tetleri; öbür hücrelerde kapılarının tetleri. Frustumun dışındaki tet alınmaz.
- **Kapı.** Önceki komşu a ile hücre c'nin ortak yüzü Q, zarın üstünde bir dikdörtgendir. a'nın taşkınının ulaştığı tetlerden zara değenlerin (köşeleri zarın kesin bir yanında toplanmayan) köşe kutuları zarın öbür iki ekseninde alınır. c'nin ağında zara değen ve kutusu Q'ya ve bu kutulardan birine değen tetler başlangıçtır. Karşılaştırmalar tamsayıdır; derin köşe kutuyu çevresindeki ızgara noktalarına büyütür.
- **Tamlık.** Hücre kenarlarından ve köşelerinden geçen ışınların yönleri alansızdır: pozitif alanlı görünen kısımlar öbür ışınlarla bulunur. Görünen bir p noktası c'nin alt kutusundaysa e→p doğru parçası alt kutuya bir yüz kapısındaki x'te girer; x önceki a'nın kapalı alt kutusundadır ve e→x kesik değildir. Tümevarımla a'nın taşkını x'i içeren tete ulaşır ("3. Frustumlu taşkın"ın tamlığı, a'nın alt kutusunda). O tetin kutusu x'i içerir, c'de x'ten sonraki parçayı içeren tetinki de: o tet başlangıçtadır. x→p c'nin alt kutusundadır; tamlık oradan bugünkü gibidir.
- **Aday ve bölgesi.** Yüzün görülen yanındaki bölge, yüzün nesnesini tutan her ağda aynıdır: o yanı içeren nesne yüzün nesnesine değer, bileşenindedir. Adaylar yüz kimliğiyle birleşir; iki ağda bulunan adayın bölgesi aynıdır.
- **Sızıntı.** Kapı tutucudur: aday kümesi tek ağınkinden farklıdır. Fazla aday yalnız iş getirir; görünen her yüzün aday olması yeter.
- **Silüetler** her adayın bileşeninin evinin ağında, adayların o ağdaki listesiyle bugünkü kuralla bulunur.
- **Koni** (T1.9b, T1.9c; `konili-taskin.md` "7.", "8."). Her hücrenin taşkını tek ağınki gibi koni taşır; gözün köşe olmadığı başlangıç tetleri frustumun konisinin tamamıyla başlar. Kapıda koni devredilir: önceki hücrenin zara değen her teti konisini, kutusunun ortak yüzde bıraktığı dikdörtgene giden yönlerle kırpar; kapı kırpıntıların zarfını tutar. Kapı teti bu zarfı kendi dikdörtgenine giden yönlerle kırpıp başlar, hiçbir şey kalmazsa başlamaz. Tamlık: e→p doğru parçası ortak yüzü x'te geçer; x'i içeren a teti konisinde e→x'i tutar, x iki dikdörtgende de vardır.
- **Örtü** (T1.11c; `ortme.md` "5."). Birleşen adaylar örtüyle sıralanır, gizliler düşer; silüetler kalanlarla bulunur.
- **Uygulanan** (T1.6b1; `SectorFlood::flood`). Göz bir ızgara noktasıdır; gözün hücresinin ağında köşe değilse `kose-yok`. Sıfırıncı dalgada göz başka bir ağın köşesiyse başlangıç onun yıldızıdır (yıldızın tetinde gözün karşısındaki yüz frustumla sınanır, bugünkü gibi); değilse konumunu içeren tetlerdir (iç, yüz, kenar halkası), frustumla dört köşeleri sınanır. Sınır ve kapının karşılaştırmaları köşelerin ızgara kutularıyladır: derin köşe, altındaki ızgara noktasından birim kutudur; ikisi de tutucudur. Kapıda öndeki hücrenin kutuları bir kutu ağacındadır (`Bvh`); arkadaki hücrenin bütün etkin tetleri bir kez taranır. Silüetler (ön yüz, anahtar, kök) sırasıyla dizilir.

### 6.5 Kama demeti

- **Birim** silüet başınadır; içinde hücreler dalga sırasıyla, birimin iş parçacığında gezilir.
- **Alt kutunun kesiti.** Kama düzlemi Π'de alt kutu dışbükey bir çokgendir (C). Kenarları zar doğrularıdır (ℓ = Π ∩ P), köşeleri iki zarın kesişim doğrusunun Π'yi deldiği noktalardır. Π bir zara paralelse o zar kesiti bölmez; Π zarın kendisiyse ışınlar iki alt kutunun kapalı sınırındadır ve küçük numaralı hücrenindir ("6.1").
- **Yeni yönler** (kesin; `WedgeDir`, yön n × μ):
  - Bir kesit kenarının (yüzün Π'deki kesiti ya da Π'deki kenar) zar doğrusunu kestiği nokta q = Π ∩ P ∩ düzlem(f). μ, gözden ve P ∩ düzlem(f) doğrusundan geçen düzlemin normalidir: μ = (eₖ − m)·n_f − (n_f · (e − v))·x̂ₖ; n_f yüzün normali, v bir köşesi. Π'deki kenar için kenarı içeren, Π'de olmayan bir yüz alınır.
  - Çokgenin köşesi: iki zarın kesişim doğrusu bir eksene paraleldir; μ = x̂ × (o − e), o doğrunun bir ızgara noktası.
  - μ'nün işareti, n × μ'nün k bileşeni m − eₖ'nin işaretini taşıyacak biçimde seçilir. Göz zarın üstündeyse yön, kesitin açı aralığının içindekidir.
  - Sıra bugünkü yön yüklemidir (`plane_det`). μ'nün bileşenleri 2¹²³'e varır: geniş tamsayı yoludur (`Dir::Wide`).
- **Giriş zarları**, gözü içermeyen hücrenin gözü kesin dış yanında bırakan zarlarıdır; öbür zarları çıkış zarıdır.
- **Çıkışın bölünmesi.** Demet bir hücreden bir kenarla çıkarken kenarın açı aralığı C'ye göre q'ların yönlerinde bölünür:
  - giriş zarlarının kesin ötesine geçmemiş kısma varan ışınlar hayalettir (aşağıda);
  - C'nin içindeki kısma varanlar ağda bugünkü kurallarla sürer: işaretli yüzde durur, işaretsizde geçer, s'yi geçer, iz bırakır;
  - çıkış zarlarının kesin ötesindeki kısma varanlar C'yi bu hücrenin içinde terk etmiştir: **devredilir**.
- **Devir.** Devredilen parça, yön aralığı ve demetin hâlidir: yanların bölgeleri, s'yi geçmişliği, s'deki bölgeleri (genel numaralarla). Hedef "6.1"in kuralıyla bulunur; parça C'nin köşelerinin yönünde bölünür. Budama devirden önce uygulanır: hiçbir aday kesitine değmeyen aralık devredilmez, açık etiketlenir (`Beyond::Open`).
- **Devralan hücre.** Demet gözün konumundan, devredilen aralıklarla **hayalet** olarak yürür: işaretlere ve bölgelere bakmaz, parça üretmez, işaretli yüzden de geçer. Giriş zarlarının kesin ötesine geçince canlanır: devredilen hâli alır ve bulunduğu hücreye bugünkü gibi girer (`enter`). Yanın bölgesi hücreninkinden farklıysa ağ tutarsızdır (`yuruyus-tutarsiz`), çünkü zardaki yüzeye önceki ağ karar vermiştir.
- **Gözü içeren hücreler** gözden canlı başlar ve yalnız kendi ışınlarını yürür ("6.1"): başlangıç aralığı gözden geçen zar doğrularının yönlerinde bölünür. Birbirlerine devretmezler; sıfırıncı dalga bağımsızdır.
- **Neden gözden.** Devralan ağda demetin bütün yönlerinin geçtiği tek nokta gözdür; konumu ızgara noktasıdır ve kesin bulunur. Zar doğrusundan başlamak, oransal noktaların ağda bulunmasını isterdi. Hayaletin yolu, ağın öbür hücrelerin alanında kalan kısmıdır: orada yalnız zara yakın bileşenler vardır, tetler büyüktür. Maliyetini T1.6c ölçer.
- **s'nin parçası** Π'de, iki ucu s'nin üstünde ve uçlarının arasında olan kısıt kenarıdır. s'nin ön yanı, kanatları ve budamanın koşulu evin ağında bulunur.
- **Parçalar** bütün hücrelerden toplanır, yön sırasıyla dizilir ve aralığı döşemelidir; döşemezse `yuruyus-tutarsiz`. İz yüzleri ve bölgeler genel kimliklerledir; eş parçalar bugünkü gibi koşulara birleşir.
- **Uygulanan** (T1.6b2; `wedge.rs`, `SectorFlood::wedge`). Kama bir değerdir (`SectorWedge`: koşular, iz yüzü `FacetId`, bölgeler görüşün numaralarıyla); taşkın gözü her hücrenin ağında bulur ve her hücrenin her sahip kümesini numaralar. Tasarımdan ayrıntılar:
  - *Bölme* kenar kenardır. Kenarın köşeleri bir zar doğrusunun aynı yanındaysa geçiş noktaları da oradadır; değilse μ kenarın düzleminden kurulur (yüz; Π'deki kenar için kenar ve hücrenin tetinin Π dışındaki köşesi). İşaret, gözden uzaklık h > 0 ile μ = h·x̂ₖ + (m − eₖ)·n′ biçiminde seçilir (n′ göze dönük normal): d yönünün geçtiği noktada xₖ − m'nin işareti μ · d'ninkidir (`deep::membrane_cut`). Bölme yönü ±μ'den aralığın içindekidir.
  - *Köşede ilk geçilen zar*: xₖ = a ile xₗ = b'den önce geçilen, g = (a − eₖ)·x̂ₗ − (b − eₗ)·x̂ₖ için g · d'nin işaretiyle bulunur (C'nin köşesinin yönü); g, n boyuncaysa (Π köşe doğrusunu içerir) ikisi birlikte geçilir, hedef çaprazdaki hücredir.
  - *Hayalet* kenarı ilk kez bütün giriş zarlarının kesin ötesinde geçtiğinde, kenardan önceki kesit hücresinde canlanır; geçiş noktası çıkış zarının da ötesindeyse aynı hücrede yeniden devredilir. Budama hayalete de uygulanır.
  - *s* hücrenin ağında geometriyle tanınır: kesim kimliği ağa özgüdür.
  - *Göz hücresinin sektörü* gözden geçen her zarın yanıyla kırpılır; Π bir zarın düzlemiyse üst hücre ışın almaz.

### 6.6 Tanık ışını

- **Sıra.** Işın e→b hücreleri parametre sırasıyla geçer ("6.1"). Her ağda ışının o hücredeki kısmını örten ızgara parçası yürünür: d tamsayıdır, e + j·d noktaları ızgaradadır.
- **Alınan.** Hücrenin kapalı parçasıyla pozitif uzunlukta örtüşen açık parçalar ve kapalı parçadaki nokta olayları. Ortak bölgeler (genel numaralarla) hücreden hücreye taşınır; ilk kesilme bu sırayla bulunur. Sınırdaki parça iki ağda da alınabilir: bölgesi aynıdır, kesişime bir şey katmaz.
- **Nokta olayının yanı.** Zara göre yanı kesindir: ışının yüzün (kenarda, kenarı içeren bir yüzün) düzlemini kestiği parametre orient3d değerlerinin oranıdır; karşılaştırma `I256`'dadır.
- **Karar.** Hücre görünürdür ancak ve ancak ilk kesilme, kimliği hücrenin yüzününki olan bir yüzün geçişiyse.
- **Uygulanan** (T1.6b3b; `SectorFlood::first_cut`). Kapalı parça [t_in, t_out] ızgarada kesirle bulunur; nokta olayının t'si `Int` ile karşılaştırılır (I256 yerine). Zarın düzlemindeki parça alt hücrenindir. Yön seçimi tek ağınkidir (`witness`).

### 6.7 Düzenleme, etiket, halka

- **Ev.** Aday yüzün düzenlemesi, bileşeninin evinin ağında kurulur ("3."): yüzün üçgenleri, kenarları ve kanatları oradadır. Çift tutulan nesnenin parçası böylece bir kez verilir.
- **İzler** yüz kimliğiyle evin yerel yüzüne çevrilir; düzlemleri ve uçları yöndür, ağdan bağımsızdır. Silüetin koşuları ön yüzünün evindedir.
- **Bağlar** (`link`) bir sahibin iki kanadı arasındadır: aynı bileşen, aynı ev.
- **Etiketsiz ya da çelişen bileşen** tanık ışınıyla ("6.6").
- **Halkalar**, sahipler ve köşe anahtarları genel kimliklerledir; parçalar yüz kimliğiyle sıralanır.
- **Uygulanan** (T1.6b3a; `parts.rs` `SectorView`, sonuç `SectorPart`). Düzenleme gözü konum, nesneleri genel kimlikle alır (tek ağda birim çeviri). İz, yüzü aday değilse atılır. Bağlar her evde kurulur. Etiketsiz ya da çelişen bileşene tanık ışını karar verir (T1.6b3b).

### 6.8 İş birimleri

- **Birimler:** taşkın (hücre başına, dalga dalga), kama (silüet başına), düzenleme (aday başına). Aynı işçi havuzuna dağılırlar (T1.1); işçiler hücrelere bağlı değildir. Çekirdek iş parçacığı açmaz.
- **Sıra.** Sonuçlar genel sıralarla toplanır (hücre, yüz kimliği, silüet): işçi sayısı sonucu değiştirmez (K4).
- **Tek ağda** alan bütün küptür: kapı, devir ve hayalet yoktur; bugünkü yol ve süresi değişmez.
- **Uygulanan** (T1.6b3a): kama ve düzenleme birimleri değerdir (`SectorWedgeJob`, `SectorArrangementJob`, `SectorWork`); taşkın çağıranın iş parçacığındadır. Kama defteri değil bölmenin kopyasını okur (`sectors::GridSplit`).

### 6.9 Kâhin (K10)

- **Tek ağın görüşüdür;** sabit dosya eklenmez. Görünen parçalar `parts_words`'ün biçimindedir (T1.5a): yüz yerine yüz kimliği, sahipler ve anahtarlar genel kimliklerle; parçalar yüz kimliğiyle sıralı.
- **`PlaneKey::Other`'ın** yalnız türü karşılaştırılır: sayısı ağa özgüdür (derin köşelerin testi de böyle yapar; `rust/tetra/tests/camera.rs` `plain_parts`).
- **Konumlar** f32 bitleriyle karşılaştırılır. Köşe, öbür ağın doğrularından f64 ile hesaplanır; ayrılırsa kâhin gevşetilmez, durulur ve sorulur (iki ağın kâhini konumları 1e-6·S içinde karşılaştırır).
- **K20.** Aynı düzlemi adlandıran iki kenar anahtarı (göz ve iki kenar bir düzlemde) eş sayılır: adlandırma aday kümesine bağlıdır (B-4).
- **Sınanan** (`rust/tetra/tests/sector_view.rs`). 49 kutuluk ayrık şehir 1×1, 2×2 ve 3×2 hücrede, yedi gözle: ilk hücrede bir çatı, zarın ve hücre köşesinin yakınındaki çatılar, şehrin yukarısındaki küp köşesi, şehrin üstüne kaldırılmış bir kutunun alt köşesi, çatısının köşesi iki zarın kesişimine (göz dört hücrede) ve tek zara (göz iki hücrede) konan kutular. Görünen parçalar tek ağınkidir; taşkının adayları tek ağın görünen her yüzünü aynı bölgeyle, silüetleri görünür koşulu olan her silüeti içerir; ortak silüetlerin koşuları birebirdir (sınırlar aynı yön); her gözden 120 rastgele parçada hücrelerden ilk kesilme tek ağın `sight`'ınınkidir. Görüşü dolduran, zarlarla bölünmüş bir duvar tanık ışınıyla görülür, fazla aday tanıkla gizli bulunur. Görüş 1, 2, 6 ve 12 işçide aynıdır, çalışma alanından bağımsızdır, ağları değiştirmez; tek hücre tek ağın taşkını ve kamalarıdır. Bozma denemeleri (devir kapalı, köşe sırası yok, başka evin izleri atlanmış, kapalı parça dışındaki açık parçalar alınmış) yakalandı.
- **Gözlenen** (test çıktısı). Kapı tutucudur: 49 kutuda hücreli adaylar tek ağınkinin 1,0–3,6, silüetler 1,0–2,7 katıdır; 1.600 kutuda bazı gözlerde biraz azdır (2.880 / 2.886: görünmeyenler). Göz başına 14–4.247 hayalet demet, 102–2.086 devir (49 kutu); zarın üstündeki gözlerde üçer kama düzlemi zarın düzlemidir. Tanık ışını yalnız duvar sahnesinde gerekir.

### 6.10 Riskler

- Hayaletin, kapının ve geniş tamsayılı yönlerin maliyeti ölçüldü (T1.6c; "9."): 1.600 kutuda görüşün süresini değiştirmez, 49 kutuda payı büyüktür.
- Göz zarın ya da iki zarın kesişiminin üstünde, Π'nin bir zarı içermesi: sınandı ("6.9").

## 7. Zamanlama ve yüke göre bölme

`hucre-zamanlama.md`'dedir (T1.8): hücreler görüşün işçi havuzunda birim olarak koşar; adımdaki poz sayısı eşiği aşan hücre zarla bölünür, sakinleşen zarlar kalkar; yeni hücreler kararın adımında kurulur ve devralır.

## 8. Aynı ağ ve kâhin (K4, K10)

- **Tek dünya değişmez.** Varsayılan yol tek dünyadır; bugünkü sabit dosyalar etkilenmez.
- **Hücreli sahnenin kâhini tek dünyadır.** Aynı nesneler ve pozlarla evin raporladığı temsiller, örtüşmeler, olaylar ve temaslar tek dünyanınkiyle kimlikler dışında birebirdir; görüş de ("6.").
- **Olaylar defterdedir.** Defter olayları birleşen örtüşmelerden dünyanın yöntemiyle çıkarır: her çift son gözlenen hâline göre, ağ dışı nesnesi olan çiftin hâli taşınır (`observed_events`). Hücrenin kendi olayları girişin dinlenme pozundaki ara hâlini de görür; kullanılmaz.
- **Sınandı** (T1.3b; `rust/tetra/tests/sectors.rs`). 49 kutuluk ayrık şehir 1×1, 2×2 ve 3×2 hücrede, her hücre kendi iş parçacığında, 84 adım: bir kutu çatıların üstünden zarları geçip döner; zarın üstündeki kutu döner ve yükselir; iki kutu zarın üstünde, köşenin üstünden birbirinin içinden geçip döner; bir kutu köşede durur. Yüklemeden ve her adımdan sonra her kopyanın temsili, birleşen örtüşmeler, olaylar, temaslar ve ağ dışı nesneler (kuralıyla: ileti hücrenin kendi adım numarasını yazar) tek dünyanınkidir. Bütün değişiklikler yerel yoldandır. Zarın üstündeki kutu taşınmaz. Hata ayıklama derlemesinde her karede her hücrenin ağı denetlenir. 2×2'de 13 giriş, 13 çıkış ve sıra için 4 yeniden ekleme, 3×2'de 10, 10 ve 2 olur. Tek hücre tek dünyanın özetini verir; özetler iki paralel koşuda ve sıralı koşuda aynıdır.
- **Ağ hücre başınadır** ve tek küpün ağından farklıdır. Hücrenin ağı kendi çağrı dizisinin işlevidir: aynı bölme, her iş parçacığı sayısında ve sıralı koşuda aynı ağ özetlerini verir.
- **Sabit dosya.** Hücreli sahneye sabit dosya eklenmesi kullanıcıya sorulur (K10).

## 9. Beklenen kazanç

| İş | Bugün (tek dünya) | Hücrelerle | Tür |
|---|---|---|---|
| Tek adım | 0,81–0,95 ms | Değişmez | Ölçüldü |
| Çok gövdenin aynı karede adımı | 1.600 kutuda 200 kutu: 209–217 ms | Dengeli: 2 / 4 / 6 / 12 hücrede 1,28–1,32 / 2,52–2,53 / 3,73–3,83 / 5,05–6,15 kat | Ölçüldü (T1.2) |
| Geçiş olan kare | 1.600 kutuda çatıların üstündeki 10 / 32 kutu: 54–88 / 95–126 ms | 4 hücrede geçişsiz 8,2–8,6 / 39–40 ms; geçişli 10,7–21,2 / 37,6–59,2 ms | Ölçüldü (T1.3c) |
| Toplu yükleme | 1.600 kutu 548–552 ms | 2 / 4 / 6 / 12 hücrede 1,51–1,57 / 2,89–2,92 / 4,35–4,41 / 8,03–8,19 kat | Ölçüldü (T1.2) |
| Kamera görüşü | 1.600 kutuda 0,4–10 s | Hücreli görüş 10 işçide tek ağınkinin 0,9–1,2, hücre içi çatıda 4,6–6,0 katı (`konili-taskin.md` "9.") | Ölçüldü (T1.9d) |
| Bellek | 1.600 kutu: canlı 18,1 MB, tepe 21,1 MB | Hücrelerin toplamı canlı 0,97–1,07 kat, tepe 20,6–24,2 MB; tetlerin toplamı 0,96–0,99 kat | Ölçüldü (T1.2) |

- **Ölçüm** (T1.2b; 1.600 kutuluk ayrık şehir, 19.200 üçgen; her hücre kendi iş parçacığında; üç koşu). Kare, emirlerin gönderilmesinden son yanıta kadardır (bariyer dahil); dengeli karede şehre yayılmış 200 kutu aynı karede poz alır, tek dünyada tek `set_poses`.
- **Karar (T1.2).** 4 hücrede dengeli adım karesi 2,52–2,53 kat (eşik 2), toplu yükleme 2,89–2,92 kat (eşik 2,5): eşik aşıldı, T1.3'e geçilir.
- **2 hücre 1,3 kat verir.** Görüşün işçilerindeki gibi (`olcum-tabani.md` "4."): Windows iki iş parçacığını önce aynı çekirdeğin iki mantıksal işlemcisine koyuyor (tahmin).
- **Hareket tek hücrede toplanırsa** hızlanma yoktur: 200 kutu tek hücrede poz alınca kare 175–218 ms, tek dünyanın dengeli karesi kadardır. Aynı kutular tek dünyada 1,55–1,81 kat uzun sürer: komşu kutular birlikte oynayınca tek dünyanın adımı büyür, hücrede büyümez (açıklanmadı; adımın dünyayla büyüyen payı olabilir, tahmin).
- **Tek kutunun karesi** hücrelerde tek dünyanın adımı kadardır (0,9–1,3 ms); bariyer payı 0,02 ms.
- **Boş küp** 6 tettir: hücre başına küpün payı yoktur. Tetler hücrelere bölünür (12 hücrede ortalama 7.559, tek dünyada 94.019).
- **Aktarımın ölçümü** (T1.3c; 1.600 kutuluk ayrık şehir, 2×2 hücre, giriş 0,5, çıkış 2; dört koşu, her birinde üç döngünün ortancası). Sütun 19'un kutuları (x = 200 zarının solunda; y = 200 zarının yanındaki satırlar dışarıda) çatıların üstüne kalkar ve beş kareyi döner: içinde (1 yükselir, taşınmaz), zara (ortası zarda: her biri öbür hücreye girer), öteye (kendi hücresinden çıkar), yeniden zara (ilk hücresine girer), eve (öbür hücreden çıkar). Kare, defterin planından birleştirmenin sonuna kadardır.
- **Geçiş kareyi en çok 2,5 kat uzatır.** 1 kutuda geçişli kare geçişsizinden uzun değildir (2,0–3,0 ms): giriş ve çıkış öbür hücrede paralel koşar. 10 kutuda geçişsiz kare 8,2–8,6 ms, girişli 10,7–13,8 ms, çıkışlı 17,6–21,2 ms; 32 kutuda 39–40, 37,6–59,2 ve 40,1–52,2 ms. Hücrelerin toplam işi kutu başına geçişsiz 1,6–2,2 ms, geçişli 3,4–5,2 ms'dir.
- **Tek dünya bu karelerde daha yavaştır** (B-3): aynı adımlar 1 / 10 / 32 kutuda 3,5–4,4 / 54–88 / 95–126 ms. Geçişli kare de tek dünyanınkinin altındadır.
- **Çift tutulan pay.** Yüklemede 1.600 kutunun hiçbiri iki hücrede değildir (giriş 0,5, çıkış 2). Gezintide payı uzaklıklar belirler.
- **Uzaklıkların etkisi** (20 kutu çatıların üstünde x boyunca, zarın 12 birim yakınında birer birim rastgele yürür; 60 kare; iki koşu, sayılar belirlenimcidir). Tek dünya aynı gezintide 5,26–5,36 s'dir.

| Giriş / çıkış | Giriş + çıkış | İki hücredeki kutu | Kutuyu tutan hücre | Karelerin toplamı | Hücrelerin işi |
|---|---|---|---|---|---|
| 0 / 0 | 36 + 29 | %18 | 1,18 | 1,55 s | 3,3 s |
| 0,5 / 0,5 | 45 + 38 | %21 | 1,21 | 1,56–1,57 s | 3,5 s |
| 0,5 / 2 | 25 + 18 | %25 | 1,25 | 1,53–1,55 s | 4,0 s |
| 0,5 / 5 | 17 + 6 | %36 | 1,36 | 1,56–1,59 s | 3,9 s |
| 2 / 8 | 12 + 8 | %62 | 1,62 | 1,53–1,55 s | 4,6–4,7 s |

- **Okunuşu.** Çıkış uzaklığı büyüdükçe aktarım azalır (65'ten 20'ye), kopyalar ve hücrelerin toplam işi artar; kare süresi değişmez, çünkü kopyaların adımı öbür hücrelerde paralel koşar. Pay olmadan (giriş = çıkış) giriş uzaklığını büyütmek aktarımı artırır. Testlerin seçimi giriş 0,5, çıkış 2'dir.
- **Görüşün ölçümü** (T1.6c; `rust/tetra/tests/sector_view.rs` `the_views_through_the_membranes_measured`; ayrık şehir, 2×2 ve 3×2, dört göz: hücrenin içi, zarın ve hücre köşesinin yakını, küp köşesi; iki görüş aynı iş dağıtımıyla, 1 ve 10 işçide; tek koşu). 1.600 kutuda tek ağın görüşü 1 işçide 10 ms–9,6 s, 10 işçide 6 ms–1,4 s; hücreli görüş 1 işçide 0,88–1,09, 10 işçide 0,89–1,11 katıdır (yalnız 10 ms'lik bir görüşte 1,3–1,4). 49 kutuda tek ağın görüşü 1–26 ms; hücreli görüş 1 işçide 1,8–3,1, 10 işçide 1,5–2,1 katıdır: fazla adaylar ve hayaletler küçük görüşte pay alır. Tanık ışını gerekmedi; K20'nin eşliği bu gözlerde kullanılmadı.
- **Asıl karşılığı Faz 2'dedir.** Ayrık 102.400 kutu 89,6 s'de yüklenir; bellek bütçesine sığan boyun yüklenmesi tek iş parçacığında saatler sürer (tahmin; `olcum-tabani.md` "5."). Paralel yükleme, hücre başına diske kayıt ve kısmi çizim aynı bölmeyi kullanır (`docs/fikirler.md`).

## 10. Aşamalar

| Aşama | İş | Görev |
|---|---|---|
| H1 | Sabit bölme, aktarımsız: kâhin, tavanın, bariyerin ve belleğin ölçümü, bileşen sayımı | T1.2 (bitti) |
| H2 | Defter, üyelik ve aktarım; kâhin tek dünya; aktarımın ölçümü | T1.3 (bitti) |
| H3 | Zardan geçen görüş ("6."); kâhini tek ağın görüşü, ölçümü | T1.6 (bitti) |
| H4 | İşçi havuzunda zamanlama; yüke göre bölme ve birleştirme ("7.") | T1.8 (bitti) |
| H5 | Görüntüleyiciye bağlama: hücre iş parçacıkları, çizim verisi, paneller (`hucreli-oturum.md`) | T1.7 (bitti) |

Bütün aşamalar bitti ve ölçüldü (K19'un sırasıyla H5, H4). H5'te çift tutulan nesne bir kez çizilir.

## 11. Açık noktalar

1. **Büyük bileşen.** Zeminli, gömülü ve iki karolu şehirde, 200 ve 1.600 kutuda, bütün nesneler tek bileşendir (zemin ya da karolar bağlar); o bileşen bütün hücrelere değer ve bölme kazandırmaz. Ayrık şehirde her nesne kendi bileşenidir; 4 hücrede birden çok alt kutuya değen 200 kutuda %6,5, 1.600 kutuda yoktur (ölçüldü, T1.2c). Bileşeni hücrelere bölmek yol ve k seçimini değiştirebilir: kural değişikliğidir, sorulur. Gömülü 1.600 kutunun tek dünyaya toplu yüklenmesi 81 s, karolu 1.600 kutununki 16–29 s sürdü.
2. **Kimlik sırası.** Eş çemberli döşemede temsil düğüm sırasına bağlıdır. Hücrenin dünyası genel kimlikleri kullanır ("5."; K38): sıra genel sıradır, yeniden ekleme kalktı (T1.21).
3. **Sahne noktaları.** Hangi hücrenin ağına girecekleri yazılmadı; aday, alt kutusuna düştükleri hücredir.
4. **Girişin bedeli.** Giriş iki yerel değişikliktir: dinlenme pozunda ekleme, sonra adım ("5."). Nesneyi pozuyla ekleyen bir dünya yöntemi girişi tek değişikliğe indirir; dünyanın değişmesidir, sorulur.
5. **Kapsam.** Defter yüklemeyi, adımı ve zarflı yarık kipini (T1.14) bilir; sahneden nesne çıkarma, dolu işareti, yarığın düzeyleri ve sahne noktaları yazılmadı. Yerleşme ağa bağlıdır: tek dünyada ağ dışı kalan nesne hücrenin ağında yerleşebilir ya da tersi; kâhin ayrılırsa bulgudur. Ayrık şehirde ağ dışı nesne çıkmadı.
