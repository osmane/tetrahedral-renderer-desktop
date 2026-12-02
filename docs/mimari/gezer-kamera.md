# Gezer tet ağı kamerası

Tür S (T1.32; K57). Tet ağı kamerasının gözü ağın bir köşesi ya da ağda bulunan bir ızgara noktasıdır (serbest göz). Görüntüleyicide klavye ve fareyle gezer; kameradan bakınca görülen, tet ağı görünürlüğünün sonucudur. Burada gözün köşe olmamasının getirdikleri yazılır.

## 1. Dayanak

- **Köşe gözü** (`rust/tetra/src/visibility/camera.rs` `Camera`). Taşkın gözün yıldızından başlar (`CameraView::start_at_vertex`), tek ağın kaması da (`WedgeFlood::trace_as`), tanık ışını köşeden yürür (`parts.rs` `witness`).
- **Zardan geçen görüş gözü konum olarak alır** (`through.rs` `SectorFlood::flood_with`; `sahne-hucreleri.md` "6.2"). Her hücrenin ağında göz bulunur (`walk::locate`). İlk hücre dışında taşkın, gözü içeren tetlerden başlar: içteyse tet, yüzdeyse iki tet, kenardaysa halka (`CameraView::start_at`). Kamalar da öyle başlar (`Flood::start_cells`, `Flood::start_at`); tanık ışını noktadan yürür. İlk hücre gözün köşe olmasını ister (`kose-yok`): bu, köşe gözünün kuralıdır, yöntemin değil.
- **Parçalar üçgenlemeden bağımsızdır.** Görünen parça girdi üçgeninin parçasıdır, köşe anahtarları nesnelerindir (`CornerKey`). Aynı nesneler başka tohumla kurulunca görüş aynıdır (`rust/tetra/tests/camera.rs` `two_meshes_give_the_same_visible_parts`).
- **Ağa eklenen nokta aynı başlangıcı verir.** e bir tetin içindeyse noktayı eklemek teti dörde böler; dördü e'nin yıldızıdır ve birleşimleri o tettir. Yüzde ve kenarda da yıldız, e'yi içeren kapalı tetlerin bölünmüşüdür.

## 2. Serbest göz (T1.32a)

