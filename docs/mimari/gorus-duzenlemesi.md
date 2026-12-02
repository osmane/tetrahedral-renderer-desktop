# Görüşün düzenlemesi: yerel doğrular, uyum geçişi, bölge bölmesi

Tür S (K4, K10, K16, K17, K42; B-2). Aday bir yüzün yön uzayındaki düzenlemesinin (`rust/tetra/src/visibility/parts.rs` `cut`) izin doğrularını yalnız izin dokunduğu üçgenlere uygulaması ve bundan doğan uyumsuzluğun giderilmesi. Bu kâğıt düzenleme yönteminin yalnız bölmesini anlatır. T1.5'te uygulandı (`arsiv/gorevler/T1.5.md`); T1.4'ün hızlandırmaları (`arsiv/gorevler/T1.4.md`) yerinde kalır. Kalabalık üçgenin bölgelere bölünmesi T1.23'tür ("8."), doğruların düzlem öbekleri T1.25b'dir ("9.").

## 1. Düzenleme

- **Bölme.** Aday yüz F'nin düzlem içi üçgenlemesinin her üçgeni frustumla kırpılır ve ona dokunan izlerin ve koşuların doğrularıyla bölünür ("2."): her izin üç doğrusu (kama düzlemi n, uçlarındaki düzlemler `from` ve `to`), F'nin silüet kenarlarındaki her koşunun iki uç doğrusu. Doğrular iz iz, sonra koşu koşu uygulanır.
- **Noktalar.** Bir nokta ya F'nin köşesidir ya da iki doğrunun kesiştiği yerdir; aynı yerdeki kesişim aynı kimliği alır (`crossing`). Her doğru kendi noktalarını kendi boyunca sıralı tutar (T1.4c).
- **İkizler.** Parça kenarları birebir ikizdir (`edges`): yüzün içindeki birleşmeler (`ArrangementJob::cut`) ve halkalar (`rings`) bunu kullanır. Bir üçgenin içinde her doğru üçgenin bütün parçalarını böler; iki üçgenin ortak kenarında ikizleri uyum geçişi kurar ("4.").
- **Neden yerel.** Bir iz birkaç üçgene dokunur; tam doğru yüzü baştan sona bölerdi. Gömülü 200 kutunun yukarıdan görüşünde zeminin üst yüzü (2.034 üçgen, 322 iz) tam doğrularla 96.201 parçaydı (`docs/bulgular/B-2.md` "2.").

## 2. Yerel doğrular (T1.5b)

- **Dokunma sınaması.** Bir iz bir üçgene ancak şu üçü birlikte tutarsa dokunur:
  - üçgen n'nin kesin bir yanında değildir (köşelerinin hepsi n'nin aynı yanında, hiçbiri üstünde değilse dokunmaz);
  - üçgen `from`'un dış yanında kesin olarak kalmaz;
  - üçgen `to`'nun dış yanında kesin olarak kalmaz.
