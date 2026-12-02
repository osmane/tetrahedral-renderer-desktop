# Asset akışı ve pop-in: z-buffer'ın zorlandığı sahneler

Tür S (K69, K70, K91, K109; T3.6). Kapalı bir çizginin kaydıdır (K109): önden bilgi, cevap bütçesi ve yükleme politikası modelin işi değildir; bu belgenin sonuçları modelin ölçüsü ya da gerekçesi olarak kullanılmaz, model burada ölçülmez. Bu belge z-buffer'ın zorlandığı sahnelerin (asset akışı) ölçümünün kaydıdır. K91'den beri bu kazanç yüz modelinin doğru görünürlüğünün doğal sonucu sayılır; modelin kabulü doğruluktur, akış kapısı ve ayrı akış modeli yoktur. Bu belge sorunu, tet kamerasının ve modelin katkısını, T3.6'nın benzetimini ve sonucunu yazar. Kod `rust/tetra-viewer/src/stream.rs`; komutlar "3."tedir.

## 1. Sorun

- **Z-buffer görünürlüğü çizerken bulur.** Bir yüzeyin görünüp görünmediği ancak GPU'da çizilince bilinir. Bu yüzden görünürlük, neyin yükleneceğini ya da çizileceğini önceden seçmeye yardım etmez.
- **Asset akışı.** Belleğe (GPU ya da RAM) sığmayan sahnede ayrıntılı veriler (asset: ayrıntılı geometri, doku) diskten parça parça yüklenir. Z-buffer'a dayanan yükleme, nesneleri uzaklığa ve frustuma göre seçer: örtülü, hiç görünmeyecek nesneler de yüklenir. Bellek ve bant genişliği boşa gider; bütçe dolunca görünecek nesneye yer kalmaz.
- **Geri bildirimle akış.** Bir başka yaygın yol, son karede çizilene bakıp neyin isteneceğine karar vermektir. İstek görünürlükten sonra gelir: yeni görünen bölge önce boş ya da kaba görünür, ayrıntı birkaç kare sonra gelir.
- **Pop-in.** Görünmesi gereken bir nesnenin o karede ekranda olmaması ya da geç (ya da kaba) belirmesi. Nedenleri:
  - asset zamanında yüklenmemiştir;
  - örtü ayıklaması önceki karenin derinliğine (Hi-Z, örtü sorgusu) dayanır, yeni açılan bölgeyi bir kare geç görür; ikinci bir geçiş bunu düzeltir ama bedeli vardır;
  - hareket eden bir örtücü çekilince arkası birden açılır.
  Ayrıntı düzeyi (LOD) geçişinin pop-in'i ilk ölçümün dışındadır.
- **Zorlandığı sahne.** Büyük ve yoğun örtülü (sokak düzeyinde şehrin çoğu gizlidir), kamerası köşeden döner ya da binanın arkasından çıkar, hızlı döner; örtücüleri hareket eder; asset'leri belleğe sığmaz.

## 2. Tet kamerasının ve modelin katkısı

