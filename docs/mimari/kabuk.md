# Kabuk: Rust'ta yerel görüntüleyici

Tür S (K6, K7, K8; T0.2). Kabuk Rust'ta yazılmış yerel bir görüntüleyicidir. Bu belge kabuğun yapısını, araçlarını, çekirdeğe bağlantısını, iş parçacıklarını, çizim verisinin yolunu ve ilk denemenin (T0.2) ölçümlerini yazar. Seçeneklerin karşılaştırması K6'dadır.

## 1. Yapı

Pencere, paneller, çizim ve çekirdek tek Rust sürecindedir ("3."). Görüntüleyici çekirdeği doğrudan çağırır ("4."); çekirdek kendi iş parçacığında çalışır ve çizim onu beklemez ("5."). Çizim verisini görüntüleyici ağın yapılarından doldurur ("6."). glb dosyasını Rust okur (`glb-ve-nesneler.md`).

## 2. Kabuğun işi

- Pencereyi açmak, sahneyi çizmek ve panelleri göstermek.
- Çekirdeği yerel derlemeyle çalıştırmak.
- Dosyalara erişmek (glb, ileride sahne ve ağ kaydı).
- İş parçacıklarına yer vermek (`paralellik.md`).

## 3. Seçilen kabuk (K6)

Tek süreç, tek dil: uygulama Rust'tır; web teknolojisi ve JS yoktur.

| İş | Araç | Sürüm | Not |
|---|---|---|---|
| Grafik | wgpu | 30.0.2 | Direct3D 12 ve Vulkan üstünde çalışır (ikisi de denendi); gölgelendirici WGSL'dir |
| Pencere ve girdi | winit | 0.30.13 | 0.31 beta'dır; egui-winit 0.30'u ister |
| Paneller | egui, egui-wgpu, egui-winit | 0.37.0 | Anlık kip arayüz; kendi döngümüzün bir wgpu geçişidir |
| Bayt görünümü | bytemuck | 1.25 | GPU tamponuna yazılan dizilerin bayt dilimi |
| glb okuma | Rust | — | Elle yazıldı, dış kasa yoktur (T0.7a; `glb-ve-nesneler.md`) |

- **Hesaptan ekrana yol.** Çekirdek, wgpu, sürücü; arada başka katman yoktur.
- **Araçlar doğrulandı** (T0.2; "9."). Kullanıcı sürümleri ve getirdikleri ara katmanı onayladı (2026-11-13). Yeni bağımlılık ya da sürüm değişikliği eklenmeden önce kullanıcıya söylenir.
- **Yalnız gereken özellikler** (`rust/tetra-viewer/Cargo.toml`). wgpu'da dx12, vulkan ve wgsl; egui-winit'te pano, bağlantı açma ve erişilebilirlik köprüsü kapalıdır. Windows'ta geçişli 115 kasa gelir; çekirdeğin dış bağımlılığı yoktur.
- **wgpu'nun katmanları.** wgpu-core (doğrulama, kaynak izleme), wgpu-hal, Direct3D 12 ya da Vulkan, sürücü. naga gölgelendiriciyi boru hattı kurulurken arka ucun diline çevirir; kare başına çeviri yoktur.
- **Arka uç.** İkisi açıkken wgpu bu makinede Vulkan'ı seçer; `--backend dx12|vulkan` birini zorlar. Kare süreleri yakındır ("10.2"). Direct3D 12'de gölgelendirici derleyicisini wgpu ortama göre seçer (B-1).
- **Çizim döngüsü bizdedir.** egui'nin hazır çatısı (eframe) kullanılmaz: pencereyi winit açar, kareyi `gpu.rs` çizer, egui karenin ikinci geçişidir. wgpu'nun iki eşzamansız çağrısı (bağdaştırıcı, aygıt) elle yazılmış küçük bir bekleyiciyle biter; ek kasa yoktur.
- **Daha alt katman.** Ham Vulkan ya da Direct3D 12 yalnız wgpu ölçümde sınırlarsa ele alınır (`docs/fikirler.md`).
- **Oyun motoru kullanılmaz.** Kendi sahne modeli yeni bir ara katmandır; dünyayı çekirdek tutar.

## 4. Çekirdeğe bağlantı

- **Doğrudan Rust.** `tetra` düz bir Rust kitaplığıdır; görüntüleyici onu bağımlılık olarak alır ve `tetra::world::World`'ü doğrudan çağırır.
- **Arada arayüz katmanı yoktur.** Görüntüleyici çekirdeğin Rust türlerini kullanır; C arayüzü, metin ya da kopya yoktur.
- **Sürüm uyumu derleme zamanındadır.** Çekirdek aynı çalışma alanının kasasıdır (`rust/tetra`, K9); çalışma zamanında sürüm denetimi gerekmez.
- **Sabit dosyaların çağrıları.** Kâhinin sabit dosyaları başlıklarında çağrı dizilerini yazar. Aynı ağ denetimi diziyi `World`'ün yöntemleriyle yineler; çağrı karşılıkları `docs/test-ve-dogrulama.md` "3."tedir.

## 5. İş parçacıkları ve iki kare (K7)

| İş parçacığı | İşi |
|---|---|
| Ana | Pencere, girdi, paneller, çizim karesi (saniyede en az 60) |
| Çekirdek | Dünyanın tek sahibi: yükleme, adım, kamera görüşü (çekirdek karesi, saniyede en az 20) |
| Görüşün işçileri | Görüşün kamaları ve düzenlemeleri (T1.1b, T1.1c; `pool.rs`); öbür iş birimleri Faz 1'in sonraki aşamalarındadır (`paralellik.md`) |