- **İç yan** `within`'in okuduğu yandır: `from`'un iç yanı, n ile `to`'nun kesiştiği noktanın `from`'a göre yanıdır; `to`'nunki tersinedir. İç yan sıfırsa (iz bir noktadır) üçgen o doğrunun kesin bir yanında değilse dokunur.
- **Dokunmayan üçgen** izin üç doğrusundan hiçbirini almaz. Dokunulan üçgende her doğru için T1.4b'nin elemesi sürer: üç köşe doğrunun aynı yanındaysa o doğru atlanır.
- **Koşular.** Bir koşunun iki uç doğrusu aynı sınamayla uygulanır; n yerine koşunun kama düzlemi kullanılır.
- **Frustum** doğruları her üçgene uygulanır.
- **Sıra.** Doğruların sırası değişmez: iz iz (n, `from`, `to`), sonra koşu koşu. Köşelerin yanları köşe ve düzlem başına bir kez bulunur (T1.4b'deki gibi); koşu düzlemlerinin yanları ayrı tutulur.
- **Sınama tutucudur.** Üç koşul, üçgenle iz parçasının kesişmesinin gerekli koşuludur, yeterli değildir: fazladan bölünen üçgen sonucu değiştirmez, yalnız parça ekler.

## 3. Neden yeter

- **Tamlık.** F'nin görünen kısmının sınırı F'nin kenarlarında, frustumda ve izlerdedir.
- **Her iz parçası kendi üçgenlerinde bölünür.** İz parçası bir T üçgeninden geçiyorsa iz T'ye dokunur ve üç doğrusu T'yi böler: parçanın T'deki kısmı parça kenarlarındadır, uçları parça köşesidir. İz T'den geçmiyorsa T'nin içinde ondan nokta yoktur.
- **Sonuç.** Hiçbir izin içi bir parçanın içinden geçmez; her parçada görünürlük sabittir. Parça bir üçgenin doğrularla bölünmüşüdür, dışbükeydir.
- **Koşular.** Koşunun alt aralığı F'nin silüet kenarındadır; o aralığa değen üçgenler koşunun uç doğrularını alır. Kenar boyunca her parça kenarı koşunun ya içindedir ya dışındadır (`within`).

## 4. Uyum geçişi (T1.5c)

- **Sorun.** İki üçgenin ortak iç kenarı ab'de noktalar iki yandan gelir. Doğrular yerelleşince bir yanın kesişimleri öbür yanda olmayabilir: kenarda T-kavşaklar çıkar, parça kenarları birebir ikiz olmaz.
- **Geçiş.** Bütün üçgenler bölündükten sonra her iç kenarın doğrusu için noktalar ab boyunca sıralanır: doğrunun kayıtlı noktaları (T1.4c'nin sırası) ve iki ucunda a ile b. Bu doğrudaki her parça kenarına, uçlarının arasında kalan noktalar eklenir; eklenen köşe kenarın doğrusunu ve iç yanını taşır.
- **İkizler yeniden birebirdir:**
  - Kenarın doğrusu hiçbir zaman kesen doğru değildir; `crossing`'e hep ilk doğru olarak girer. Aynı yerdeki ikinci kesişim önce bu doğruda aranır ve bulunur: doğrunun kayıtlı noktalarının yerleri ayrıdır, hepsi ab'nin kesin içindedir.
  - İki yanın parçaları ab'nin aynı kısmını örter: frustumun içindeki kısmı. Frustum her üçgeni kırpar, öbür doğrular alan atmaz.
  - Ekleme sonunda her yanın o kısımdaki köşeleri, kısmın içindeki bütün kayıtlı noktalar ile içindeyse a ve b olur: iki yan aynıdır, her alt kenarın ikizi vardır.
- **Kalanlar bugünkü kodla çalışır.** Birleşmeler, halkalar ve yüzler arası bağ (`link`) değişmez. Yüzün sınır kenarlarına ekleme gerekmez: sınır kenarındaki her kayıtlı nokta tek üçgeninin parçalarının köşesidir ya da frustumun dışında kalmıştır. Yüzler arası bağ zaten sıraya bakar (`spans`, `along`).
- **Bedel.** Ekleme iç kenar doğrusundaki parça kenarı başınadır. Noktanın doğrudaki sırası bir kez bulunur: bir kesişim noktası tek bir iç kenarın içindedir. Doğrunun yönü ilk iki noktasının `along` sırasından okunur.

## 5. Hücreler ve eşdoğrusal köşeler (karar)

- **Eklenen köşeler eşdoğrusaldır.** Parça dışbükey kalır; yalnız bazı kenarları birkaç alt kenara bölünür.
- **Hücrenin çıktısına girerler** (`Cell::corners`, kamera paketinin hücre köşeleri). Komşu hücreler köşelerini paylaşır: aynı nokta kimliği aynı f32 konumu verir, yelpazelerde T-kavşak kalmaz ve çizim su geçirmezdir. Bedeli, eklenen köşe başına yelpazede bir üçgendir.
- **Paket biçimi değişmez** (sürüm 3): hücre yine dışbükey bir çokgendir ve yelpazeyle üçgenlenir (`kabuk.md` "6.").
- **Düzlemler.** `Cell::planes` hücrenin her doğrusunu bir kez taşır: art arda aynı doğrudaki alt kenarlar tek düzlemdir. Koni değişmez.
- **Tanık ışını.** Yön, hücre köşelerinin birim yönlerinin toplamıdır. Eşdoğrusal köşelerle de koninin kesin içindedir ve bugünkü gibi kesin sınanır. Denenen hücrelerin sırası, köşelerden kestirilen büyüklüktür.
- **Halkalar** eşdoğrusal köşeleri zaten düşürür (`rings`).

## 6. Ne aynı kalır, ne değişir

- **Aynı kalanlar:**
  - *Bileşenler.* Bileşen, F'nin frustumdaki kısmının iz duvarlarıyla ayrılan bölgesidir; yüzler arasında ortak kenar boyunca örtüşen hücre kenarlarıyla birleşir. Bölgeler ve duvarlar her iki bölmede aynıdır.
  - *Etiketler ve çakışmalar.* Kaynakları aynıdır: izlerin iki yanı ve silüet koşuları.
  - *Görünen parçalar.* Görünen bölge aynıdır. Halka köşeleri yön değişen yerlerdir; anahtarları F'nin bütün doğrularından okunur ve doğrular aynıdır (yalnız uygulandıkları üçgenler azalır).
- **Adsız halka kenarı** (karar). Ağdan bağımsız adı olmayan bir halka kenarı (`PlaneKey::Other`) bölmeden bağımsız adlandırılır: bir üçgenin kenarındaysa kenarın doğrusuyla, değilse düzlemindeki ilk kesen doğruyla (`rings`). Tam doğrulu bölmenin verdiği ad budur: her doğru her üçgeni kestiği için kenarı düzlemindeki ilk doğru keserdi. Bugünkü bölmede kenarı, üçgene dokunan ilk doğru keser. Kural konmadan gömülü düzenlerin beş görüşünde görünen parçalar yalnız bu adlarda ayrıldı; konumlar f64'te aynıydı.
- **Kâhinin yakalayacağı riskler:**
  - Üç doğrunun buluştuğu bir halka köşesi, ilk kaydedilen başka bir düzlem çiftiyle temsil edilebilir. T1.23'ten beri halka köşesinin konumu, köşeyi adlandıran iki doğrudan hesaplanır ("8."): kesme sırasından bağımsızdır.
  - Bir köşede birden çok halka kenarı buluşuyorsa halkanın yürüyüşü parçaların sırasına bağlıdır.
- **Değişenler.** Hücreler (sayı, köşeler), komşu bağı sayısı (`links`) ve onlarla kamera paketi. `kamera.txt`'nin ve `sehir-gorus.txt`'nin paket sütunları gerekçesiyle yenilenir (K17); görünen parçaların karması ve bileşen sütunları tutmalıdır (`docs/test-ve-dogrulama.md` "3.").
- **Ağ değişmez.** Görüş ağı yalnız okur; aynı ağ denetimi bütün dizileriyle yeşil kalmalıdır.

## 7. Ölçülen kazanç

Gömülü ve zeminli 200 kutunun yukarıdan görüşü (`the_city_views_measured`: göz 6, y yukarı; T1.5'ten önceki ikiliyle aynı gün, 2026-11-14; ölçüldü):

| Görüş | 1 / 10 işçi, önce | 1 / 10 işçi, sonra | Hücre | Zeminin yüzü | Görünen hücre köşesi | Çizim verisi |
|---|---|---|---|---|---|---|
| Gömülü 200 | 1.227 / 969 ms | 401 / 173 ms | 106.207 → 15.145 | 96.201 → 6.114 | 85.109 → 30.821 | 2,16 → 0,87 MB |
| Zeminli 200 | 1.069 / 853 ms | 404 / 171 ms | 77.224 → 12.275 | 69.024 → 4.506 | 61.790 → 25.408 | 1,62 → 0,76 MB |

- **Zeminin yüzü.** Önceki sayı zeminin üst yüzünün parçalarıdır (`docs/bulgular/B-2.md` "2.", "3." (e)); sonraki, görüşün en çok hücreli yüzünün hücreleridir: zeminin yüzü en çok bu kadardır.
- **Gömülü 200'de 10 işçide** düzenlemeler 753 → 63 ms, bağ, etiket ve halkalar 146 → 66 ms'dir. Kamalar değişmez (38 ms); tek işçide görüşün yarıdan çoğu onlardır (239 ms).
- **GPU tamponu** en büyük çizim verisinin 1,5 katı ayrılır ve yalnız büyür (`gpu.rs`): gömülü 200'de 3,24 → 1,31 MB (hesap).
- **Öbür görüşler yavaşlamadı.** `--measure-core 200`, dönüşümlü üç tur, ortanca: yukarıdan olmayan dokuz görüş 1 ve 10 işçide önceki sürenin %91–104'üdür. Yukarıdan göz (küpün 7. köşesi, z yukarı) 1 / 10 işçide zeminlide 856 / 626 → 370 / 158 ms, gömülüde 880 / 681 → 345 / 145 ms; ayrıkta değişmez (180 / 44 ms).
- **Hücreler** öbür görüşlerde %1–21 azalır (sokak, çatı, köşe gözleri).

## 8. Bölge bölmesi (T1.23)

- **Sorun.** Yerel doğrular üçgen düzeyindedir ("2."): bir iz dokunduğu üçgenin tamamını üç doğrusuyla böler. Standart sahnede (zarf) kutular zemini kesmez, zeminin üst yüzü 2 üçgen kalır; yukarıdan bakan görüşte 1.431 iz ona dokunur, yüz 74.395 hücreye bölünür ve görüş 10 işçide 2,76 s sürer (zarfsız gömülü şehirde yüz 2.034 üçgendir, 145 ms).
- **Bölme** (`parts.rs` `cut`). Frustumla kırpılan üçgene dokunan grup (izin üç doğrusu, koşunun iki doğrusu) sayısı 8'i (`LEAF_GROUPS`) aşarsa üçgen ikiye bölünür. Bölme doğrusu gözden geçen bir düzlemdir (`split_for`): bölgenin bir eksen boyunca en uzun yayılımının ortasından, yüzün düzleminde o eksene dik giden doğruya yakın iki ızgara noktasından geçer. Yeri yalnız dengeyi etkiler; düzlem kesindir. Her yarıya, ona dokunan gruplar geçer (aynı sınama, bölgenin köşeleriyle; `touches`). Grup sayısı eşiğin altına inince, derinlik 24'e varınca ya da bölge çok küçükse (yayılım 64 ızgara birimi) bölge yapraktır: grupları T1.5'teki gibi uygulanır.
- **Neden yeter.** Bölgeler dışbükeydir. İz parçası bir bölgenin içinden geçiyorsa iz o bölgeye dokunur ve doğruları onu böler ("3."in akıl yürütmesi, üçgen yerine bölge).
- **Uyum.** Bölme doğrusunun iki yanındaki bölgeleri başka doğrular keser. Bölme doğrusu üstündeki her parça kenarına, doğrunun kayıtlı noktalarından uçlarının arasında kalanlar eklenir (`conform_splits`; "4."ün iç kenar için yaptığı). Bunun için bölme doğrusunun üstündeki her köşe doğruya kayıtlıdır: kesişimler zaten kaydolur, bölmede doğrunun üstüne düşen bölge köşeleri ayrıca kaydedilir (`cut_split`).
- **Ad.** Bölme doğrusu görünen kısmın sınırı değildir ve hiçbir şeyi adlandırmaz: anahtarı ayrıdır, `PlaneKey::Other`'ın sayıları bölme doğrularını saymaz. Bölme doğrusu üstündeki halka kenarı, düzlemindeki ilk kesen doğruyla ya da üçgen kenarıyla adlanır.
- **Köşenin konumu.** Halka köşesinin konumu, köşenin iki kenarını adlandıran doğrulardan hesaplanır (aynı ada birden çok doğru varsa ilki). Önce noktayı ilk kuran düzlem çifti konumu veriyordu; bölme kesme sırasını değiştirince üç doğrunun buluştuğu köşelerde f64 konum son bitlerde ayrıldı (24 görüşün 7'sinde). Sabit dosyaların f32 konumları değişmedi.
- **Kâhin** (K42). Bölmesiz yol açık kalır (`PartView::set_splits(false)`, `SectorView::set_splits`). `the_splits_keep_what_is_seen` (`rust/tetra/tests/camera.rs`): standart sahnenin 50 kutusu, zarfsız gömülü 50 kutu ve küçük genel sahne, küpün sekiz köşesinden: görünen parçalar bit düzeyinde aynı, 24 görüşün 24'ünde hücreler azalır (toplam 169.123 → 77.400). Sabit dosyaların görünen parça sütunları bütün satırlarda tutar; `sehir-gorus.txt`'nin paketleri yenilendi, `kamera.txt` değişmedi.

Ölçülen (10 işçi, bir koşu; önce ve sonra aynı gün):

| Görüş | Önce | Sonra | Hücre | En çok hücreli yüz |
|---|---|---|---|---|
| Standart sahne, yukarı (`--measure-core 200`) | 2.759,5 ms | 130,6 ms | 81.627 → 10.277 | 74.395 → 3.095 (zemin) |
| Zeminli 200, göz 6 (`the_city_views_measured`) | 156,8 ms | 129,3 ms | 12.086 → 11.179 | 4.506 → 3.696 |
| Gömülü 200, göz 6 | 155,2 ms | 132,6 ms | 14.936 → 13.902 | 6.114 → 5.173 |

- **Standart sahnenin yukarı görüşünde** düzenlemeler 2.582,9 → 42,6 ms, bağ, etiket ve halkalar 131,9 → 42,4 ms. Kalan: taşkın 24, kamalar 21 ms. Görüş çekirdek karesinin bütçesini (50 ms, K7) hâlâ aşar: zeminin düzenlemesi tek birimdir, bağ ve halkalar tek iş parçacığındadır.
- **Öbür görüşler değişmedi:** standart sahnenin köşe, çatı ve sokak gözleri 2,0–4,2 ms; `sehir-gorus.txt`'nin öbür beş satırı 1 ve 10 işçide önceki sürenin %89–101'i.
- **GPU kâhini** standart sahnenin dört gözünde ve zeminli, gömülü 200'ün yukarı gözünde sınır dışında 0.

## 9. Doğruların düzlem öbekleri (T1.25b)

- **Sorun.** Parçanın etiket kaynakları (`cut`, `holding`) ve halka kenarının adı (`rings`) kenarı tutan düzlemlerdir; doğru başına bütün izler ve koşular, kenar başına bütün doğrular taranıyordu. Zeminin yüzünde iki tarama 200 kutuda 56, 800'de 806 ms'ydi (`docs/mimari/gorus-evreleri.md` "3.", "4.").
- **Öbek.** Gözden geçen düzlemin anahtarı normalidir, bileşenleri ortak bölenlerine bölünmüş ve ilk sıfır olmayanı artı (`plane_key`); iki düzlem ancak anahtarları eşitse birdir. Yüzün doğruları anahtarla öbeklenir (`Groups`). Yüzün düzlemindeki iki ayrı nokta ve göz bir doğruda değildir: bir düzlem kenarı ancak kenarın doğrusunun düzlemiyse tutar. Kaynaklar doğrunun öbeğindeki izler ve koşulardır, halkanın adı ve "ilk kesen doğru" öbeğin doğrularından okunur; sıralar taramanınkidir.
- **Ne zaman.** Öbek yalnız en az 16 iz ve koşuyla kesilen yüzde kurulur (`GROUPED`); öbür yüzler ve normali geniş (derin göz) doğrusu olan yüzler taranır. İki yol aynı doğruları bulur.
- **Halkanın başlangıcı** bir imleçle sırayla aranır; **izlerin çift ayıklaması** yüz, ad ve örtülü yan kovasında yapılır, sıra ilk görülendir. Hücreli görüşte de.
- **Aynı kalır.** Görünen parçalar, hücreler ve kamera paketi: `kamera.txt`, `sehir-gorus.txt` ve görüşün bütün test dosyaları yeşildir.