- **Görünürlük çizimden önce ve GPU'suz bulunur.** Tet kamerası görünen kümeyi sahnenin yapısından (tet ağı) bulur; asset'lerin yüklü olması gerekmez. Bugünkü kutular görünürlüğün kaba geometrisidir; benzetimde asset, kutuya bağlı yapay bir yüktür ("3.").
- **Önceden sorgu.** Görünürlük kameranın gelecekteki pozları için de sorgulanabilir: yol biliniyorsa ya da tahmin ediliyorsa yükleme görünmeden önce başlar (önden yükleme).
- **Süre bütçesi farklıdır.** Çizim geçişinde görünürlük kareyi bekletir, bu yüzden kazanç µs'lerle ölçülür: kusursuz etiket bile kare başına 14–91 µs kazandırır (`hiz-payi.md` "4."). Akışta görünürlük yükleme kararını besler; kareden ayrı ve önce koşabilir. Bütçesi yüklemenin öncülüğü kadardır: kare değil, kareler.
- **Modelsiz seçenek.** Tet kamerasının görüşü 25.600 blokta 10 işçide kayıtlı yolda ortanca 94 ms, akış yolunda 188 ms'dir ("4."); 60 Hz'de 6 ve 11 kare. Birkaç kare önden sorgu tet kamerasının kendisiyle de yapılabilir (`noral-gorunurluk.md` "7."). Benzetim bunu T<d>+8 olarak karşılaştırır ("3.", "5.").
- **Modelin rolü.** Tet kamerasından ucuz bir görünürlük: çıktısı görünen yüzeylerdir, kamerası etkileşimlidir (K71). Akışta kullanılırsa nesne düzeyinde, 8 kare önüne kadar, en az her 2–4 karede bir cevap gerekir ("5."). Yanlış "gizli" pop-in demektir, yanlış "görünür" belleği boşa harcar; yön K59'unkidir (`noral-gorunurluk.md` "5." Eğitimin yönü).
- **Hareketli sahne** (K68). Örtücü hareket edince açılan bölge pop-in'in kaynaklarından biridir. Kaydın karede değişen dönüşümleri yazması gerekir (`etiket-kaydi.md` "7.").

## 3. Benzetim (T3.6)

Kusursuz görünürlüğün (tet kamerası) z-buffer'a dayanan akışa karşı payı benzetimle ölçülür (K70). T3.2'nin karşılığıdır; modelin bu hedefteki değeri bu payla sınırlıdır.