- **Çizim çekirdeği beklemez.** Ana iş parçacığı çekirdeğin son biten sonucunu çizer; uzun yükleme ya da bütçeyi aşan görüş pencereyi ve kamerayı kilitlemez (ölçüm "10.2").
- **Dünya çekirdek iş parçacığında yaşar** (`worker.rs`). K21'den beri iş parçacıkları arasında taşınabilir (yüzeyler `Arc`; `paralellik.md` "4."). Hücreli sahnenin dünyaları da onundur; adımda hücrelerin kalıcı iş parçacıklarına taşınıp döner (T1.7a; `hucreli-oturum.md` "1.").
- **Görüşün işçileri** (T1.1b, T1.1c; `pool.rs`). Görüş kamalarını ve aday parçaların düzenlemelerini `--view-threads <n>` iş parçacığında yapar (varsayılan: mantıksal işlemci sayısının iki eksiği, bu makinede 10; "10.7"); çekirdek iş parçacığı bunlardan biridir, öbürleri kalıcı işçilerdir ve koşul değişkeniyle uyanır. Çekirdek iş parçacığı görüşte kamaları ve düzenlemeleri işçilere ödünç verir (`ViewWork`; `paralellik.md` "4."): işçiler ağı, taşkını ve kamaların sonuçlarını yerinde okur, dünya çekirdek iş parçacığından çıkmaz. Boşalan iş parçacığı sıradaki birimi alır (düzenlemelerde en çok kesileni önce); her işçinin kendi kama çalışma alanı vardır; sonuçlar tek iş parçacığındaki sırayla toplanır, görüş işçi sayısından bağımsızdır. Görüş, bütün işçiler işini bırakmadan dönmez; işçinin paniği çekirdek iş parçacığında yeniden kaldırılır. Hücreli sahnenin zarlardan geçen görüşü de birimlerini aynı işçilere dağıtır (`SectorWork`; T1.7c1); hücrelerin emirleri de bu işçilerde koşar (T1.8a; `hucre-zamanlama.md` "2.").
- **Kasadaki tek `unsafe`.** Kalıcı işçiye ödünç verilen işin ömrü silinir (`Pool::broadcast`): güvenli Rust, iş parçacığından kısa yaşayan bir ödüncü ona veremez. Güvence bekleyiştir: tur, bütün işçiler işten çıkmadan ve iş geri alınmadan bitmez; çağıranın kendi payı paniklese de bekler. Kural K14'tür: görüntüleyicide `unsafe` yalnız bu modüldedir ve her kullanımın gerekçesi yorumdadır; kasanın bütün hedeflerinde `unsafe_code` yasaktır (`Cargo.toml`), havuzun modülü ayrıktır (`lib.rs`). Çekirdekte `unsafe` yoktur.
- **Komut ve sonuç.** Paneller komutlarını bir kuyruğa koyar; çekirdek iş parçacığı onları geliş sırasıyla oturumun isteklerine çevirir (`session.rs`). Çekirdek en son çizim verisini, görüşü ve durum satırlarını tek gözlü bir yuvaya bırakır; ana iş parçacığı karenin başında yuvayı boşaltır. Kilit birkaç taşıma süresince tutulur; ana iş parçacığı dünyaya dokunmaz.
- **Oynatma çekirdektedir.** Oynatılan nesne her çekirdek karesinde çemberinde bir adım atar (`hareket-paneli.md` "3."). Çekirdek çizimin önüne geçmez: son çizim verisi alınmadan yenisini üretmez ve o sırada uyur.
- **Bir seferde bir adım.** Kaydırıcının pozu, çekirdek gönderilenleri bitirince gider; kuyruk birikmez.
- **Kamera çekirdek iş parçacığındadır** (T0.5a; `camera.rs`). Panel kameranın girdilerini gönderir: göz numarası, bakış (merkeze ya da iki açıyla), dikey açı, en-boy. Çekirdek iş parçacığı gözü köşenin kararlı anahtarıyla tutar (`World::hold`, `resolve`): nesnesiyle taşınan göz her değişiklikten sonra yeniden bulunur, yeni sahnede aynı numaralı köşedir. Merkeze bakan kameranın açıları gözün o anki görüntüleme konumundan çevrilir (0,1 derece). Kameranın bugünkü hâli durumla panele döner. Gezerken göz serbesttir, ağda bulunan bir ızgara noktasıdır (`gezer-kamera.md`).
- **Görüş karenin sonunda bir kez alınır.** Sürekli yenileme açıkken, ağ ya da kamera son görüşten beri değiştiyse çekirdek karesinin sonunda görüş alınır; bir karenin değişiklikleri tek görüş verir. Kapalıyken son görüş kalır; yalnız istenince alınır. Göz bulunamazsa ya da çekirdek kamerayı reddederse satır nedeni yazar ve çizim silinir. Başka bir dünyanın görüşü ekranda bırakılmaz.
- **Büyük şehir.** 400'den çok nesneli şehir yüklenince açık olan sürekli yenileme kapanır ve kayda yazılır. Pencere kilitlenmez, ama çekirdek her değişiklikten sonra görüş süresince (saniyeler) geride kalırdı.
- **Kapanış.** Pencere kapanınca çekirdeğin süren işi beklenmez.
- **Zaman aşımıyla beklenmez.** Çekirdek iş parçacığı koşul değişkeniyle uyandırılır. Windows'ta kısa bir zaman aşımı zamanlayıcı adımına (~16 ms) yuvarlanır: 1 ms'lik bekleyiş oynatmayı saniyede ~60 çekirdek karesine kilitliyordu.
- **Belirlenimcilik.** İsteklerin sırası çağrı dizisidir; aynı dizi aynı ağı verir (K4). Sabit dosyanın bir şehri çekirdek iş parçacığında da aynı özeti verir (`tests/worker.rs`).

## 6. Çizim verisinin yolu

