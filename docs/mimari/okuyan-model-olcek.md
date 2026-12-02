# Okuyan modelin büyük sahneye taşınması (T3.4s, T3.4t, T3.4u)

Tür T (K125–K127, K132–K134). Seçtiğini okuyan modelin (`okuyan-model.md`) büyük sahnede çalışması için sıradaki üç işin tasarımı: dikkatin biçimi, çok düzeyli not, büyük sahneye benzeyen küçük sahnelerle eğitim ve sabit havuz. T3.4s kapandı (`arsiv/gorevler/T3.4s.md`); görevleri `docs/gorevler/T3.4t.md` ve `T3.4u.md`'dir. Hedef 5–10 milyon blokta da çalışan modeldir (K132–K134): yükleme ön işlemi, çok düzeyli not ve boyu taşımayan girdiler "3."te, temsilci küçük sahneler "4."te, büyük boyun ölçüsü "8."de, değişen sahne "9."dadır. Biçimler Claude'un tasarımıdır (K113, K114, K117): ölçümle seçilir, seçilen buraya yazılır ve kullanıcıya söylenir.

## 1. Ölçülen sınırlar

- **Süre okunanın karesiyle büyür.** 4.000 blokta, köşeden alçak bakışta 1.949 yüz görünür; model 18.174 yüz okur ve sorgu 198 ms sürer (`okuyan-model-cikarim.md` "6."). Büyük sahnede sorgunun işinin %85–91'i tam dikkattir (`okuyan-model-olcumleri.md` "9.11").
- **Eğitim de aynı yerden yavaştır.** 1.600 blokta uzak bakışın bir eğitim adımı 1,7 s'dir ("9.7").
- **Not sahneyle büyür.** 16 üçgene bir vektör; her geçişte tamamı gövdeden geçer. 25.600 blokta 19.201 vektördür.
- **Seçim boyla taşınmaz.** Model eğitilmediği boyda tavana dek okur (görünenin ~9 katı). Eğitimsiz tanı ("6.") nedeni bulmadı; sayımlar bir kısmını taşır.
- **Karelere bölmek cevabı kısaltmaz** (`okuyan-model-cikarim.md` "7."; K124).
- **Büyük sahnede çalışmaz** (`docs/bulgular/B-22.md`; 2026-12-01). 100.000 blokta yalnız not ~70 ms'dir; `gorunen-w03-s1` sahnenin çoğunu okur ve sorgusu reddedilir; ~349.500 bloğun üstünde sahne yüklenmez. Doğrusal hesapla 10 milyon blokta yalnız not ~7 s'dir.
- **Girdiler boyu taşır** (B-22): sayımlar, sıra numaraları, dizideki yer, küpe sığdırılan koordinat (K57); tavan ve iş terimi sahnenin payıyla ölçülür.
- İşler sırayladır (K125); her biri kendi eğitimiyle ölçülür (K120). Sorguda elle yazılmış parça eklenmez (K110, K113); yüklemede bir kez çalışan O(n) ön işlem kabuldür (K132).

## 2. Dikkatin biçimi (T3.4s)