- **Komutlar** (`main.rs`'in başı). `--export-labels <kayıt> <kutu> --path walk|stream` kaydı yazar (`etiket-kaydi.md` "1."). `--count-pixels <kayıt> <pikseller> [--backend …]` öğretmenin kimlik görüntüsünden her karede nesne başına pikseli sayar: bütün sahne, derinlik testli, ayıklamasız, 1920 × 1080 (`paths::object_pixels`); dosya kayda FNV-1a 64 karmasıyla bağlıdır. `--simulate-stream <kayıt> <pikseller> [--out <satırlar.tsv>]` benzetimi koşar, raporu basar ve her koşunun satırını yazar.
- **Asset.** Zeminin dışındaki her nesnenin asset'i yüzey alanıyla orantılıdır: birim alan başına 1.024 bayt (bir kutu birkaç yüz KB). Zemin hep yüklüdür. Asset boyu benzetimin maliyet modelidir; görünürlüğe ve çizime girmez.
- **Yükleyici.** Politika her karede istediği nesneleri öncelik sırasıyla verir; bütçeye sığan baş kısım istenir. Yer gerekince en uzun süredir istenmeyen yerleşik nesne çıkarılır (LRU). Eksikler sırayla tek kanaldan yüklenir: kanal kare başına B bayt geçirir, bir yükleme baytları geçtikten L kare sonra kullanılır (L = 0: aynı karede). Yükleme kesilmez; yoldaki nesne bellekte yer tutar.
- **Belirlenimci.** Disk ve GPU yoktur; sonuç girdinin (kayıt, piksel dosyası, parametreler) işlevidir ve iş parçacığı sayısından bağımsızdır.
- **Bölüm.** Yolun her bölümü ayrı bir yoldur; bölümler arası kesintidir. Bölüm ısınmış başlar: her politikanın yerleşik kümesi ilk karedeki isteğidir (kamera orada durmuş gibi). İlk kareden önceki ve sonuncudan sonraki kareler ilk ve son karedir.

| Ad | Neyi, hangi sırayla ister |
|---|---|
| Z0 | Bütün nesneler, gözün nesnenin sınır kutusuna uzaklığıyla (ızgara birimi) |
| Z1 | Frustumun değdiği nesneler, uzaklıkla; frustum çekirdeğinkidir (`Frustum::meets`, kesin) |
| Z2 | Z1, önceki karede frustumda olup pikseli olmayanlar çıkarılmış: önceki karenin derinliğiyle ayıklamanın (Hi-Z) bir kare geç ama kusursuz hâli |
| Z3 | Önceki karede pikseli olanlar, pikselle (geri bildirim) |
| V<k> | Bu kareden k kare sonrasına kadar görünenler (kaydın parçaları); penceredeki pikselleri çok olan önce. V0: kusursuz görünürlük şimdi |
| V<k>+Z0 | V<k>; kalan bellek Z0'ın sırasıyla dolar |
| T<d> | Tet kamerasının kendisi: görüşler art arda koşar, her biri d kare sürer; kare, d ile 2d kare önce başlayan görüşün kümesini bilir |
| T<d>+8 | Aynı kamera, yol önden biliniyor: her görüş, bittiği kareden 8 kare sonraki pozun görüşüdür; kare, önündeki 8 karenin her d'sinden birini bilir (modelsiz seçenek) |

- **Eklenenler** (K70'in listesine). Z0, dönüşte frustumsuz uzaklığın iyi olup olmadığı için; pay Z0–Z3'ün en iyisine göredir, Z0 z-buffer tarafını güçlendirir. V<k>+Z0, saf V'nin kullanmadığı belleği doldurmak için. T<d>+8, "2."nin modelsiz seçeneği için.
- **Öncelik** (ölçümde bulundu). V<k> önce "ilk görünen önce" sırasıyla yüklüyordu. Yükleme kesilmediği için az pikselli ama büyük bir nesne, bir kare sonra çok piksel kaplayacak nesnenin önünü tıkıyor, V1 V0'dan kötü çıkıyordu (100 blok, hızlı dönüş). Öncelik penceredeki piksellerin toplamıdır: tehlikedeki pop-in.
- **Ölçütler** (bölüm boyunca; `stream::Outcome`). Pop-in alanı: öğretmenin görüntüsünde pikseli olan ama yüklü olmayan nesnelerin pikselleri, karelerin toplamı; görünen piksellere oranı pop-in payıdır. Pop-in olayları (bir nesnenin art arda karelerde görünür ve yüksüz olması) ve süreleri. Yerleşik bayt, en çok tutulan bayt, yüklenen bayt ve boşa yüklenen bayt (bölümde hiç görünmeyen nesneler için).
- **Parametreler** (K70). Bellek bütçesi bölümün en büyük görünen kümesinin (baytı) 1, 1,5, 2, 3, 4, 6, 8, 12, 16, 24 ve 32 katı. Bant genişliği bu kümeyi 4, 16 ya da 64 karede yükleyecek kadar; gecikme 0, 2 ya da 6 kare; kare 60 Hz sayılır. Varsayılan okuma 16 kare ve 2 karedir.
- **Sahne.** Ayrık, zeminli şehir, tohum 1, zarf w = 0,01; 6.400 ve 25.600 blok (K68), hücresiz kayıt.
- **Kayıtlı yol** (`walk`, 4 × 75 kare; `gezer-kamera.md` "6."). Çok hızlıdır: sokakta kare başına 6.400 blokta ~10, 25.600 blokta ~21 birim (bir ve iki parsel).
- **Akış yolu** (`stream`; `measure::stream_poses`). Sokak düzeyinde (yükseklik 1,5), kare başına 0,25 birim (60 Hz'de 15 birim/s), bir bölüm bir öncekinin bittiği yerden başlar:
  - `street`: sokakta 6 parsel, ileri bakarak (240 kare);
  - `corner`: kavşağa 1 parsel, 30 karede çeyrek dönüş, ara sokakta 1 parsel (110 kare);
  - `past-buildings`: ara sokakta 4 parsel, yana bakarak; binalar görüşü kapar, aradaki her sokak açar (160 kare);
  - `fast-turn`: yerinde 60 karede tam dönüş, 360°/s (60 kare).
- **Sınama.** `stream.rs`'in birim testleri: önden bilen politika nesne görünmeden yükler, LRU, tet kamerasının bildiği pozlar (iki biçimde), piksel dosyası. `tests/stream.rs`: 16 bloklu kayıtta 1 ve 4 iş parçacığında aynı satırlar, bütçe aşılmaz; akış yolunun bölümleri, adımı ve dönüşü. V politikaları bağımsız bir Python modeliyle 100 blokta 16 durumda (tahliyeli) aynı pop-in'i verdi.

## 4. Sonuç

Ölçüm makinesi (K3), release; piksel sayımı Vulkan. Benzetim 570 karede 1–2 s, piksel sayımı ~8 s, akış yolunun kaydı 6.400 blokta 33 s, 25.600 blokta 135 s. Öğretmenin görüntüsünde parçası olmayan nesne pikseli hiçbir karede yoktur.

| Blok, yol: bölüm | Kare | En büyük görünen küme / asset'ler | Görüş: ortanca, %95 (ms) |
|---|---:|---:|---:|
| 6.400, walk: sokakta, şehrin üstünde, kutuya iniş, kutudan çıkış | 4 × 75 | %0,85, %3,6, %0,50, %0,51 | 53 ve 167, 94 ve 192, 3 ve 8, 0,1 ve 28 |
| 6.400, stream: street, corner, past-buildings, fast-turn | 240, 110, 160, 60 | %0,67, %0,64, %0,53, %0,63 | 53 ve 66, 56 ve 141, 17 ve 67, 69 ve 142 |
| 25.600, walk | 4 × 75 | %0,23, %0,94, %0,17, %0,11 | 189 ve 629, 214 ve 1.090, 3 ve 9, 95 ve 135 |
| 25.600, stream | 240, 110, 160, 60 | %0,19, %0,30, %0,19, %0,21 | 193 ve 248, 218 ve 663, 81 ve 221, 259 ve 607 |

**Pop-in payı** (görünen piksellerin %'si), varsayılan okuma, bütçe 1×. Kutuya inişte göz çatıdadır; hiçbir politikada pop-in yoktur.

| Blok, bölüm | En iyi Z | V0 | V2 | V4 | V8 | V0+Z0 | T2+8 | T8+8 |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 6.400, walk: sokakta | Z2 29,6 | 20,4 | 0,36 | 0,031 | 0,007 | 20,4 | 2,2 | 27,3 |
| 6.400, walk: şehrin üstünde | Z2 49,9 | 50,8 | 12,7 | 6,5 | 4,9 | 50,8 | 7,0 | 30,8 |
| 6.400, walk: kutudan çıkış | Z2 0,155 | 0,132 | 0 | 0 | 0 | 0,010 | 0 | 0,004 |
| 6.400, street | Z2 0,124 | 0,075 | 0 | 0 | 0 | 0,136 | 0 | 0,094 |
| 6.400, corner | Z2 0,263 | 0,236 | 0,026 | 0,003 | 0,001 | 0,130 | 0,001 | 0,053 |
| 6.400, past-buildings | Z1 0,228 | 0,974 | 0,075 | 0,002 | 0 | 0,208 | 0,005 | 0,237 |
| 6.400, fast-turn | Z2 3,3 | 4,2 | 0,37 | 0,062 | 0,025 | 1,8 | 0,026 | 0,205 |
| 25.600, walk: sokakta | Z2 46,5 | 68,6 | 8,8 | 2,7 | 2,1 | 70,1 | 11,8 | 38,4 |
| 25.600, walk: şehrin üstünde | Z2 98,8 | 98,3 | 33,6 | 20,8 | 19,0 | 98,3 | 26,5 | 60,3 |
| 25.600, walk: kutudan çıkış | Z2 0,021 | 0,008 | 0 | 0 | 0 | 0,001 | 0 | 0 |
| 25.600, street | Z2 0,086 | 0,054 | 0 | 0 | 0 | 0,050 | 0 | 0,031 |
| 25.600, corner | Z2 0,200 | 0,273 | 0,003 | 0 | 0 | 0,037 | 0 | 0,001 |
| 25.600, past-buildings | Z1 0,113 | 0,788 | 0,007 | 0 | 0 | 0,117 | 0 | 0,077 |
| 25.600, fast-turn | Z0 2,2 | 4,4 | 0,17 | 0,024 | 0,004 | 2,0 | 0,004 | 0,217 |

- **Tet kamerası tepkiselken** (T1–T8) en iyi Z'yi hiçbir durumda geçmez: bir kare geç bile olsa (T1) Z3'ün kesin hâlidir, Z2'nin frustuma yeni gireni alması ondan iyidir. Akış yolunda 1×'te T2 %0,19–15, T8 %1,7–47 pop-in verir.
- **Aynı pop-in'de bellek** (varsayılan okuma; pop-in payı ≤ %0,1 olan en küçük bütçe). V4 ve V8 1×'te yeter; V2 de yeter, fast-turn'de ve kayıtlı yolun sokağında yetmez. En iyi Z akış yolunda 1–1,5× (street), 1,5–4× (past-buildings), 12× (corner), 12–16× (fast-turn), kutudan çıkışta 1–8× ister; V0+Z0 1–6×. 25.600'ün kayıtlı yolunun sokağında ve şehrin üstünde hiçbir politika %0,1'e inmez (kanal doyar). 6.400'de sokakta V4 ve V8 1×'te iner, en iyi Z hiçbir bütçede; şehrin üstünde Z0 ve V0+Z0 32×'te, V8+Z0 24×'te.
- **Boşa yüklenen** (bütçe 4×). Z0 ve Z1 akış yolunda yüklediklerinin %67–100'ünü, kayıtlı yolun sokağında %10–33'ünü hiç görünmeyecek nesnelere harcar (Z0 fast-turn'de yüklemez: yakınındakiler başta yüklüdür). Z2'nin payı corner ve past-buildings'te %51–77'dir. V'ler boşa yüklemez (tanım gereği).
- **Olaylar** (1×). 25.600'ün corner'ında Z2 95 olay, en uzunu 19 kare; V0 53 olay, en uzunu 6; V8 1 olay, 1 kare. fast-turn'de Z0 260 olay ve 16 kare, V8 99 olay ve 8 kare.

**Bütün ayarlarda** (3 bant × 3 gecikme × 11 bütçe, en iyi Z'nin pop-in'i olan durumlar; kutuya iniş dışındaki 7 bölüm). Pop-in'i en iyi Z'ye göre en az %20 azaltan durumların payı ve bölümün ortanca azalması; bölümlerin en küçüğü ve en büyüğü.

| Politika | 6.400: %20'yi geçen | ortanca azalma | 25.600: %20'yi geçen | ortanca azalma |
|---|---:|---:|---:|---:|
| V0 | %11–42 | −%1.845 ile %10 | %16–94 | −%3.295 ile %61 |
| V2 | %35–72 | −%296 ile %100 | %41–100 | −%353 ile %100 |
| V4 | %44–79 | −%6 ile %100 | %47–100 | −%30 ile %100 |
| V8 | %76–100 | %82–100 | %81–100 | %73–100 |
| V0+Z0 | %26–100 | %1–100 | %22–100 | %0–100 |
| V8+Z0 | %99–100 | %89–100 | %98–100 | %78–100 |
| T1–T8 | %0 | — | %0 | — |
| T2+8 | %69–100 | %54–100 | %78–100 | %48–100 |
| T4+8 | %52–98 | %26–100 | %59–100 | %24–100 |
| T8+8 | %3–62 | −%586 ile %68 | %16–100 | −%503 ile %99 |

## 5. Okuma

- **Pay vardır, önden bilgiyle** (K70'in durması işlemez). Görünürlük 8 kare önden biliniyorsa (V8) pop-in en iyi Z'ye göre durumların %76–100'ünde en az %20, ortancada %73–100 azalır. Aynı pop-in'de (≤ %0,1) bellek en büyük görünen kümenin 1 katıdır; en iyi Z akış yolunda 1–16 kat ister: bellek payı %0–94.
- **Şimdi yetmez.** V0, yükleme gecikme ve kanal süresi kadar sürdüğü için yeni görünen her nesneyi en az o kadar geç gösterir. Az bütçede kimi bölümde Z'den iyidir, çok bütçede Z belleği önden yükleme olarak kullandığı için ondan iyidir. V0+Z0 iki yolu birleştirir: akış yolunda ortanca azalma %32–100, kayıtlı yolun sokağında ve şehrin üstünde %0–28.
- **Tet kamerası tepkiselken kazandırmaz** (T1–T8 hiçbir durumda). Yol önden biliniyorsa kazandırır: T2+8 bölümlerin hepsinde, T4+8 beşinde V8'in ortanca azalmasının en az yarısını korur, T8+8 ikisinde. Görüşün süresi 60 Hz'de 6.400 blokta ortanca 1–6 kare (%95'i 2–12), 25.600 blokta 5–16 kare (%95'i 8–65). Modelsiz yol 6.400 blokta büyük ölçüde yeter (T2+8 ile T4+8 arası), 25.600 blokta T8+8'in de gerisindedir.
- **Modelin zaman bütçesi.** Nesne düzeyinde görünürlük, 8 kare (133 ms) önündeki pozlar için, en az her 2–4 karede (33–67 ms) yeni bir cevap: T2+8 ile T4+8 arası. 25.600 blokta tet kamerasının akış yolundaki ortancası (188 ms) bunun 3–6 katıdır. Akış kapısı (K70; K91 ile kalktı) bu bütçeyle okunurdu: modelin politikası aynı bütçede V8'in payının en az yarısını korur. Temel modelin sorgusu 6.400 blokta bu bütçeye sığar (~8 ms), 25.600 blokta sığmaz (96 ms; `model.md` "3.4").
- **Akışa nesne düzeyi yeter.** Akış için gereken hangi nesnenin görüneceğidir; parçalar, halkalar ve hücreler değil. Yüz modelinin (K71) listesinden çıkan nesne kümesi akış kapısını tutmadı (T3.4d); akışın modeli nesne düzeyinde ayrı bir model oldu (K84, T3.4f; çizgi K91 ile kapandı). Büyük şehirle eğitilen nesne modeli kapıyı 6.400 blokta bütün hücrelerde, 25.600 blokta 44'ün 36'sında tutar; sorgusu iki şehirde de bütçeye sığar (2,8 ve 28 ms; `akis-modeli.md` "13.", "14.").
- **Yol tahmini gerekir.** V<k> ve T<d>+8 yolu önden bilir. Modelin kamerası etkileşimlidir (K71): önden bilgi ancak tahmin edilen pozlardan gelir; modelin girdisi o zaman tahmin edilen pozlardır. Akış yolunda son iki pozdan sabit hızla tahmin, modelin kapısının en çok bir hücresini kaybettirir (`model.md` "3.4").
- **Kayıtlı yol** hızlıdır, kanal doyar: hiçbir politika %0,1'e inmez, pay oranda kalır (V8 25.600'ün şehrin üstünde %19, en iyi Z %99).
- **Sınırlar.** Asset yapaydır ve nesne başına tektir (LOD yok); sahne durgundur; yollar azdır; Z2 gerçek Hi-Z'den cömerttir, gerçek Hi-Z'nin payı daha büyük olabilir.

## 6. Açık noktalar

- **Gerçek akış.** Pay görüldü; gerçek akış (disk ve GPU yüklemesi) görüntüleyicide denenecekse gerçek Hi-Z ve iki geçişli ayıklama o zaman yazılır (K70).
- **Yol tahmini.** Akış yolunda sabit hızla ölçüldü (`model.md` "3.4"); serbest ve düzensiz bir yolda tahminin hatası ve pop-in'e etkisi ölçülmedi.
- **Nesne düzeyinde sorgu.** Tet kamerası kesin parçaları bulur; akışa nesne kümesi yeter. Kaba bir sorgu daha hızlı olabilir; çekirdekte yazılır (K6).
- **Hareketli örtücü** ikinci adımdır; kaydın karede değişen dönüşümleri yazması gerekir (`etiket-kaydi.md` "7.").
- **LOD ve asset modeli.** Kaba ve ayrıntılı iki düzey, doku ve geometrinin ayrı akışı ölçülmedi.