- **Çekirdeğin paketleri.** Çekirdek üç paket üretebilir: çizim paketi (bütün ağ), yüzey paketi, kamera paketi (`tetra::inspect` `draw_packet`, `surface_packet`, `camera_packet`).
- **Masaüstünde iki aday ölçüldü** ("10.2"). (a) Aynı paketler çekirdek iş parçacığında üretilir ve GPU tamponuna yazılır. (b) Görüntüleyici ağın yapılarını okur ve yalnız çizdiğini yazar.
- **Seçilen yol (b)'dir** (`draw.rs` `mesh_draw`). T0.2'de doldurması (a)'nın 4,3 katı hızlı çıktı: paket bütün dizilerini her seferinde kurar. Çalışma zamanında paket üretilmez.
- **Hücreli sahne** aynı biçimde dolar: hücrelerin ağ dizileri art arda, yüzeyler tek dünyanınki gibi (`hucreli-oturum.md` "6."; T1.7b).
- **(a) kâhindir.** Görüntüleyicinin geometri dizileri çekirdeğin paketindeki karşılığıyla birebirdir (`tests/draw.rs`). Yüzey üçgeni kaydında çizime özgü isteğe bağlı bir malzeme rengi alanı bulunur.
- **Yalnız açık katmanlar** (T0.4a; `draw.rs` `Fill`). Paneller açık katmanları bildirir; çekirdek yalnız onların dizilerini doldurur: kenarlar ve dereceleri, işaretli yüzler, ağdaki kısıt kenarları ve durumları, köşe bayrakları, yüzeyler (üçgenler, kısıt kenarları, ağ dışı nesneler). Katman açılınca veri ağ değişmeden yeniden dolar ("10.4").
- **GPU dizileri olduğu gibi alır.** Konumlar bir depolama tamponundadır; her kayıt (kenar, yüz, üçgen, kısıt kenarı, köşe) bir örnektir ve köşe gölgelendiricisi köşeleri kimliklerinden bulur (`shaders/scene.wgsl`). CPU'da üçgen açılmaz, ana iş parçacığı yalnız kopyalar.
- **Katmanlar ve sırası** (T0.4b; `gpu.rs`). Tetler nesne olarak çizilmez: ağ kenarlarıyla görünür. Önce derinlik yazanlar: köşeler, küp, yüzeylerin kısıt kenarları. Sonra karışanlar (derinlik yazmaz): işaretli yüzler, nesne yüzeyleri ve ağ dışı nesneler, tet kenarları, görüşün hücreleri. En üstte derinlik sınamasız çizilenler: ağdaki kısıt kenarları ile ek ve kesişim noktaları, kesişim eğrileri, görüşün çizgileri.
- **Görüntüleme dönüşümleri gölgelendiricidedir:** kesme düzlemi (ötedeki yüz, kenar ve köşe gizlenir), renk kipleri (kenarda derece, işaretli yüzde parça ya da nesne) ve ışık. Biri değişince çekirdek çağrılmaz: yalnız karenin değişmezleri değişir.
- **Renk kuralı.** Tonlar kimlikten türetilir (parça, nesne); parça rengi nesne ve dinlenme parçasındandır, hareket eden nesnenin rengi pozla değişmez. HSL renkleri doğrusal uzayda kurulur ve ekrana sRGB'ye çevrilerek yazılır; onaltılık sabitler olduğu gibi yazılır. Işık kameranın yanındadır.
- **Noktalar** örnek başına bir karedir (4 ve 9 piksel); wgpu'da nokta 1 pikseldir.
- **Görüş çekirdeğin paketinden çizilir** (`draw.rs` `view_draw`; T0.5). Kamera paketinin hücreleri yelpazeyle üçgenlenir ve parça renginde çizilir (içten görülen koyu ve soluk); köşeleri çekirdek hesaplar. Üstlerine derinlik sınamasız çizgiler gelir: görünen kısımların sınırı beyaz, izler pembe, silüetler camgöbeği, frustum ve göz sarı. Silüet köşe kimliğiyle gelir; köşeleri ağın çizim verisindeki konumlarındadır. Çizim verisi görüşün kamerasını da taşır (göz, bakış, yukarı, açı). Komşu hücreler köşelerini paylaşır: bir yüzün iç kenarındaki eşdoğrusal köşeler iki yandaki hücrelerin çokgenindedir, yelpazelerde T-kavşak yoktur (T1.5; `gorus-duzenlemesi.md` "5.").
- **Kameradan bak** (`app.rs`). Pencerenin kamerası son görüşün kamerasına oturur: konumu göz, bakış ve yukarı yönü ile dikey açısı görüşünkidir, en-boyu pencereninkidir. Fare kamerayı oynatmaz, frustum ve göz çizilmez; görüş yenilenince kamera onunla gider. Açıkken tet ağı kamerasının en-boyu pencereninkine eşitlenir ve pencere boyunu izler (paneller gizliyken de); kapatınca eski değer ve serbest kameranın duruşu döner. Gezerken pencere gezinmenin pozundan bakar ("Görüşü bekle" seçilmedikçe; `gezer-kamera.md` "4.").
- **Gözdeki kameranın yakın düzlemi 0,0001'dir** (`orbit.rs` `EYE_NEAR`). Şehrin zemin levhası ~0,02, 1.600 kutuluk şehrin bir kutusu ~0,01 genişliğindedir: 0,01'lik bir yakın düzlem içerideki ya da kutunun üstündeki gözün ilk gördüğü yüzeyi keserdi.
- **GPU kâhini** (`oracle.rs`, `gpu.rs` `compare`). Görüşün kamerasından ekran dışında iki kimlik görüntüsü çizilir (480 piksel genişlik): temsil üçgenleri derinlik tamponuyla (ilk vuruş), görünen hücreler derinlik sınamasız. Kimlik pikselin dört baytıdır, enterpolasyonsuz yazılır. Derinlik ters çevrilidir (yakında 1, uzakta 0): kayan noktalı tampon, çok yakın bir yakın düzlemin ardındaki yüzeyleri de sıralar. Karşılaştırma ana iş parçacığındadır: farklı piksel, çevresindeki sekiz pikselden biri iki görüntüden birinde başka kimlik taşıyorsa sınır pikselidir; sınır dışında fark olmamalıdır. Kâhin ağdan bağımsızdır ama kesin değildir.
- **Değişenle orantılı değildir.** Bugün her değişiklikte bütün veri yeniden doldurulur ve yüklenir. İlk evrelerin sahnesinde yeter: 1.600 kutuda bütün katmanlarla doldurma 12,6 ms, yükleme 0,5 ms'dir ("10.5"). Doldurma ağın boyuyla büyür; adım büyümez. Artımlı doldurma ve yükleme Faz 2'nin işidir.
- **Büyük ağ.** Milyonlarca üçgende bütün ağ çizilemez (`docs/fikirler.md` "Büyük ağın kısmi çizimi"). Tamponlar kartın sınırına kadar büyür; sığmayan dizinin katmanı çizilmez (T1.31; `buyuk-sehir.md` "3.").
- **Ortak parça bir kez.** Birden çok nesnenin paylaştığı parça ilk sahibinden çizilir; üçgenin rengi parçasının dinlenme parçasındandır (ilk üçgeninki).
- **Ağ dışı nesne** taralı çizilir; kıvrım kenarları (tek üçgenli ya da düzlemleri bir dereceden çok ayrılan kenarlar) görüntüleme konumlarından seçilir.
- **Yarıklı kabuklar** girdi üçgenlerine kırpılmış parçalarıyla çizilir; parçaları çekirdek keser (`hareket-paneli.md` "7.").
- **Geometri çekirdektedir.** Görüntüleyici ve gölgelendiriciler yalnız görüntüleme dönüşümü yapar (`docs/kurallar.md` "3.").