- **Önceki biçim.** Gövdenin iki katmanında kamera, notun vektörleri ve okunan yüzler birbirinin hepsine bakar (tam dikkat). Satır N = 1 + not + okunan yüz; katmanın dikkati N² çifttir (çift başına 256 çarpma-toplama).
- **İstenen.** Geçişin işi N ile doğrusal büyür. Kimin kime bakacağı elle yazılmaz: komşuluk, sıralama, arama yapısı yoktur. Eski modellerin ekran komşuluğu (K88) elle yazılmıştır, yeni modele girmez.
- **Ön koşuda seçilen: özet vektörleri ve kamera satırı** (T3.4s1; `--attention summary --summaries 64 --camera`). Katman başına öğrenilen 64 özet vektörü. Özetler satırlara bakar (64 × N), birbirine bakar (64²) ve kendi ileri beslemesinden geçer; sonra her satır 64 özete ve kamera satırına bakar (N × 65). Satırlar birbirine doğrudan bakmaz: örteni özetler taşır. İş satır başına sabittir: katmanda dikkatin çiftleri 8·N·64·d + 4·64²·d işlemdir (`reader.layer_flops`).
- **Neden kamera satırı.** Kamerasız özetler ve doğrusal dikkat kısa ön koşuda seçmeyi yeniden öğrenemedi: her görüşte tavana dek okudular (`okuyan-model-olcumleri.md` "9.12"). Kamera her satırın gerektiği tek satırdır; özetlerin ve doğrusal toplamın içinde binlerce satır arasında seyrelir, not kameraya göre istek veremez. Kamera satırı özetlerin yanında bir anahtar olunca model aynı ön koşuda okumayı %17–44'e indirdi. Sahneye bağlı değildir: komşuluk, sıra ya da arama değildir; satırın neye ne kadar bakacağını softmax öğrenir.
- **Uzun eğitim** (`ozet64-w003-s1`; `okuyan-model-olcumleri.md` "9.12"). İş beklendiği gibidir: 1.600 blokta sorgunun işi ortanca 9,1 → 2,4 milyar işlem, uzak bakışın eğitim adımı 0,5–2,0 s → 0,06–0,09 s; pencerede 4.000 blokta sorgu 198 → 11 ms. Okuma durma eşiğinin altındadır: okunan alanın en kötü %5'i testte beş hücrede `buyuk-w003-s1`'inkinin 5 puandan çok altında (500 blokta %94,3 → %60,8). Kayıp son tura dek iniyordu. Kullanıcının kararıyla aynı modelden eğitime iki kez devam edildi (K128, K129; "9.12"): 1.600 blok ve 32 cisim eşiğin içine girdi; 100 bloklu şehir (eğitimde yok) koşula girmez.
- **Elenenler.** Doğrusal dikkat (anahtarların ve değerlerin toplamı bir kez alınır; çift başına karşılaştırma yoktur): kamerasız özetlerle aynı yerde kaldı; tek bir satırı keskin tartamaz, kamera yolu ancak bir yayın olurdu. 256 özet: 64 özetten belirgin iyi değil, işi ~1,6 katı.
- **Bilinen risk.** Dikkat örtme benzeridir (`dikkat-tanisi.md`): bir yüz kendisini örtene keskin bakar. Özet sayısı kaba kalırsa küçük örtenler kaçar. Ölçü budur; tutmazsa 256 özet denenir.
- **Görme katmanları** (T3.4r3; `okuyan-model.md` "11.2") seçilen biçimi kullanır (`stack`).
- **GPU** (T3.4s2; `okuyan-model-cikarim.md` "3."). Özetlerin satırlara bakışı 256 satırlık parçalarda yazılır ve parçalar sabit sırayla birleşir; özetlerin kendi işleri m satırlık geçişlerdir. Sorgunun karelere bölünmesi (`Cost`) yeni dikkati satır başına maliyetle bütün alır.

## 3. Çok düzeyli not, yükleme ön işlemi ve boyu taşımayan girdiler (T3.4t; K132, K134)

İlke: sorgunun işi sahnenin boyuna değil görünene bağlıdır; modelin gördüğü sayılar sahnenin boyunu taşımaz. Aşağıdaki biçimler başlangıçtır: ölçümle değişir, değişen buraya yazılır ve kullanıcıya söylenir. Bugünkü modelin yapısı `okuyan-model.md` "2."–"5."tedir; iki düzeyli notun yazılmış kodu "11.3"tedir. 10 milyon blokta (120 milyon üçgen) 5 düzey vardır: 7,5 milyon, 469 bin, 29 bin, 1.832 ve 115 grup.

### 3.1 Yükleme ön işlemi (T3.4t1; yapıldı)

Model seçilince ya da sahne değişince bir kez çalışır; süresi O(n)'dir (n: üçgen sayısı; K132). Elle yazılmıştır: yalnız veriyi dizer ve ölçer, görünürlük kararı vermez. Kod `rust/tetra/src/reading.rs` (`read_order`).