- **Göz** (`visibility::Eye`): `Vertex(v)` ya da `Point(p)`; p kapalı küpün bir ızgara noktasıdır. Küpün dışındaki nokta `kamera-gecersiz`dir. `Camera { eye, frustum }` ikisini de taşır.
- **Konum** (`CameraView::settle`). Taşkın serbest gözü ağda bulur (`locate`): yürüyüş her görüşte aynı tetten (ilk köşenin teti, zardan geçen görüşün `any_tet`'i) ve görüşün tohumuyla başlar. Gözü içeren tetlerin kümesi yürüyüşün bittiği tetten bağımsızdır; aynı ağ ve göz aynı başlangıcı verir. Yürüyüş ağın boyunun küp kökü kadar adımdır (hesap), görüşün yanında küçüktür.
- **Köşenin üstünde.** Nokta bir köşedeyse görüş o köşenin görüşüdür: taşkın, kamalar ve tanık ışını `Vertex` yolunu izler. Köşede duran serbest göz bu yüzden köşe gözünün paketini bit düzeyinde verir.
- **Başlangıç.** Öbür durumlarda taşkın gözü içeren kapalı tetlerden başlar (`holding_into`, `start_at`): her biri, dört köşesi aynı yan düzlemin kesin dışında değilse alınır. Gözü içeren tet hiçbir yan düzlemin bir yanında kalamaz, hep alınır. Konilerle her biri frustumun bütün konisini taşır. Bölgeler tetlerin sahip kümeleridir: işaretli bir yüzün üstündeki göz iki bölgeye bakar, yüzeydeki köşe gibi (K26). Başlangıç işi zardan geçen görüşünkiyle aynıdır ve tek yerde yazılır.
- **Kama.** Tek ağda serbest gözün kaması gözü içeren tetlerin kesitinden başlar: hücreli kamanın yolu (`start_cells`, `start_at`), sınırı olmadan.
- **Tanık ışını** gözün noktasından yürür (`Visibility::sight`, başlangıcı `Endpoint`). İşaretli yüzün üstündeki gözde ilk parça ışının çıktığı yandadır.
- **Silüetler değişmez.** Doğrusu gözden geçen kenar kama kurmaz; kural konumla sınanır, köşe kimliğiyle değil.
- **Zardan geçen görüş.** İlk hücrenin köşe şartı kalkar: göz orada da konumundan başlar. Hücrelerin dalgaları ve kapıları değişmez.
- **Ağ değişmez.** Görüş ağa yazmaz; aynı ağ denetimi ve sabit dosyalar kameradan etkilenmez.

## 3. Kâhin ve sınama (T1.32a)

Testler `rust/tetra/tests/camera.rs`'in "Free eyes" bölümünde, `sector_view.rs`'te ve `rust/tetra-viewer/tests/camera.rs`'tedir; sahneler görünen parçaların ışın kâhininin 7 sahnesidir (`part_scenes`).

- **Köşe eşliği.** `kamera.txt`'nin her satırında ve 8 sahnenin altı gözünde (48 göz; 7 sahne ve ızgaranın altına inen yakın çift, örtünün sınamasının sahneleri), göz köşesinin konumundaki serbest göz köşe gözünün kamera paketini, taşkınını, kamalarını, hücrelerini ve parçalarını bit düzeyinde verir.
- **Eklenmiş nokta.** Aynı sahnelerde 84 serbest göz: rastgele noktalar, işaretsiz tet yüzlerinde ve kenarlarında noktalar (7'si bir nesnenin içinde). Her gözde görünen parçalar (yüz, sahipler ve yanları, halkalar, köşe anahtarları; konumlar 10⁻⁶ S'ye kadar) noktanın ağın kopyasına eklendiği ağda o köşeden alınan görüşünkilerdir (`Inserter::insert_point`).
- **Işın kâhini.** İşaretli bir yüzün içinde, kısıt kenarında ve nesnelerin içinde 21'er serbest göz (ekleme kâhininin alamadığı yerler): ağı bilmeyen ışın kâhini (`common::oracle::Caster`, 252 bin ışın) görüşün parçalarını doğrular, her hücrenin tanık ışını etiketini tutar, çözülmeyen bileşen yoktur.
- **Belirlenimcilik.** Görüş 1, 2, 6 ve 12 işçide ve iki iş parçacığında sondan başa yapılan birimlerle aynıdır; ağın özeti görüşten önce ve sonra aynıdır; konumun ipucu sonucu değiştirmez.
- **Zardan geçen görüş.** 49 kutuluk şehirde 1×1, 2×2 ve 3×2 hücrede üç serbest göz (sokağın üstünde, zarın üstünde, bir kutunun içinde): hücreli görüşün adayları, silüetleri, kamaları ve parçaları tek ağın serbest gözünkilerdir (K20).
- **Küpün dışı** `kamera-gecersiz`dir; küpün yüzündeki nokta göz olur, küpün köşesi köşedir.
- **GPU kâhini** (T1.32b; `--eye-at … --compare`, standart sahne, Vulkan): şehrin yukarısında 183 görünen parça (6 farklı piksel), ortadaki kutunun içinde 5 parça içten (0), bir kutu köşesinin ~5·10⁻⁴ önünde 5 parça (1); sınır dışında fark yok.

## 4. Gezinme (T1.32b)

- **Panel** (`panels.rs`; `paneller.md` "3."). Kamera görüşü bölümünün "Tür" kutusunda "Gezer göz" seçilir; hız, "Duvardan geç" ve "Görüşü bekle" o türün seçenekleridir. Seçilince göz o anki gözün yerinde serbest göz olur (sıfır yer değiştirme), bakış o anki bakıştır; satır gözün konumunu (görüntüleme koordinatı) yazar. Gezerken köşe numarası, "Rastgele" ve ölçüm gözleri görünmez; "Köşe gözü"ne dönünce göz numaralı köşeye döner. Gezinme "Merkeze bak"ı değiştirmez: seçiliyse göz gezerken merkeze bakar; fareyle bakış onu bırakır, kaydırıcılar gibi.
- **Klavye** (fiziksel tuşlar; düzene bağlı değil): W ve S bakış yönünde ileri ve geri (uçuş tarzı, eğim dahil), A ve D sağa ve sola (yatay), E ya da Boşluk yukarı, Q ya da C aşağı (dünyanın y ekseni). Shift hızı 5 katına çıkarır. Bir metin alanı odaktaysa tuşlar onundur; odaktaki düğme ya da kutu gezinme tuşuyla odağı bırakır (Boşluk onu basmasın). Hesap `roam.rs`'tedir.
- **Fare.** Sağ tuş basılıyken fare bakışı çevirir: piksel başına 0,1°, yatay açı ve eğim (yuvarlanma yoktur, `camera::look_of`; eğim ±89°). Kameradan bakarken sahneye sol tıklama fareyi yakalar (birinci şahıs): imleç gizlenir, fare tuşsuz bakar; Esc bırakır. Ham fare hareketi okunur (`DeviceEvent::MouseMotion`). Windows'ta imleç kilitlenemez (`CursorGrabMode::Locked` yok): pencereye kapatılır (`Confined`) ve her karede pencerenin ortasına konur. Pencere odağı kaybedince tuşlar bırakılır, yakalama biter.
- **Hız.** Görüntüleme biriminde (küp 1 birim): varsayılan saniyede 0,05; kameradan bakarken ya da sağ tuşla bakarken tekerlek her çentikte 1,25 katı (0,001–2). Hareket karenin süresiyle çarpılır; 0,1 s'den uzun kare 0,1 s sayılır.
- **Akış.** Ana iş parçacığı gözün bekleyen yer değiştirmesini ve bakışı tutar. Çekirdek gönderilenleri bitirince kamera gider ("bir seferde bir kamera", `app.rs`): `EyeAsk::Move` yer değiştirmeyi çekirdeğin bildiği göze göre verir, bekleyen sıfırlanır. O an panel gözün yerini çekirdeğin bildirdiği yer ile bekleyenin toplamına eşitler; arada her karenin yer değiştirmesini ekler. Çekirdek iş parçacığı yeni noktayı hesaplar (`grid::from_display`, küpe kırpılır; T1.32c'den sonra çarpışmayla) ve görüşü karenin sonunda bir kez alır. Kuyruk birikmez.
- **Pencerenin kamerası.** Kameradan bakarken gezinme açıksa pencerenin kamerası çekirdeğin son bildirdiği göz ve bekleyen yer değiştirme ile panelin bakışındadır: girdiyi hemen izler, saniyede 60'tan çok kare. Çizilen görünen hücreler son görüşündür ve görüş geldikçe yenilenir. "Görüşü bekle" seçilirse pencere son görüşün kamerasından bakar (bugünkü "Kameradan bak"): görüntü her an tam bir görüştür, hareket görüşün hızındadır.
- **Kameradan bakmadan** gezmek: serbest kamera yörüngesinde kalır, tet ağı kamerasının frustumu sahnede yürür. Sağ sürükleme o sırada kaydırma yerine bakıştır; sol sürükleme yörüngeyi döndürür, tıklama yakalamaz.
- **Durum satırı** serbest gözü konumuyla adlandırır ("serbest göz (x, y, z)") ve görüşün süresini yazar; görüş sürekli yenilenir (sürekli yenileme kapalıysa gezinme görüş istemez, panelin satırı söyler). Yeni sahnede serbest göz yerinde kalır.
- **Hücreli şehir.** Göz numarası hücrelerin numaralamasıdır; serbest göz konumuyla zarlardan geçen görüşe gider.
- **Betik.** `--eye-at x,y,z` (görüntüleme koordinatı) serbest gözü kurar; `--measure-walk` pencere olmadan kayıtlı yolu yürür ("6.").

## 5. Çarpışma (T1.32c)

- **Adım** (`Visibility::step_eye`; `EyeStep`). Gözün eski noktası a'dan yenisi b'ye görüş yürür (`sight`, başlangıcı nokta): yüzey kesmiyorsa göz b'ye varır. Keserse (K26; açık duvarlar, zarfın kabukları da) a'dan görülen en uzak nokta, adımın parametresi ikiye bölünerek bulunur; her deneme kesin bir yürüyüştür, aday nokta ızgaraya yuvarlanır.
- **Durma noktası.** Göz bulunan noktadan a'ya doğru, karşılaştığı yüzün düzleminden `EYE_GAP` (küpün 2·10⁻⁴'ü, gözdeki kameranın yakın düzleminin iki katı) uzak kalacak kadar çekilir; kenarda ya da köşede adım boyunca `EYE_GAP`. Oraya a'dan görülmüyorsa göz a'da kalır.
- **Kayma.** Adımın kalanının yüz düzlemindeki izdüşümüyle durma noktasından bir kez daha yürünür; ikinci duvarda orada durur. İzdüşüm f64'tür, kararı kesin yürüyüş verir: gözün vardığı her yere, durma noktasından ve durma noktasına a'dan kesişsiz bakılır.
- **Görüntüleyici** (`camera.rs` `EyeAsk::Move`). Tek dünyada her yer değiştirme adımla yürür; "Duvardan geç" seçiliyse yürünmez, göz nesnelerin içine girer ve iç yüzleri görür. Duvarda duran adımı panelin satırı "duvarın önünde" diye yazar.
- **Bilinen boşluk.** Yüzeyin üstündeki bir noktadan (örneğin köşesinde serbestleşen göz) nesnenin içine doğru giden görüş kesilmez: ilk parça içeridedir. Göz böyle bir yerden içeri girebilir; içeriden çıkış ise duvarda durur.
- **Ağ değişince.** Göz bir nesnenin içinde kalabilir (nesne gelip gözü içine aldı): görüş iç yüzleri görür (K26). Göz itilmez.
- **Hücreli şehirde çarpışma yoktur** (S44). Zardan geçen ilk kesiş (`SectorFlood::first_cut`) son taşkının bölge numaralarıyla çalışır; adım için ya her adımda bir taşkın ya da hücreler arası, açık duvar kurallı yeni bir yürüyüş gerekir. Göz orada her zaman geçer, panelin "Duvardan geç"i kapalıdır.

## 6. Ölçüm

- **Kayıtlı yol** (T1.32b; `--measure-walk`, `measure.rs` `walk_poses`). Standart sahnede (200 kutu) 300 serbest göz, dört bölümde 75'er: ortadaki sokakta 1,5 yükseklikte ileri bakarak; şehrin üstünde 30 yükseklikte çaprazlama, 35° aşağı bakarak; oradan ortadaki kutunun içine 60° aşağı bakarak; kutudan bir parsel boyu dışarı. Her pozun görüşü 10 işçide. Eşik K7'dir: görüş 50 ms (çekirdek karesi saniyede 20).

| Bölüm | Görüş ms: ortanca | %95 | en uzun | 50 ms'yi aşan | Aday | Silüet | Görünen parça |
|---|---|---|---|---|---|---|---|
| Sokakta | 4,3 | 9,6 | 11,3 | 0 | 23 | 59 | 23 |
| Şehrin üstünde | 14,7 | 39,4 | 43,3 | 0 | 152 | 296 | 141 |
| Kutuya iniş | 2,3 | 10,5 | 12,4 | 0 | 24 | 44 | 24 |
| Kutudan çıkış | 0,2 | 1,6 | 1,8 | 0 | 3 | 0 | 3 |
| Bütün yol | 2,2 | 31,6 | 43,3 | 0 | 21 | 44 | 21 |

  Boyutlar ortancadır. Yolun hiçbir görüşü 50 ms'yi aşmaz; şehrin üstündeki en uzun görüş 43 ms'dir. Küpün köşesinden yukarı görüş (56 ms, K47) yolda yoktur.
- **Çarpışmayla** (T1.32c; aynı komut, ikinci tablo). Göz her pozun hedefine bir öncekinden adımla yürür. Adım ortanca 0,011 ms, en uzun 0,196 ms. 300 adımın 62'si duvarda durdu: kutuya inişte 14 (çatı), kutudan çıkışta 48 (göz kutunun dışında kaldı). Görüş: bütün yolda ortanca 2,3 ms, %95'i 29,9, en uzunu 39,1 ms.
- **Pencere** (T1.32b; `--measure-frame 200`, kare ölçümünün "roam through the camera" evresi). Sokak gözü yerinde serbestleşir, pencere ondan bakar; W 3 s basılı, fare saniyede 30° döndürür. Çarpışmayla göz duvarlarda durup kayarak 0,09 birim yürüdü; evrenin 4.259 karesi: ortanca 0,66 ms, %99'u 1,27 ms, en uzunu 2,08 ms. Çekirdek bu sürede 2.360 görüş aldı (ortanca 0,05 ms). Çarpışmasız (T1.32b) göz kutuların içinden 0,15 birim geçmişti, en uzun kare 2,76 ms. Çizim karesi çekirdeği beklemez (K7).

## 7. Açık noktalar

- **Eskiyen görüş.** Görüş sürerken yeni poz bekler; gezinmede `docs/fikirler.md` "Uzun görüşün yarıda bırakılması"nın değeri artar. Yolun ölçümünden sonra değerlendirilir.
- **Ardışık görüşler** birbirine yakındır; öncekinden yararlanan görüş ayrı bir araştırmadır.
- **Yuvarlanma** (uçuş benzetiminin üçüncü açısı) yoktur; frustum keyfi yukarı yönü alır, gerekirse eklenir.