## 7. Sınır konuları

- **Panik.** Release profili çalışma alanındadır (`rust/Cargo.toml`): `panic = "abort"`; çekirdeğin paniği süreci kapatır. Geri saran derlemede (`panic = "unwind"`) çekirdek iş parçacığı paniği yakalar, dünyayı atar ve yenisini kurar (yarıda kalan dünyaya güvenilmez); pencere yaşar, ama çekirdek yavaşlar ("10.3"). Kullanıcı `abort`'u seçti (K12): panikte uygulama kapanır. Yakalama kodu iki profilde de durur (`worker.rs`); test derlemesi geri sarar ve yakalamayı sınar.
- **Panik kaydı** (K12; `record.rs`). Süreç başlarken kurulan kanca, panikte tarihi, iş parçacığını, yeri, iletiyi ve çekirdeğin işlemeye aldığı son 64 komutu `tetra-viewer-panic.txt`'e ekler: ikilinin klasöründe, yazılamazsa geçici klasörde. Oynatmanın adımları sayılır, yazılmaz. Aynı komutlar aynı sırayla hatayı yeniden üretir (K4).
- **Aynı ağ.** Görüntüleyici çekirdeği nasıl çağırırsa çağırsın, aynı çağrı dizisi sabit dosyalardaki ağ özetini verir (K4, K10).
- **Dış bağımlılık.** Çekirdeğin dış bağımlılığı yoktur; masaüstününki vardır. Her biri eklenmeden önce adı, sürümü ve getirdiği ara katman kullanıcıya söylenir (K8).
- **Taşınabilirlik.** wgpu ve winit öbür işletim sistemlerinde de çalışır (bilinen); ilk sürümün kabulü Windows'tur (K3).

## 8. Görüntüleyicinin yazımı

- **Sıra.** T0.2 en küçük görüntüleyiciyi kurdu: Sahne, Şehir, Hareket, Kamera görüşü, Görünüm ve Ölçüm panellerinin en küçük hâli. Görünüm (T0.4), Kamera görüşü (T0.5), Hareket (T0.6; `hareket-paneli.md`), Nesneler panelleri ile Sahne'nin glb yüklemesi (T0.7; `glb-ve-nesneler.md`) ve Kurma, Denetim, İstatistik (T0.8; `kurma-denetim-istatistik.md`) tamdır: Faz 0 bitti. Sahne hücrelerinin görüntüleyiciye bağlanması T1.7'dedir (`hucreli-oturum.md`; T1.7a bitti).
- **Paneller** sahnenin üstündedir; düzenleri, bölüm grupları, Kamera görüşü bölümü, sayı alanı, sahnenin üstündeki satır ve oturumlar arasında kalan durum `paneller.md`'dedir.
- **Kasa düzeni.** Tek kasa (`rust/tetra-viewer`), kitaplık ve ikili. Pencere istemeyen modüller wgpu, winit ve egui'ye bağlanmaz ve penceresiz sınanır.

| Modül | İşi | Pencere ister |
|---|---|---|
| `session.rs` | Oturum: dünyanın sahibi, panellerin istekleri | Hayır |
| `worker.rs` | Çekirdek iş parçacığı: komut kuyruğu, sonuç yuvası, oynatma, panik | Hayır |
| `camera.rs` | Tet ağı kamerası: panelin girdileri, iki açı, gözün izlenmesi | Hayır |
| `draw.rs` | Çizim verisi: açık katmanların dizileri, renkler, görüşün çizimi | Hayır |
| `oracle.rs` | GPU kâhini: kimlikli üçgenler, iki görüntünün karşılaştırılması | Hayır |
| `measure.rs` | Pencere olmadan çekirdek ölçümü | Hayır |
| `orbit.rs` | Serbest kamera; verilen bir kameranın izdüşümü | Hayır |
| `gpu.rs`, `shaders/` | wgpu: tamponlar, boru hatları, kare | Evet |
| `motion.rs` | Hareket paneli: kaydırıcıların pozu, oynatmanın çemberi, satırların ve kaydın sözcükleri | Hayır |
| `log.rs` | Uyarılar ve bildirimler: türler, renkler, son 500 kayıt | Hayır |
| `glb.rs`, `json.rs` | glb okuyucusu (bayt alır, dosya açmaz), örnek listesi ve klasörü; altındaki JSON okuyucusu | Hayır |
| `objects.rs` | Nesneler paneli: rapor, yerleşme ve toplam satırları, liste, değişikliğin satırı, yüzey uyarıları (`glb-ve-nesneler.md`) | Hayır |
| `stats.rs` | Denetim ve İstatistik panelleri: ihlal listesi, ağın sayıları (`kurma-denetim-istatistik.md`) | Hayır |
| `panels.rs` | egui panelleri: iki panel, sekmeleri, bölüm grupları, sahnenin üstündeki satır (`paneller.md`) | Evet |
| `widgets.rs` | Panellerin oklu sayı alanı, isteğe bağlı kaydırıcısıyla | Evet |
| `settings.rs` | Panellerin oturumlar arasında kalan durumu: metni ve dosyası | Hayır |
| `ai.rs` | Yapay zekâ görüşü paneli: model klasörü, kipler, eşik, satır ve ölçü, eğitimin çerçevesi ve dışı (`yapay-zeka-gorusu.md`) | Evet |
| `app.rs` | Pencere, olaylar, kare döngüsü, ölçüm betiği | Evet |
| `png.rs` | Yakalanan karenin dosyaya yazımı | Hayır |
| `record.rs` | Panik kaydı: kanca, son komutlar, dosya | Hayır |
| `pool.rs` | Görüşün işçileri: kalıcı iş parçacıkları, kamaların ve düzenlemelerin dağıtımı | Hayır |
| `sectors.rs` | Hücreli sahne: defter, hücre dünyaları, hücre başına kalıcı iş parçacığı (`hucreli-oturum.md`) | Hayır |