- **Sıralama.** Birim yüzdür: bir yüzün üçgenleri yan yana, sahnenin sırasıyla kalır. Anahtar, yüzün kutusunun merkezinin Morton kodudur (eksen başına 21 bit, x en düşük bitte): küp sahnenin kutusunun en küçük köşesinden başlar, kenarı kutunun en uzun kenarıdır. Eksenler ayrı ayrı germekle yassı şehirde yükseklik ilk bölmeyi alırdı. Üçgensiz yüzün anahtarı 0'dır. Sayı basamaklarına göre (radix, 8 bitlik 8 geçiş), kararlı sıralanır; eşit anahtarda sahnenin kendi sırası korunur. Karşılaştırmalı sıralama O(n log n)'dir, kullanılmaz.
- **Okuma dizisi.** Sıralama yalnız modelin okuduğu diziyi değiştirir. Sahnenin kendi dizileri, yüz numaraları ve çizim verisi aynı kalır; modelin listesi sahnenin yüz numaralarıyla döner. Her grup okuma dizisinin bir koşusudur: grubun torunlarının üçgenleri ardışıktır.
- **Gruplar.** Okuma dizisinin ardışık R üçgeni bir yaprak gruptur (R = 16). Düzey k'nin grubu alt düzeyin ardışık 16 grubudur. Düzeyler, en üst düzeyde en çok 256 grup kalana dek sürer (`Shape::STANDARD`). Son grup eksik kalabilir.
- **Kutular.** Her grubun eksenlere hizalı kutusu alttan üste bulunur; eksi sıfır sıfır okunur, en küçük ve en büyük sıradan bağımsızdır. Grubun birimi kutusunun en uzun kenarıdır.
- **Sahnenin birimi.** Yaprak grupların birimlerinin alt ortancasıdır: f32'nin bitleriyle iki sayım geçişi (radix seçimi), O(n), tam. Sıfırsa sahnenin kutusunun en uzun kenarı, o da sıfırsa 1. Sahnenin bütününün boyuna bağlı değildir. Bugünkü birim (eğitim sahnelerinin koordinat sapması) kalkar.
- **Yeri.** Tek uygulama çekirdektedir. Çekirdek iş parçacığı açmaz: iş birimlerini çağırana verir (`Spread`; görüntüleyicide `order.rs` `Threads`); sonuç birimlerin nasıl koştuğundan bağımsızdır (K4). Eğitim aracı sırayı, kutuları ve birimi çekirdeğin yazdığı dizilerden okur (`--reading-order`: `read_faces`, `read_unit`, `read_boxes`, `read_levels`, `read_scene_levels`, `read_shape`; `order.rs` `Orders`): PyTorch ile WGSL'in eşliği aynı sıraya dayanır.

**Ölçüm** (2026-12-01; Ryzen 5 8600G, 12 mantıksal çekirdek; ayrık, zeminli şehir, tohum 1, ağsız; `tetra-viewer --measure-order`). İki sonuç her boyda bayt bayt aynıdır.

| Blok | Üçgen | 1 işçi | 10 işçi | 10 işçide üçgen başına | Birim | Düzeyler (grup) |
|---:|---:|---:|---:|---:|---:|---|
| 100.000 | 1.200.012 | 75 ms | 31 ms | 26,1 ns | 0,0038 | 75.001; 4.688; 293; 19 |
| 1.000.000 | 12.000.012 | 638 ms | 213 ms | 17,7 ns | 0,0011 | 750.001; 46.876; 2.930; 184 |
| 10.000.000 | 120.000.012 | 6.841 ms | 2.074 ms | 17,3 ns | 0,00035 | 7.500.001; 468.751; 29.297; 1.832; 115 |