- **Kalıcı olan.** Oturum, çekirdek iş parçacığı, çizim verisi, GPU tamponları ve gölgelendirici, serbest kamera ve ölçüm betiği kalıcıdır. Sahne'nin nokta sahneleri ve Şehir paneli en küçük hâldedir. Sonuç satırlarını çekirdek iş parçacığı metin olarak kurar.
- **Bölünme.** Paneller büyüyünce pencere isteyen modüller ayrı kasaya alınabilir; bugün gerekmez.
- **Tercihler.** Liste ve durum satırı sabit yükseklikli alanda kayar; bir işlem panellerde seçilen seçenekleri kendiliğinden değiştirmez (`CLAUDE.md` "Kullanıcının çalışma tercihleri").

## 9. T0.2'nin doğruladıkları

1. **Araçlar.** wgpu 30.0.2, winit 0.30.13 ve egui 0.37.0 bu makinede derlenir ve pencere açar. Direct3D 12 ve Vulkan ikisi de çalışır ("3.", "10.2"). İkili 11 MB'tır; dış bağımlılıklarla ilk release derlemesi ~2,5 dakikadır. Araçlardan hiçbiri yetmez çıkmadı.
2. **Doğrudan çağrı.** Çekirdek Rust'tan doğrudan çağrılır: dünya, şehir, adım, görüş. Ağ özetleri sabit dosyalardakilerdir (K4, K10): nokta sahneleri, hareket dizileri ve şehirler, çekirdek iş parçacığında da ("10.1"; `docs/test-ve-dogrulama.md` "3.").
3. **Çizim verisinin yolu.** (b) seçildi: 1.600 kutuda doldurma 9,2 ms (paketlerle 40 ms), yükleme 0,2 ms ("6.", "10.2").
4. **İki kare.** Çekirdek 9,4 s çalışırken en uzun çizim karesi 4 ms'nin altındadır; dikey eşlemeyle kare 16,7 ms'de kalır ("10.2").
5. **Bir kare, 1.600 kutu** (19.200 üçgen). Adım 1,0 ms, doldurma 9,2 ms, yükleme 0,2 ms, çizim karesi 0,6 ms; görüş 0,39 s (çatı) ile 9,4 s (bütün şehir) arasındadır ("10.1").
6. **wgpu'nun yükü.** Kare başına 0,33–0,38 ms işlemci süresi ("10.2").
7. **Panik.** `abort` profilinde süreç kapanır; `unwind` profilinde yakalanır ve görüş %4–21 yavaşlar ("10.3"). Profil `abort` kalır (K12).

## 10. Ölçüm (T0.2)

Hepsi ölçüldü: K3'ün makinesi, yerel release derleme, 2026-11-13. Komutlar `docs/test-ve-dogrulama.md` "1."dedir.

### 10.1 Pencere olmadan çekirdek (T0.2a)

Görüntüleyici kasası çekirdeği oturum üstünden doğrudan çağırır (`rust/tetra-viewer/src/session.rs`): her istek dünyanın bir yöntemidir. Şehirler, adımlar ve gözler `rust/tetra/tests/scale.rs`'inkilerdir; şehir toplu yüklenir.

| Ayrık şehir | Üçgen | Tet | Toplu yükleme | Adım (ortanca) |
|---|---|---|---|---|
| 200 kutu | 2.400 | 11.238 | 56 ms | 0,81 ms |
| 400 kutu | 4.800 | 23.359 | 118 ms | 0,83 ms |
| 800 kutu | 9.600 | 45.824 | 253 ms | 0,84 ms |
| 1.600 kutu | 19.200 | 94.019 | 562 ms | 0,95 ms |

Adım: şehre yayılmış 200 kutunun altışar adımı. Yükleme üç koşunun en iyisidir.

| Görüş, 200 kutu | Köşe (bütün şehir) | Çatı | Sokak |
|---|---|---|---|
| Ayrık | 281 ms | 25,6 ms | 20,2 ms |
| Zeminli | 72,9 ms | 27,0 ms | 41,4 ms |
| Gömülü | 82,4 ms | 29,2 ms | 5,7 ms |

| Görüş, ayrık şehir | Köşe (bütün şehir) | Çatı | Sokak |
|---|---|---|---|
| 800 kutu | 2,68 s | 90 ms | 257 ms |
| 1.600 kutu | 10,4 s | 399 ms | 870 ms |

Görüş üç koşunun en iyisidir (bir saniyeyi aşan görüşte tek koşu).

- **Doğrudan çağrı yük getirmez.** Çekirdeğin kendi görüş ölçümü (`scale.rs` `view_profile`) aynı gün 200 kutuda köşe gözünde 303 / 82,5 / 91,1 ms, sokak gözünde 22,6 / 43,5 / 6,2 ms verdi: oturumun süreleri onlara eşit ya da altındadır.
- **Adım bütçenin içindedir** ve sahne boyuyla büyümez (200 kutudan 1.600 kutuya 1,2 kat).
- **Görüş bütçeyi aşar.** 10–20 bin üçgende tek kameranın görüşü 90 ms ile 10 s arasındadır; çekirdek karesinin bütçesi 50 ms'dir (K7). Kapatılması Faz 1'in işidir (`paralellik.md` P1).
- **Yukarıdan göz** (T1.4, T1.5). `--measure-core`'un dördüncü gözü (`above`) şehre yukarıdan bakar. 200 kutuda tek işçide ayrık şehirde 180 ms, zeminli ve gömülüde 370 ve 345 ms'dir; T1.5'ten önce 0,86 ve 0,88 s, T1.4'ten önce 10,6 ve 15,9 s'ydi (`olcum-tabani.md` "4.", `docs/bulgular/B-2.md`).
- **Aynı ağ.** Sabit dosyaların çağrı dizileri oturumun istekleriyle yinelenir ve satırlar birebir çıkar: nokta sahneleri, hareket dizileri ve `olcek.txt`'nin şehirleri (`rust/tetra-viewer/tests/same_mesh.rs`).

### 10.2 Pencere ve kare (T0.2b)

Kare ölçümünün betiği (`--measure-frame`; `docs/test-ve-dogrulama.md` "4."): ayrık şehir toplu yüklenir (düşey y), ortadaki kutu oynatılır, çatı ve köşe görüşü alınır. Pencere 1.280 × 800, sahne 950 piksel genişliğinde, 4 örnekli; yüzeyler, tet kenarları ve görüş katmanı açık; kamera döner. RTX 3060; dikey eşleme son evre dışında kapalıdır. Kare süresi iki karenin başlangıcı arasıdır.

| Şehir | Üçgen | Tet | Çizilen kenar | Yükleme | Adım | Çizim verisi (a) paketler | (b) doğrudan | Çatı görüşü | Köşe görüşü |
|---|---|---|---|---|---|---|---|---|---|
| 200 kutu | 2.400 | 10.973 | 12.850 | 53 ms | 0,55 ms | 3,7 ms | 0,78 ms | 23 ms | 252 ms |
| 800 kutu | 9.600 | 45.460 | 53.082 | 253 ms | 0,65 ms | 18,9 ms | 4,3 ms | 89 ms | 2,5 s |
| 1.600 kutu | 19.200 | 93.321 | 108.904 | 536 ms | 1,0 ms | 40,1 ms | 9,2 ms | 388 ms | 9,4 s |

Çekirdek iş parçacığının süreleri (ortanca; Vulkan koşusu). Düşeyi y olan şehrin ağı "10.1"dekinden başkadır (girdi başka); süreler yakındır.

| Çizim karesi, 1.600 kutu | Vulkan | Direct3D 12 |
|---|---|---|
| Kare, çekirdek boşta (ortanca) | 0,59 ms | 0,62 ms |
| Kare, oynatma sürerken | 0,61 ms | 0,65–0,68 ms |
| 536 ms'lik yükleme sürerken: ortanca, en uzun | 0,39 / 0,86 ms | 0,48 / 3,2 ms |
| 9,4 s'lik köşe görüşü sürerken: ortanca, %99, en uzun | 0,57 / 1,4 / 2,4 ms | 0,63 / 3,1 / 4,0 ms |
| Dikey eşlemeyle, 0,4 s'lik çatı görüşü sürerken: ortanca, en uzun | 16,7 / 17,3 ms | 16,7 / 18,3 ms |
| Paneller (egui: geçiş ve üçgenleme) | 0,17 ms | 0,18 ms |
| wgpu çağrıları: doku alma, kayıt, gönderme, sunma | 0,16 + 0,04 + 0,08 + 0,10 ms | 0,01 + 0,06 + 0,14 + 0,12 ms |
| Yükleme (b): 1,60 MB | 0,17 ms | 0,13 ms |
| Yükleme (a): 2,26 MB | 0,23 ms | 0,16 ms |

- **Çizim çekirdeği beklemez.** Yükleme ve görüş sürerken kare süresi boştaki kareden ayrılmaz; en uzun kare 4 ms'nin altındadır. Dikey eşlemeyle kare 60 Hz'lik ekranın 16,7 ms'sinde kalır.
- **Çizim karesi.** Dikey eşleme kapalıyken saniyede 1.200–1.600 kare (800 kutuda ~2.200, 200 kutuda ~2.400). Kareyi işlemci sınırlar: paneller 0,17 ms, wgpu çağrıları 0,33–0,38 ms.
- **wgpu'nun yükü** (K8). Kare başına 0,33–0,38 ms işlemci süresi (200 kutuda 0,20 ms): 16,7 ms'lik karenin %2'si. Sahnenin dört çizim çağrısı ve panellerin geçişi içindedir.
- **Çekirdek karesi, görüş yokken.** 1.600 kutuda adım 1,0 ms ve doğrudan doldurma 9,2 ms: oynatmada saniyede 92 çekirdek karesi ölçüldü; paketlerle 24.
- **Çekirdek karesi, görüşle.** Çatı görüşü 800 kutuda 89 ms, 1.600 kutuda 388 ms'dir: bütçeyi (50 ms) görüş aşar ("10.1").
- **Çizim verisinin iki yolu.** Doğrudan yol paketlerin 4,3–4,8 katı hızlı dolar; yüklenen bayt %30 azdır. Doldurma ağın boyuyla orantılıdır (tet başına ~0,1 µs doğrudan, ~0,4 µs paket).
- **Yükleme.** Bütün verinin yeniden yüklenmesi 0,13–0,23 ms'dir; ilk evrelerde artımlı yükleme gerekmez ("6.").
- **GPU belleği.** 1.600 kutuda ağın kenarları ve yüzeyler 1,60 MB veridir (üçgen başına 83 bayt; ayrılan tampon 2,7 MB). Köşe görüşünün 86 bin hücresi 8,0 MB tutar: görüş katmanı ağdan büyüktür.
- **Arka uçlar.** İkisi de aynı görüntüyü ve aynı ağ özetini verir. Direct3D 12'de pencere açılırken bir kare 49 ms, dikey eşlemeye geçerken bir kare 33 ms sürdü; ikisi de çekirdeğin işiyle ilgisizdir. Vulkan'da en uzun kare 5 ms'dir (ilk kare).
- **Görüntü.** Yakalanan karede küp, şehrin yüzeyleri (parça başına renk), tet kenarları, görüşün görünen kısımları ve frustum çizilir; Türkçe harfler doğru basılır.

### 10.3 Panik ve profil (T0.2c)

`--panic-test` betiği 50 kutuluk şehri yükler ve çekirdek iş parçacığından panik ister; `--panic-test-cell` şehri iki hücreye yükler ve ikinci hücrenin iş parçacığından ister (T1.7a).

| Profil | Panikte | Sonra |
|---|---|---|
| `panic = "abort"` (bugünkü) | Süreç kapanır; ileti standart hataya ve kayıt dosyasına yazılır ("7.") | Uygulama yeniden açılır |
| `panic = "unwind"` | Çekirdek iş parçacığı yakalar, dünyayı atar ve yenisini kurar; ileti kayıt paneline düşer | Pencere çizmeyi sürdürür (61 kare sayıldı); yeni şehir yüklenir |

İki profilin hızı: aynı kodun iki derlemesi art arda, `--measure-core 200 1600`.