- **Doğrusal.** Üçgen başına süre 1 işçide 53–62 ns, 10 işçide 17–26 ns; 100 bin bloktaki fazla iş parçacığı açmanın sabit payıdır. Tablo z yukarı şehirdedir; pencerenin y yukarı şehrinde (`session::city_objects`; aynı gün, eğitim GPU'da koşarken) 10 işçide 35, 232 ve 2.133 ms, birim ve düzeyler aynı, iki koşu yine aynı. Şehrin yüzleri (ön işlemden önce, ölçüme girmez) 10 milyon blokta 32 s'de hazırlanır.
- **Birim boyla değişmez.** Yaprak grubun ortanca kenarı her boyda 1 birimdir; üst düzeylerinki 3,5–4, 13–16, 51–60 ve 205 birim (düzey başına ~4 kat: yassı şehirde 16 üye).
- **Zemin** (açık nokta). Zeminin üst yüzü bir yaprak grubun ve bütün üst gruplarının kutusunu şehir boyu yapar (en büyük kutu 100 bin blokta 132, 10 milyonda 1.311 birim): düzey başına bir grup. Yaprak grupların %1–1,5'i ortancalarının 4 katından büyüktür (Morton eğrisinin sıçradığı koşular, uzun bloklar). Model eğitilince ölçülür (T3.4t2); gerekirse böyle yüzler en üst düzeye ayrı satır olarak alınır.

### 3.2 Not (T3.4t2; yazıldı)

Kod `tools/train/levels.py` (`Levels.write`); pencerede `rust/tetra-viewer/src/levels.rs` (`write_note`).

- **Yaprak vektörü** grubun üçgenlerinden yazılır. Üçgenin köşeleri grubun kutusuna göredir: (köşe − kutunun merkezi) / grubun birimi. Üçgen başına iki işaret: okuma dizisinde öncekiyle aynı yüzde mi, aynı cisimde mi (sıra numaralarının yerine). Üçgen 32 sayılık kısa vektöre iner; 16'sı ve varlık işaretleri yan yana yaprak yazıcıdan (528 → 256 → 128) geçer.
- **Üst düzeyin vektörü** üyelerin kısa vektörlerinden (notları 128 → 32) ve her üyenin kutusunun kendi kutusuna göre yerinden (6 sayı, aynı bölmeyle) yazılır: 16 × (32 + 84 + 1) → 256 → 128.
- **Aynı yazıcı her üst düzeyde.** Üst düzeylerin yazıcısı ve "aç" kafası ortak ağırlıklıdır; yaprak yazıcı ayrıdır. Yaprak ve üst vektöre öğrenilen birer tür vektörü eklenir. Düzey sayısı sahneyle değişir, ağırlık değişmez.
- **Boş yerli grup.** Üyenin var olup olmadığı yazıcıya işaretle verilir; olmayan üyenin sayıları sıfırdır. Değişen sahnenin ("9.") ve derin notun ("3.5") dayanağıdır.
- **Notu model yazar** (K117). Yazıcı yalnız sorgunun eğitimiyle eğitilir.

### 3.3 Girdiler (T3.4t2; yazıldı)

- **Çıkanlar.** Üçgen, yüz ve cisim sayımları; üçgenin, yüzün ve cismin sıra numaraları; dizideki yer; sahnenin kutusu; gözün sahnedeki yeri. Modelin girdisinde bunların hiçbiri yoktur.
- **Sorgunun çerçevesi** (K132, K134). Satırın geometrisi göze göredir ve kameranın eksenlerindedir: (nokta − göz) sağ, yukarı ve ileri eksenlerine çevrilir, sahnenin birimine bölünür. Eksenler kameranın bakışından ve yukarısından f32'de kurulur (`frame_of`). Bölme ve izdüşüm modelindir.
- **Grup satırı.** Notun vektörü artı kutunun 8 köşesinin (sorgunun çerçevesinde, 24 sayı) ve gözün grubun kendi çerçevesindeki yerinin ((göz − kutunun merkezi) / grubun birimi, 3 sayı) iki katmandan (378 → 128 → 128) geçmiş hâli.
- **Okunan üçgen.** Üç köşesi sorgunun çerçevesinde ve iki işareti; iki katman (128 → 128 → 128). Yüzün satırı okunan üçgenlerinin toplamıdır.
- **Kamera satırı.** Görüş açısı, en-boy oranı ve kameranın üç ekseni (sahnenin eksenlerinde 9 sayı): notun çerçevesi ile sorgunun çerçevesi arasındaki dönüş.
- **Sayı kodlayıcı** (`LogNumbers`). Sayının kendisi, işaretli logaritması (sign · log(1 + |x|)) ve öğrenilen frekanslarda 6 sinüs ve kosinüsü. Oran, yani izdüşümün gerektirdiği bölme, logaritmada farktır.
- **Sınama** (`data/scripts/levels_check.py`, git dışında). Sahne (0,25; −0,125; 0,5) kaydırılıp 4 kat büyütülünce, göz ve birim onunla, okunan yerler aynı, puanların farkı en çok 4·10⁻⁷'dir: girdiler sahnenin yerini ve ölçeğini taşımaz.
- **Kesinlik.** 10 milyon blokta blok küpün ~1/6.000'idir; f32'de çıkarma bloğun binde birkaçı kadar yuvarlar. Bugün sorun görülmedi; görülürse çıkarma çekirdeğin tamsayı ızgarasında yapılır.

### 3.4 Sorgu (T3.4t2; yazıldı)

- **İlk geçiş** kamera satırı ve en üst düzeyin bütün grup satırlarıdır; boyu sahneyle büyümez (en çok 256).
- **Aç.** Yaprak olmayan ve açılmamış her grup satırı her turda "aç" kararını verir; açılan grubun üyeleri satır olur. Yaprak grup kendi üçgenlerinin her biri için "okunsun mu" der. Aynı turda açılan yaprak gruplar, geçişten geçmemiş satırlarıyla (not ve kutu) o turda da ister: iniş bir tur kısalır. Okunan yüzün istekleri sürer: hiçbir şey, yüzün kalanı, okuma dizisinde sonraki ya da önceki 2 ya da 8 üçgen, cismin kalanı.
- **Bitirme.** Bir şey okunduktan sonra kamera satırı her turda bitirip bitirmediğine karar verir. Ne açan ne yeni okuyan görüş biter.
- **Tur sayısı** düzey sayısı + 2'dir (`--extra`); turların öğrenilen vektörleri 16'dır.
- **Tavan** satır sayısıdır: bir görüş en çok 16.384 üçgen okur (`--cap-rows`); aşan istek modelin kendi sırasıyla kesilir (önce yüzlerin istedikleri, sonra yaprakların istekleri olasılıkça). Pencerede bir geçiş en çok 262.144 satırdır; aşan açmalar olasılıkça kesilir, sorgu reddedilmez.
- **Kararlar** getirisiyle eğitilir ("3.5"); ölçümde her karar en olası olandır (K121).
- **Elle yazılmış parça yoktur** (K110, K113, K132). Kutuya görüş alanı sınaması, uzaklığa göre eleme ya da sıralama yazılmaz.

### 3.5 Puan ve eğitim (T3.4t2; yazıldı)

- **Doğruluk** görünen ağırlıklıdır (K131): görünen yüzün kaybı görüşün görünen ağırlığına, gizli yüzünkü sahnenin bütün ağırlığına bölünür.
- **İş terimi** görüşün görünen üçgen sayısına (en az 128, `--work-floor`) bölünür: okunan üçgenler, artı 0,5 çarpı okunan yüzlerin ve grup satırlarının geçişleri (dört geçiş bir okumaya eşit). Görünenin iki katını okumak her sahnede aynı tartılır.
- **"Aç"ın getirisi.** Grubun o tura dek okunmamış üçgenlerinden okunmaya değenlerin getirisi (artı olanlar; grup okuma dizisinin bir koşusu olduğundan önek toplamıyla), eksi üyelerinin satırlarının sonraki geçişlerinin işi. Notun ve yüzün isteği, bitirme ve keşif `okuyan-model.md` "6."daki gibidir.
- **Derin not.** Eğitimde her toplu işte sahnenin grupları yeniden çekilir: en üst düzeyin sınırı 4, 8, 16, 32 ya da 64; gruplar yarı olasılıkla dolu, yoksa grup başına 2–16 üye. 100 bloklu şehrin notu 3, 1.600 bloklununki 4 düzeye çıkar. Ölçümde ve pencerede gruplar standarttır (`Shape::STANDARD`); kutuları çekirdeğinkilerle bit düzeyinde aynıdır.
- **Başlangıç.** Kodlayıcılar, yazıcı, "aç" kafası ve tur vektörleri yeni başlar; gövde ve öbür kafalar `gorunen-w03-s1`'den alınır (`--init`; 137 tensörün 96'sı). Dikkat özet biçimidir (64 özet, kamera satırı; "2.").
- **Veri.** Kayıtlı oturumların görüşleri ve sıraları ("7.", "3.1"); tur 21.600 görüş, havuz 16.402 (K127).

### 3.6 GPU (T3.4t3; yazıldı)

Tasarım değişti (Claude'un tasarımı, 2026-12-01): not ve sahnenin dizileri GPU'ya değil ana belleğe yazılır; GPU yalnız sorgunun satırları üzerinde ağı koşturur. Ayrıntı `okuyan-model-cikarim.md` "9."dadır.

- **Yükleme.** Sıralama, kutular ve birim çekirdektedir; notun düzeyleri GPU'da alttan üste, parça parça yazılır (4.096 yaprak, 2.048 üst grup) ve ana belleğe okunur.
- **Sınırlar.** GPU'nun belleği satırlarla büyür, sahneyle büyümez: `TRIANGLES_MOST` ve notun bir geçişe sığma koşulu yoktur. Satır başına ~6 KB.
- **Bellek.** 10 milyon blokta notun tamamı ana bellekte ~3,8 GB'dir (f32); sahnenin köşeleri ~4,3 GB. Z-buffer'ın kimlik görüntüsü köşeleri 6 milyon üçgenlik tamponlara bölerek çizer (`identity.rs`).

## 4. Büyük sahnenin sorunlarını temsil eden küçük sahneler (T3.4u2; K126, K134)

- **Yöntem** (K134). Bozulan bakış büyük sahnede bulunur (250 bin üçgenden çok üçgenli sahnede z-buffer'ın kimlik görüntüsüyle, "8."). Nedeni ayrılır: uzaklık, art arda örtme, notun düzey sayısı, çok küçük yüz kalabalığı. O nedeni taşıyan küçük sahne kurulur; tet kamerası kesin etiketi verir; görüşleri havuza adaydır ("5."). Şehre özgü değildir: aynı yol karışık sahnede ve açılan dosyada geçerlidir (K130).
- **Neden tutar.** Girdiler boyu taşımayınca ("3.3") küçük sahnedeki durum modele büyük sahnedekiyle aynı sayılarla görünür.
- **Temsil edilemeyen.** Yüz binlerce satırlı sorgunun kendisi, bellek ve süre: eğitimden değil yapıdan gelir; büyük sahnede pencerede ölçülür ("8.").

**Geniş zeminli seyrek şehir** (uzaklık):

- **Tanım.** Zemin, C × C parsellik bir şehrin zeminidir. N blok (N, C²'den çok küçük) parsellerin tohumla seçilen N'sine konur. Blokların boyları ve parsel içindeki yerleri bugünkü şehrinkilerdir (`rust/tetra/src/scenes/city.rs`).
- **Neden benzer.** Sahne küpün yarısına ölçeklenir (K57): blok, sahnenin kutusuna oranla büyük şehirdeki kadar küçüktür. Bakış uzaklıkları ve blokların ekrandaki boyları büyük şehrinkilerdir.
- **Neden ucuz.** Üçgen sayısı küçük şehrinkidir: tet kamerasının ve eğitim adımının küçük şehirdeki hızı beklenir (ölçülür).
- **Benzemediği.** Sayımlar ve dizinin uzunluğu küçüktür ("6."). Örtme seyrektir: alçak uçuşta blokların çoğu görünür.
- **İlk boylar** (ölçümle değişir): N 100–500; C 40, 80 ve 160 (1.600, 6.400 ve 25.600 blokluk şehrin zemini); K134 ile C 640 ve 3.162 de (10 milyon blokluk şehrin zemini). Eğitim sahnesinde blok sayısı bugünkü en büyüğü (1.600) aşmaz.
- **Hücre, tohum, poz.** Yeni hücre adı ve kodu `dataset.rs`'te (`Cell`); tohum düzeni ve poz karışımı oturumlarınkidir (`oturumlu-egitim.md` "1.", "2."). Alçak uçuş ve uzak bakış zor görüşlerin adayıdır (K122).
- **Çekirdek.** Yeni biçim çekirdektedir (K6). Bugünkü şehirlerin sahneleri bit bit aynı kalır (K4, K10). Izgara adımı zeminin eniyle büyür: zeminle blokların arasındaki açıklık (`FLOOR_GAP`) C = 160'ta ~50 adımdır; yazılır.

**Öbür temsilci sahneler** (K134):

- **Mahalleli şehir** (yakın örtme ile uzak mesafe birlikte): sık mahalleler, aralarında boş zemin.
- **Uzun, dar şehir** (art arda örtme): 1.600 blok 10 × 160 dizilir; sokak boyunca 160 sıra art arda örter.
- **Çok uzaktan bakış** (çok küçük yüz kalabalığı): küçük şehre, blokları pikselden küçük gösteren uzaklıktan pozlar; yeni sahne gerekmez, poz karışımına girer.
- **Derin not** (notun düzey sayısı) sahne değil eğitim ayarıdır ("3.5").
- Yeni biçimler çekirdektedir; bugünkü şehirlerin sahneleri bit bit aynı kalır (K4, K10). Hangi sahnenin önce kurulacağını büyük sahnede bozulan bakışlar belirler.

## 5. Sabit havuz: öğrenilen pozun yerine zor poz (T3.4u3; K127)

- **Bugünkü düzen** (`okuyan-model.md` "11.4"). Tur 21.600 görüş: 8.640 olağan (32 cisimli karışık sahne), 12.960 zor havuzdan. Havuz 16.402 görüş: karışık 13.252, büyük sahneler 3.150 (sahne başına en çok 50). Bu sayılar artmaz.
- **Yenileme.** Güncel model havuzu ve adayları puanlar. Öğrenilen görüşler havuzdan çıkar; adayların en zorları yerlerine girer; havuzun boyu aynı kalır.
- **Öğrenilen** (başlangıç tanımı; ölçümle değişir): güncel modelde kaçan görünür alanı havuza giriş eşiğinin altına inen görüş (büyük sahnelerin havuzunda %5,04; `okuyan-model-olcumleri.md` "9.7").
- **Adaylar.** Kayıtlı olup havuzda olmayan görüşler ("7.") ve geniş zeminli seyrek şehirlerin görüşleri ("4."). Sahne başına en çok 50 görüş (K122) sürer.
- **Ezber.** Havuz ezberlenir ("9.6", "9.8"). Yenileme bunu ölçer: çıkan görüşlerin payı ve taze sahnelerle fark yazılır.
- **Girmeyenler.** Taze ve test sahneleri havuza girmez (K119); 6.400 ve 25.600 blok eğitime girmez (K126).

## 6. Boyu taşıyan girdiler: eğitimsiz tanı (T3.4u1)

- **Soru.** Model 4.000 blokta neden tavana dek okur?
- **Adaylar** (Claude'un okuması): sayımların logaritması (kamera katmanları; ölçek 1/16); üçgenin, yüzün ve cismin sıra numaraları (ölçek 1/1.024, sinüslü); dizideki yer; notun sahneyle çoğalan vektörleri (dikkatin seyrelmesi).
- **Yöntem.** Eğitim yoktur. `buyuk-w003-s1`, kayıtlı 1.600 ve 6.400 bloklu şehirlerde ("7."). Her koşuda bir girdi eğitimde gördüğü aralığa çekilir; okunan pay, tur sayısı ve doğru alan yazılır.
- **Sonuç** (2026-11-30; `okuyan-model-olcumleri.md` "9.13"). 6.400 bloklu kayıtlı şehrin sokak bakışlarında sayımlar boyun bir kısmını taşır: sınıra çekilince doğru alan %96,7 → %98,2. Sıra numaralarını ölçeklemek ve yeri sarmak kötüleştirir: model onları göreli konum olarak kullanır. Tavana dek okumayı kayıtlı veri sınamaz (sokak bakışında model %12 okur; alçak uçuşun kaydı yoktur, K126).
- **Sonucun yeri.** Boyu taşıyan girdi bulunursa göreli biçimi (ya da çıkarılması) bir sonraki eğitime girer; hangi eğitime gireceği kullanıcıya sorulur.

## 7. Kayıtlı veri (2026-11-30, git dışında, `data/`)

| Küme | Büyük şehirler | Görüş |
|---|---|---|
| Oturum 1–3 (`session-<k>/train`, `fresh`) | 300, 500, 1.600 blok; hücre başına 18 eğitim, 6 taze sahne | sahne başına 600 |
| Sabit test (`fixed/test`) | 100, 300, 500, 1.600 blok; hücre başına 2 sahne | sahne başına 300 |
| Puanlama (`fixed/score`) | 6.400 ve 25.600 blok, birer sahne | 300'er, sokak boyunca |

- Oturum 1–3'ün büyük şehirlerinin 32.400 eğitim görüşünün 2.700'ü havuzdadır; kalanı adaydır ("5.").
- 4.000 blokun kaydı yoktur. Pencerede birkaç pozu kesin görüşle ölçülür (`okuyan-model-cikarim.md` "6.").
- Oturum 4–6: `city100` ve `clutter`; oturum 7: `clutter200`. Yoksa `--export-session` ile yeniden üretilir (`oturumlu-egitim.md`).

## 8. Görmediği boyun ölçüsü

- **250 bin üçgenden çok üçgenli sahne** (K133, K135; şehirde ~20.800 blok ve üstü): doğrulama z-buffer'ın kimlik görüntüsüyledir (her pikselde hangi yüz görünür); tet ağı kurulmaz. Yalnız ölçüdür: eğitime girmez, kabul basamağı değildir. Ölçünün kendisi kayıtlı 6.400 ve 25.600 bloklu şehirlerde tet kamerasının doğru alanıyla yan yana sınanır.
- **Kayıtlı 6.400 ve 25.600 blok** (eğitime girmez): K73'ün doğru alanı, okunan yüzün görünen yüze oranı, tur sayısı, iş. 25.600 blok (307 bin üçgen) sınırın üstündedir: kayıtlı etiketleri durur, z-buffer ölçüsünün sınamasıdır (K135).
- **Pencere**, 4.000 ve 6.400 blok, `okuyan-model-cikarim.md` "6."nın pozları: görünen yüz, okunan yüz, geçiş, sorgu süresi.
- **Pencere, büyük boylar** (ağsız sahne; B-22'nin pozu ve uzaktan bakış): 40 bin, 100 bin, 1 milyon ve 10 milyon blok. Yükleme süresi, bellek, satır, okunan yüz, geçiş, sorgu süresi; doğruluk z-buffer ölçüsüyle. Model kullanıcıya verilmeden önce bu boylarda koşulur: kullanıcı modeli büyük, ağsız şehirlerle dener.
- **Şehir dışı** (K130): `clutter200` ve örnek ağaç (531 bin üçgen; sınırın üstünde, z-buffer ölçüsüyle); aynı sayılar.
- **Yanında** aynı modelin eğitildiği en büyük boydaki (1.600 blok) sayıları ve bir önceki modelin sayıları yazılır.

## 9. Değişen sahne (T3.5; K133)

- **Kapsam.** Yer değiştirme, nesne ekleme ve silme.
- **Bugünkü kural.** Her değişiklik sahne değişikliğidir: ön işlem ve not baştan çalışır (O(n); 10 milyon blokta saniyeler, ölçülmedi). Arada bir yapılan düzenlemede yeter, sürekli değişen sahnede yetmez.
- **Yerel güncelleme** (tasarım). Eklenen nesnenin üçgenleri Morton anahtarına en yakın yaprak grupların boş yerlerine girer. Dolu grup ikiye bölünür, üst grup yeni üyeyi alır; o da doluysa bölünür. Silinen üçgenin yeri boş kalır; yarıdan az dolu komşu gruplar birleşir. Değişen grubun ve üst gruplarının kutusu ve notu yeniden yazılır: düzey sayısı kadar yazım.
- **Yer değiştirme.** Nesne grubunun kutusunda kalıyorsa yalnız yeniden yazımdır; çıkıyorsa silme ve eklemedir.
- **Tam yeniden kurma.** Çok değişiklikten sonra gruplar dağılır; ön işlem baştan çalışır (K132). Ne zaman gerektiği ölçülür (kutuların örtüşmesi, doluluk).
- **T3.4t'ye düşen.** Not biçimi boş yerli gruplarla eğitilir ("3.2", "3.5"); T3.5'te biçim ve ağırlık değişmez.
- **Ölçü.** `noral-gorunurluk.md` "3."teki üç durum ile ekleme ve silme: güncellemenin kare maliyeti.