| İş | abort | unwind | Fark |
|---|---|---|---|
| Adım, 200 / 1.600 kutu | 0,70 / 0,82 ms | 0,71 / 0,84 ms | %1–2 |
| Toplu yükleme, 1.600 kutu | 479 ms | 491 ms | %3 |
| Görüş, 200 kutu: köşe / çatı / sokak | 256 / 22,2 / 18,9 ms | 270 / 23,8 / 19,9 ms | %5–7 |
| Görüş, 1.600 kutu: çatı / sokak | 354 / 762 ms | 412 / 862 ms | %13–16 |
| Görüş, 1.600 kutu: köşe | 8,7 s | 10,6 s | %21 |

- **İkinci tur aynı yönü verdi:** adım %2, yükleme %5, görüş %4–14 yavaş.
- **Koşudan koşuya oynama.** Aynı derleme iki turda %10'a kadar oynadı (makinenin durumu); iki profilin farkı her turda aynı yöndedir.
- **Dünya iki profilde de kaybolur.** Geri sarma yalnız pencereyi ve panellerdeki seçimleri kurtarır.
- **Karar (K12).** `panic = "abort"` kalır; panik iletisi ve son komutlar bir dosyaya yazılır ve kullanıcı uygulamayı yeniden açar. Gerekçe: ölçüt hızdır (K8); çekirdeğin paniği belirlenimci bir hatadır, aynı çağrı dizisi onu yeniden üretir.

### 10.4 Katmanlara göre çizim verisi (T0.4a)

`--measure-draw`: şehir toplu yüklenir (düşey y); her dizi, adını andığı konumlarla birlikte tek başına, sonra hepsi birlikte doldurulur (beş koşunun en iyisi). Ölçüm T0.4a'nındır: "Tetler" sütunu sonradan kaldırılan küçültülmüş tet katmanının dizisidir; "Hepsi" onu da sayar.

| Şehir | Tet | Kenarlar | Tetler | İşaretli yüzler | Kısıt kenarları | Köşeler | Yüzeyler | Hepsi | Hepsinin boyu |
|---|---|---|---|---|---|---|---|---|---|
| Ayrık 200 | 10.973 | 0,81 ms | 0,04 ms | 0,05 ms | 0,01 ms | 0,00 ms | 0,02 ms | 1,28 ms | 0,68 MB |
| Ayrık 800 | 45.460 | 3,58 ms | 0,40 ms | 0,35 ms | 0,04 ms | 0,01 ms | 0,10 ms | 4,73 ms | 2,78 MB |
| Ayrık 1.600 | 93.321 | 7,53 ms | 0,71 ms | 0,73 ms | 0,10 ms | 0,03 ms | 0,29 ms | 11,5 ms | 5,69 MB |
| Gömülü, karolu 200 | 35.688 | 2,77 ms | 0,25 ms | 0,40 ms | 1,26 ms | 0,01 ms | 0,27 ms | 5,12 ms | 2,45 MB |

- **Kenarlar belirler.** Tekil kenarların sıralanması doldurmanın üçte ikisidir; öbür dizilerin toplamı 1.600 kutuda 2 ms'nin altındadır.
- **Kısıt kenarları kesişen sahnede pahalıdır.** Durumu kesişim eğrisi olup olmadığını kenarın halkasından okur (`inspect::segment_status`): gömülü şehirde 1,3 ms.
- **Çekirdek karesi, bütün katmanlar açıkken.** 1.600 kutuda adım 1,0 ms ve doldurma 11,5 ms: saniyede ~80 çekirdek karesi (görüşsüz).
- **Pencerede** (yüzeyler ve kenarlar açık, 1.600 kutu): doldurma 8,7 ms, yükleme 2,26 MB için 0,21 ms; kare ve çekirdek uzun sürerken çizim "10.2"deki gibidir.

### 10.5 Bütün katmanlar açıkken kare (T0.4b)

Ölçüm T0.4b'nindir; `tets` sonradan kaldırılan küçültülmüş tet katmanıdır. `--measure-frame 1600 --show surfaces,edges,tets,marked,constraints,curves,vertices,view`: 93.321 tet (küçültülmüş hâlde 1,1 milyon üçgen), 108.904 kenar, 19.200 yüzey üçgeni; pencere ve betik "10.2"deki gibidir.

| 1.600 kutu, bütün katmanlar | Vulkan | Direct3D 12 |
|---|---|---|
| Kare, çekirdek boşta | 1,07 ms | 1,09 ms |
| Kare, oynatma sürerken | 2,49 ms | 2,51 ms |
| 9 s'lik köşe görüşü sürerken: ortanca, %99, en uzun | 0,80 / 2,9 / 4,0 ms | 0,81 / 2,9 / 16,5 ms |
| Dikey eşlemeyle | 16,7 ms | 16,6 ms |
| Çekirdek: adım ve doldurma | 1,1 + 12,6 ms | 1,0 + 12,3 ms |
| Oynatmada çekirdek karesi (üç saniyede sayıldı) | saniyede 65 | saniyede 68 |
| Yükleme: 5,69 MB | 0,55 ms | 0,38 ms |

- **Eşikler sağlanır** (K7): çizim karesi saniyede 400'ün, görüşsüz çekirdek karesi 65'in üstündedir.
- **Oynatmada kare uzar:** saniyede 65 kez 5,7 MB yüklenir ve bütün katmanlar yeniden çizilir.
- **Direct3D 12'de tek uzun kare.** Görüş sürerken 9.441 karenin biri 16,5 ms sürdü; %99'u 2,9 ms'nin altındadır. Vulkan'da en uzun kare 4,0 ms'dir.
- **GPU belleği.** Ağın ve yüzeylerin tamponları 8,5 MB (5,69 MB veri); köşe görüşünün hücreleri 8,0 MB.
- **Görüntü** yakalanan karelerle denetlendi (`--shot`): gömülü şehir bütün katmanlarla, sahip rengiyle tetler ve kesme düzlemi, kenar derecesi ve nesne rengiyle işaretli yüzler, taralı ağ dışı kutu.

### 10.6 Kamera görüşü ve GPU kâhini (T0.5)

`--shot` ile: şehir ve sahne noktaları yüklenir, kamera komut satırından verilir, görüş alınır ve GPU ile karşılaştırılır (480 × 270 piksel; Vulkan). Göz türleri: nesnelerin dışında, yüzeyde, içeride.

| Sahne | Göz | Görünen parça (içten) | Hücre | Görüş | Dolu piksel | Farklı | Sınır dışında |
|---|---|---|---|---|---|---|---|
| Gömülü 9 kutu, 300 nokta | Küp köşesi 0, merkeze | 13 (0) | 130 | 4,7 ms | 21.339 | 0 | 0 |
| | Çatı köşesi (yüzeyde) | 4 (0) | 11 | 0,3 ms | 68.649 | 0 | 0 |
| | Bir nesnenin içindeki sahne noktası | 3 (3) | 7 | 0,3 ms | 129.600 | 0 | 0 |
| | Zeminin içinde kalan kutu köşesi | 1 (1) | 4 | 0,5 ms | 129.600 | 0 | 0 |
| Gömülü 200 kutu, 2.000 nokta | Küp köşesi 0, merkeze | 40 (0) | 632 | 230 ms | 12.138 | 0 | 0 |
| | Çatı köşesi | 18 (0) | 171 | 25 ms | 129.007 | 5 | 0 |
| | Sokak köşesi | 4 (1) | 15 | 6,2 ms | 129.600 | 0 | 0 |
| | Bir nesnenin içindeki sahne noktası | 1 (1) | 2 | 4,3 ms | 129.600 | 0 | 0 |
| | Zeminin içinde kalan kutu köşesi | 34 (5) | 727 | 247 ms | 129.600 | 8 | 0 |
| Ayrık 1.600 kutu | Çatı köşesi | 33 (0) | 265 | 361 ms | 122.463 | 1 | 0 |
| | Sokak köşesi | 22 (0) | 162 | 814 ms | 70.614 | 1 | 0 |
| | Ek nokta (köşe 32), merkeze | 5 (2) | 17 | 7,3 s | 129.492 | 16 | 0 |

- **Sınır dışında fark yoktur.** Farklı pikseller iki kimliğin sınırındadır. Direct3D 12'de dört göz (gömülü 200 kutu; dışarıda, yüzeyde, içeride iki) aynı sonucu verdi.
- **Yakın düzlem 0,01 iken** içerideki iki gözde 129.600 pikselin 62 bin ve 71 bini farklıydı: nesnenin göze en yakın yüzü kırpılıyordu ("6."). 0,0001 ve ters derinlikle fark sıfırdır.
- **Karşılaştırmanın süresi** 5–11 ms'dir: iki görüntünün çizimi, geri okunması ve piksellerin karşılaştırılması; ana iş parçacığında tek kareyi uzatır.
- **Kameradan bakarken kare** (`--measure-frame 1600`, bütün katmanlar açık, çatı görüşünün kamerası): 0,54 ms (saniyede ~1.800 kare). Öbür evreler "10.5"teki gibidir: boşta 1,06 ms, oynatmada 2,46 ms, dikey eşlemeyle 16,7 ms; çatı görüşü 357 ms, köşe görüşü 8,4 s.
- **Görüşün GPU belleği.** Köşe görüşünün çizim verisi 8,95 MB'tır (hücreler, çizgiler, frustum). Görüşün tamponu en büyük çizim verisinin 1,5 katı ayrılır ve yalnız büyür. Gömülü 200'ün yukarıdan görüşünün çizim verisi T1.5'le 2,16 MB'tan 0,87 MB'a indi (`gorus-duzenlemesi.md` "7.").
- **Görüntü** yakalanan karelerle denetlendi: serbest kamerada göz, frustum, hücreler, silüetler ve izler; kameradan bakışta hücreler kameranın gördüğü yüzeyleri tam kaplar (küp köşesinden ve çatıdan).

### 10.7 Görüşün işçileri (T1.1b, T1.1c)

İşçi sayısına göre görüş `olcum-tabani.md` "4."tedir. Burada pencere ve havuz.

`--measure-frame 1600 --view-threads <n>` (Vulkan, dikey eşlemesiz; ayrık 1.600 kutu, çatı ve köşe görüşü; aralıklar iki ya da üç koşunundur). Tablo T1.1b'nindir: düzenlemeler tek iş parçacığındaydı.

| İşçi | Çatı görüşü | Köşe görüşü | Görüş sürerken en uzun kare: çatı, köşe |
|---|---|---|---|
| 1 | 371 ms | 8,55 s | 1,3–1,5 / 1,6–2,1 ms |
| 6 | 110 ms | 2,78 s | 2,0 / 2,6 ms |
| 8 | 92 ms | 2,42 s | 1,4 / 1,9 ms |
| 10 (varsayılan) | 82–84 ms | 2,21–2,25 s | 1,5–2,6 / 2,8–4,0 ms |
| 11 | 84 ms | 2,33 s | 13,2 / 11,9 ms |
| 12 | 81 ms | 2,23 s | 33,2 / 27,6 ms |

- **Varsayılan 10'dur** (mantıksal işlemcilerin iki eksiği). Bütün mantıksal işlemcilerde çizim iş parçacığı işçilerle yarışır: 12 işçide bir kare 33 ms sürdü. 10 işçi 12'nin hızındadır ve kare saniyede 60'ın içinde kalır (K7). Dikey eşlemeyle görüş sürerken kare 16,7 ms, en uzunu 17,4 ms.
- **Düzenlemeler de işçilerdeyken** (T1.1c; dört koşu): 10 işçide çatı görüşü 75–78 ms, köşe görüşü 1,58–1,59 s; görüş sürerken karelerin %99'u 2,2 ms'nin altında, en uzunu çatıda 2,2–4,1, köşede 5,1–11,2 ms. 8 işçide (iki koşu) 89–92 ms ve 1,81 s, en uzun kare 2,6–4,2 ms. Uzun kareler düzenlemelerin evresindedir; işçiler bellekten çok ayırır, çizim iş parçacığı yığında bekliyor olabilir (tahmin).
- **Havuzun turu.** Boş bir işin turu 6 işçide 8,6 µs, 12'de 22,6 µs; her tur için iş parçacığı açmak 193 µs ve 388 µs (`pool.rs` `what_a_round_costs`; K14).
- **GPU kâhini** (`--shot … --compare`, varsayılan işçiler): gömülü 200 kutu ve 2.000 noktada küp köşesi, çatı, sokak ve zeminin içindeki kutu köşesi (1733), gömülü 9 kutuda bir nesnenin içindeki köşe (106), ayrık 1.600 kutuda çatı ve sokak: dolu pikseller ve farklar "10.6"dakidir (0–8 farklı), sınır dışında fark yoktur.
