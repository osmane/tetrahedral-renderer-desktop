# Modelden beklenen ve bugünkü durum

Tür T (K108–K117). Kullanıcının modelden beklentisini, bugünkü modelin ondan ayrıldığı yerleri, 2026-11-29'un büyük sahne ölçümlerini ve konuşulan adımların durumunu toplar. Yeni altyapının görüşmesi bu belgeden sürer. Model ve çıkarımı `model.md`'de, görüntüleyicideki sınaması `yapay-zeka-gorusu.md`'de, açık sorular `GOREVLER.md`'dedir.

## 1. Beklenti (K108, K109)

- **Akış.** Sahne ekran kartındadır. Modele o anki kameranın verisi verilir; model görünen geometriyi verir. Cihazın işi bu geometriyi aslına uygun boyamaktır.
- **Ön hazırlık elle yazılmaz.** Sorgu sırasında ön hazırlık istenmez. Sahne verisi modelin işini kolaylaştırmak için elle değiştirilmez; görünür yüzeyleri veren hesabı model kendisi bulur.
- **Süzmeyi ve ön hazırlığı model öğrenir** (K110). Bir süzme gerekiyorsa onu model kendisi yapar; zaman kazandırdığı düşünülen öbür ön hazırlık işlerini de model öğrenir. Kural `docs/kurallar.md` "6."dadır.
- **Model notunu kendisi yazar** (K117). Sahne yüklenirken model sahneyi bir kez okur ve kendi özetini yazar; ne yazacağını eğitimle öğrenir. Elle seçilmiş kutu, sıralama ya da arama yapısı yoktur. Modele ayrıca sahnenin sabit boylu bilgisi verilir (kutusunun 8 köşesi, sayıları).
- **Model seçtiğini okur** (K114, K117). Sorgunun girdisi kamera, not ve sabit bilgidir. Model sahne verisinin hangi kısmını okuyacağına kendisi karar verir, okuduğu veri üzerinde birkaç işlem daha yapar, gerekirse okuduğuna göre yeniden ister. Ham sahne verisinin tamamı sorguda modelden geçmez.
- **Genelleşen ve büyük sahnede çalışan model** (K117). Sahneyle büyüyen bir tarama (her cisme dokunmak) nihai modelin ilkesine aykırıdır.
- **Elle yazılmış parça yok** (K112, K113). Yeni modelde ön süzgeç, komşuluk, yüz başına 18 sayı ve yüklemede türetilen yüz verisi yoktur. İlk sürümünün eğitimleri küçük sahnelerle yapılır ("9.").
- **Puan** (K113). Modelin döndürdüğü, beklentiye (tet kamerasının kesin görünüşü) yakınlığıyla puanlanır ve model bu puanla eğitilir. Puana modelin yaptığı işin miktarı da girer: aynı doğrulukta daha az sahne verisine dokunan model daha yüksek puan alır.
- **Avantajın yeri.** Çok nesneli sahne: uzaktaki nesnelerin gerçek zamanlı yüklenememesi (orman üstünde uçuş) ve kalabalık sahnede yakın nesnelerin geç yüklenmesi. Tet kamerası yalnız eğitim verisinin kaynağıdır; ona karşı avantaj aranmaz.
- **Akış benzetimi ölçü değildir** (K109). Önden bilgi, cevap bütçesi, yükleme politikası ve yüklenmemiş nesneler için ayrı bir sahne biçimi istenmez; model T3.6'nın benzetiminde ölçülmez.
- **Küçük geometri.** Kullanıcı, modelin görüntülenemeyecek kadar küçük geometriyi hiç döndürmemesini ve bunu sorgudan sonraki bir süzgeçle değil eğitimle öğrenmesini ister (2026-11-29).
- **Ölçü** iki sayıdır: verilen geometrinin doğruluğu (K73) ve sahne büyürken sorgunun süresi.

## 2. Bugünkü model

Akış beklentideki gibidir: sorguda yalnız kamera gider (96 bayt), liste ekran kartında kalır, yüzler sahne verisinden boyanır. Dört yerde elle yazılmış, sabit hesap vardır (`rust/tetra-viewer/src/infer.rs`):

| Parça | Ne yapar | Ne zaman |
|---|---|---|
| Yüz başına 18 sayı (öznitelikler) | Yüzün ekrandaki kutusu, uzaklığı, kameraya dönüklüğü; izdüşüm dahil | Her sorguda |
| Aday süzgeci (K80, K96) | Görüş alanının dışındaki ve arkası dönük yüzler modele girmez | Her sorguda |
| Komşuluk (K88, K93) | Bir yüz yalnız ekran kutusu onunkiyle örtüşen yüzlere bakar | Her sorguda |
| Türetilen yüz verisi | Yüzün normali, alanı, merkezi, nesnesinin açıklığı | Sahne yüklenirken |

- Öğrenilen kısım bu iskeletin içindeki ağırlıklardır: gömme, üç dikkat katmanı, puan.
- Dört parça bugünkü modellerin hâlidir (K110); yeni modelde dördü de yoktur (K113, "9."). Bugünkü modeller kendi kodlarıyla koşar.
- Komşuluk 25.600 blokta sorguyu 28,7 ms'den 7,05 ms'ye indirmişti (T3.4g); dikkatsiz ve katmansız modelde kayıp üç katıydı (`dikkat-tanisi.md` "3.").

## 3. Ölçümler (2026-11-29)

RTX 3060, Vulkan. Ağsız sahne, z-buffer'lı kamera (0,45; 0,3; 0,45), bakış −45°, −25°: uzaktan, yukarıdan. `yuz-o2`, ilk basamak. Süreler `--no-vsync --time-frames n` ile; modelin geçişi zaman damgasıyla.

| Sahne | Yüz | Aday | Liste | Sorgu ms | Yalnız yüzlerin dolaşılması ms | Z-buffer'lı kare ms |
|---|---:|---:|---:|---:|---:|---:|
| 100 kutu (T3.4c2'nin pozu, ağlı) | 606 | – | 76 | 1,05 | – | 0,49 |
| 6.400 kutu | 38.406 | 19.203 | 18.555 | ~15 | – | – |
| 21.000 kutu | 126.006 | 63.003 | 62.878 | ~66 | – | – |
| 30.000 kutu | 180.006 | 90.003 | 89.939 | 86–90 | 0,60 | 0,46 |
| Kullanıcının örnek ağacı (531.360 üçgen) | – | 520.452 | 19.504 | 1.164–1.168 | 1,79 | 0,50 |

- **Sütunlar.** Sorgu ortancadır; 6.400 ve 21.000 kutuda tek sorgudur. "Yalnız yüzlerin dolaşılması": kamera sahneden başka yöne bakar, aday çıkmaz; süre özniteliklerin ve sıkıştırmanın süresidir. Z-buffer'lı kare modelsiz, panellerle kare aralığıdır; 100 kutuda o da uzaktan bakıştan, ağsız sahnedendir.
- **Aday başına süre** 30.000 kutuda ~1,0 µs, ağaçta ~2,2 µs'dir. Sorgu görüşe giren her yüzle büyür; z-buffer'lı kare bu boylarda sahneden bağımsız ~0,5 ms'dir.
- **Öbür modeller**, 30.000 kutu. `temel-yerel-32`: 90.003 aday, liste 2 (eşik 0,05'te 4.777). `iki-yuzlu-yerel-32`: 180.006 aday, liste 9.974, tek sorgu 284–307 ms. `yuz-o2-h16`: liste 89.938.
- **Yüz ve piksel.** 30.000 kutuda listelenen 89.939 yüz, 1280 × 800 pencerede (paneller açık) ~32.000 piksel kaplar: piksel başına ~3 yüz.
- **Doğruluk** (`--infer data/fixed/test models/yuz-o2`, ilk basamak; ortalama / en kötü %5). Şehirler %99,82–99,90 / %98,14–98,67; karışık cisimler %99,35 / %92,74.
- **Bulunan iki hata düzeltildi:** 65.535'ten çok adayda boş kalan liste (T3.4n) ve uzun sorguda donan pencere (T3.4o; B-20).
- **Yineleme.** `tetra-viewer --city 30000 --layout apart-floor --no-mesh --zbuffer-at 0.45,0.3,0.45 --zbuffer-look -45,-25 --model models/yuz-o2 --ai-view model --no-vsync --time-frames 30 --shot <png>`. Ağaç için şehrin yerine `--glb <örnek ağaç>`; z-buffer'lı kare için `--model` ve `--ai-view` olmadan; 0 aday için `--zbuffer-look 135,25`.

## 4. Okuma

Claude'un okumasıdır; kullanıcı kararı değildir.

- **Süre.** Bugünkü model çok nesneli sahnede sorgu süresiyle yetmez: görüşe giren her yüz için ağın bütün katmanları koşar.
- **Eğitim ve süre.** Yalnız etiket değişirse liste kısalır, sorgu kısalmaz: süre girene bağlıdır, çıkana değil. Sorguyu kısaltan, adayın modele girmemesi ya da modelin içinde erken bırakılmasıdır. Okuma bugünkü sinir ağı içindir: onda hesabın miktarı mimariyle sabittir, eğitim değiştirmez ("7.").
- **"Küçükse görünmez"** yüz başına bir kural olamaz: uzaktan bakışta yüzlerin hepsi piksel altıdır ama birlikte ekranı kaplar; hepsi gizli sayılırsa liste boşalır.
- **Çözünürlük.** Model çözünürlüğü bilmez: girdisindeki ekran ölçüleri oransaldır.
- **Elle yazılmış parçalar olmadan** ağın izdüşümü ve kesin karşılaştırmayı ham koordinattan öğrenmesi beklenir; doğruluğun düşeceği tahmindir, ölçülmedi.

## 5. Konuşulan adımlar

| Adım | Durum |
|---|---|
| Sorgunun karelere bölünmesi | Yapıldı (K124, T3.4r5; `okuyan-model-cikarim.md` "7."); tasarımı aşağıda |
| Piksel altı adayların eğitimsiz ölçümü | Önerildi; karar yok |
| Model içinde öğrenilen eleme | Karar K110, K112–K114: neyi okuyacağına model karar verir, iş puana girer; tanıları "7."; görevi T3.4r ("9.") |
| Elle yazılmış parçalar olmadan eğitim | Karar K113: yeni modelin ilk sürümüdür (T3.4r; "9.") |
| Piksel boyu girdisi, nesne şekli gömmesi, ardışık kareler | Modele elle seçilmiş ek veri verir; öneri geri çekildi. Sahnenin sabit boylu bilgisi ve modelin kendi notu sonradan K117 ile girdi |
| Akış benzetiminde ölçüm, önden sorgu, hafif sahne biçimi | K109 ile reddedildi |
| Sahnesine eğitilen model | Ölçüldü (T3.4q, "8."); sıraya girmedi (K112) |

**Sorgunun karelere bölünmesi** (tasarım; eğitim gerektirmez). Uygulanan hâli ve ölçümü `okuyan-model-cikarim.md` "7."dedir: tek dizi yazılır ve bitince çizilen diziye kopyalanır; yeni sorgu sonraki karede başlar.

- Çizim beklemez: her kare bitmiş son listeyle çizilir.
- Sorgu karelere yayılır: her kare, sorgunun gönderimlerinden bir süre bütçesine sığanı taşır. Karenin GPU işi 1 s'nin çok altında kalır (B-20); T3.4o'nun beklemesi o zaman kalkar.
- İki işaret dizisi tutulur: biri çizilir, öbürü yazılır; sorgu bitince yer değiştirirler.
- Sorgu başladığı kamerayla biter; kamera değişmişse yenisi hemen başlar.
- Kesin görüş ve fark kipleri ile ölçüm betikleri sorguyu bekler; panelde "Sorguyu bekle" seçeneği bugünkü davranışı korur.
- Bedel: liste geç gelir (hesap: 8 ms'lik bütçeyle 30.000 kutuda ~0,2 s, ağaçta 2–3 s); arada yeni görünen yüzler eksik kalır. Toplam hesap azalmaz; tek gönderim uzunsa o da bölünür.

## 6. Açık kalan

- Sıradaki iş: T3.4r1'in büyük sahnelerle eğitimi (K122; `okuyan-model.md` "11.4"; `docs/gorevler/T3.4r.md`). Notlu biçimin uzun eğitiminde ve zor görüşlerle eğitimde basamaklar tutmadı (`okuyan-model-olcumleri.md` "9.5", "9.6"); notsuz ilk biçimde tavan okumadaydı (`arsiv/gorevler/T3.4r1-notsuz.md` "9.3").
- Açık: büyük sahnede notun da seçilerek okunması (`okuyan-model.md` "10."). İlk sürümde sorgu notun tamamına bakar.
- Kararsız: "küçük geometri" isteğinin ("1.") etikete nasıl yazılacağı. Bugünkü etikette herhangi bir parçası açıkta olan yüz görünürdür; değişikliği K71 ve K73'e dokunur, kullanıcının kararını ister. Çoğu görünür görüşte liste bu tanımla görüşteki yüzlerin çoğudur ("7.4").
- Kararı beklemeyen iş: T3.4k'nın kalanı (`docs/gorevler/T3.4k.md`).

## 7. Öğrenilen eleme: tanı (T3.4p; K110)

- **Süre ve eğitim.** Bugünkü sinir ağında hesabın miktarı mimariyle ve giren yüz sayısıyla sabittir: giren her yüz bütün katmanlardan geçer. Eğitim ağırlıkları değiştirir, işlem sayısını değiştirmez; kayıpta süre yoktur. Sürenin modelin öğrendiğiyle kısalması için modelin kendi kararı hesabı kesmelidir: görünmediğinden emin olduğu yüz kalan katmanlara girmez ("ayrılma"; `docs/fikirler.md` "Koşullu hesap").
- **Yöntem** (`data/scripts/exits.py`, sonuç `data/scores/p-exits/`; PyTorch, RTX 3060, 2026-11-29). `yuz-o2` eğitilmedi, ağırlıkları donuktur. Eklenen kafalar ve ilk basamaklar modelin görmediği sahnelerde (oturum 3'ün eğitim sahneleri) eğitildi. Eşik oturum 3'ün taze sahnelerinde seçildi: basamağın tek başına, her hücrede en kötü %5'lik görüşlerin görünen alanının %99,9'unu tuttuğu en büyük değer. Sınama sabit test ve puanlama sahnelerindedir.

### 7.1 Modelin içinde ayrılma

Gömmeden, 1. ve 2. katmandan sonra birer küçük kafa (64 → 64 → 1; 30 s eğitim) adayın görünme olasılığını verir. Eşiğin altındaki aday ayrılır: gizli sayılır, sonraki katmanlarda başka adaylar ona bakmaz. Liste modelin kendi ilk basamak eşiğindedir (0,348). Doğruluk ortalama / en kötü %5'tir; "katman işi" üç katmana giren adayların, ayrılma olmadan girenlere oranıdır.

| Görüşler | Aday | Görünen | Doğruluk: bugün | Ayrılmayla | 2. katmana giren | 3. katmana giren | Katman işi |
|---|---:|---:|---|---|---:|---:|---:|
| Test, sokak | 332 | 18 | %99,91 / %98,60 | %99,92 / %98,74 | %45,4 | %25,3 | %56,9 |
| Test, alçak uçuş | 456 | 218 | %99,86 / %99,08 | %99,86 / %99,08 | %99,1 | %98,5 | %99,2 |
| Test, uzaktan | 1.622 | 1.198 | %99,83 / %98,72 | %99,86 / %98,91 | %97,6 | %96,5 | %97,7 |
| Test, karışık cisimler | 422 | 118 | %99,34 / %92,74 | %99,36 / %92,80 | %82,4 | %75,7 | %82,8 |
| 6.400 blok | 2.719 | 31 | %99,74 / %97,27 | %99,80 / %98,07 | %29,5 | %12,6 | %47,4 |
| 25.600 blok | 1.186 | 26 | %99,80 / %97,50 | %99,80 / %97,52 | %57,2 | %32,2 | %63,1 |
| 200 cisimli karışık | 2.374 | 518 | %98,78 / %91,43 | %98,89 / %92,13 | %77,7 | %64,7 | %76,7 |

- **Gömmeden sonra** (aday tek başınayken) şehirlerde hiçbir aday ayrılmaz; karışık cisimlerde %10–12'si ayrılır. Ayrılma 1. katmandan sonra, aday komşularıyla karşılaştırılınca başlar.
- **Doğruluk düşmez.** Test hücrelerinde en kötü %5 0,01–0,25 puan, puanlamada 0,03–0,79 puan yükselir; taze karışık sahnelerde 0,41 puan düşer.
- **Kazanç gizlinin çok olduğu görüştedir** (sokak, büyük şehir): katman işi %47–63. Görüştekinin çoğu görünüyorsa (alçak uçuş, uzaktan) ayrılacak aday yoktur: %98–99.
- **Hedef gevşeyince** (%99,5 ve %99) iş azalır: 6.400 blokta %41,5 ve %40,0, test sokak görüşünde %50,1 ve %48,0. 200 cisimli karışıkta en kötü %5 1,05 ve 2,15 puan düşer.
- **Ölçülmeyenler.** 25.600 blokta 300 görüşün 136'sı, 6.400 blokta 289'u ölçüldü: 8.000'den çok adaylı görüşlerin dikkati PyTorch'ta karta sığmaz, en kalabalık görüşler dışarıdadır. Kafalar donuk modelin durumlarını okur; birlikte eğitilen model daha erken ayırabilir. Süre ölçülmedi: WGSL'de ayrılanların sıkıştırılması ve komşuluk sırasının yeniden kurulması gerekir.

### 7.2 Süzgeçsiz, öğrenilen ilk basamak

Sıfırdan eğitilen, dikkatsiz modeller (gömme, 0, 1 ya da 3 çift ileri besleme bloğu, puan) sahnenin her yüzünü görür; elle yazılmış süzgeç yoktur (`visibility.py`, `views_of(every_face=True)`). Girdi yüz başına 18 sayıdır. Eğitim 1.920 görüşün 5,2 milyon yüzüyle 5, 17 ve 124 s. Tablo yüzlerin tutulan payıdır; görünen alanın en az %99,99'u korunur.

| Görüşler | Elle yazılmış süzgeç | 5,6 bin parametre | 39 bin | 106 bin |
|---|---:|---:|---:|---:|
| Test, 1.600 blok | %15,4 | %49,7 | %43,6 | %46,1 |
| Test, karışık cisimler | %26,1 | %57,4 | %50,4 | %52,7 |
| Test, sokak | %8,7 | %40,4 | %35,7 | %38,7 |
| Test, uzaktan | %49,0 | %99,0 | %98,0 | %98,4 |
| 6.400 blok | %6,5 | %33,6 | %28,4 | %31,9 |
| 25.600 blok | %8,5 | %43,1 | %37,8 | %42,1 |

- **Süzgecin tuttuğunu tutar, elediğini eleyemez.** Öğrenilen basamak süzgecin tuttuğu yüzleri bırakmaz; süzgecin elediği yüzlerin şehirlerde %29–41'ini, uzaktan bakışta hemen hepsini de tutar. Sinir ağına 3–5 kat çok yüz girer.
- **Büyütmek değiştirmez.** 19 kat parametre ve 25 kat eğitim süresi payı 1.600 blokta %49,7'den %46,1'e indirir. Hedef %99'a gevşetilince 106 bin parametreli basamak 1.600 blokta %31,9, 6.400 blokta %19,0 tutar: yine süzgecin 2–3 katı.
- **Sınır.** Eşik bütün sahne türleri için tektir. Basamağa cismin açık olup olmadığı verilmez (süzgeç bilir: `face_open`). Girdi 18 sayıdır; ham köşe koordinatı denenmedi.

### 7.3 Okuma

Claude'un okumasıdır; kullanıcı kararı değildir.

- **Modelin kendi süzgeci karşılaştırmadan sonra çalışır.** Model, adayları birbirine baktırdıktan sonra gizlileri kendisi ayırabilir. Bu, bugünkü modelde olmayan, öğrenilen bir kazançtır: gizlinin çok olduğu görüşte katman işi yarıya iner.
- **Yüze tek başına bakan basamak elle yazılmış sınamayı geçemez.** Görüş alanı ve dönüklük sınaması kesindir: eledikleri hiçbir gözden görünmez. Öğrenilen basamak onu yaklaşık kurar; yanılma payı 3–5 kat çok yüzdür. Tek başına bir yüz önündekini bilemez: örtülen yüzü bu basamak eleyemez.
- **Taban.** Görüşteki her aday en az bir kez okunur ve komşularıyla en az bir kez karşılaştırılır. Ayrılmanın kazancı bu yüzden birkaç katla sınırlıdır; sorgu görüşteki yüz sayısıyla büyümeyi sürdürür. 30.000 kutunun yukarıdan bakışında (90.003 adayın 89.939'u listede) ayrılacak aday yoktur.
- **Z-buffer'lı kare** ("3."). Yalnız yüzlerin dolaşılması (0,60 ms; ağaçta 1,79 ms) z-buffer'lı karenin bütününden (0,46–0,50 ms) uzundur: görüşteki her yüze bakan bir model o yüzleri çizmekten hızlı olamaz.
- **Okumak ya da görmüş olmak** (K112, K114 ile seçildi: sorguda okur, yalnız seçtiği kısmı). Bir sahnenin görünürlüğünü söylemek için model ya sahneyi sorguda okur ya da sahneyi eğitimde görmüştür.
  - Sorguda okuyan model bugünkü modeldir: görmediği sahnede çalışır; geometri sorgudan önce ekran kartında olmalıdır; süre yüz sayısıyla büyür.
  - Eğitimde gören modele sorguda yalnız kamera gider: geometri okunmaz, süre ağın boyuna bağlıdır, elle yazılmış parça kalmaz. Her sahne için o sahnenin tet kamerası verisi ve eğitim gerekir; çok nesneli büyük sahnenin tet ağı bugün yoktur (Faz 2). Doğruluğu "8."de ölçüldü.
  - Seçtiğini okuyan model (K114, K117; "9.") sorguda okur ama ham sahnenin tamamını okumaz: iş okumaya karar verdiği veriyle büyür. Okumadığını bilemez; neyin nerede olduğunu yüklemede yazdığı nottan öğrenir. Notsuz ilk biçimde arama kördü (`arsiv/gorevler/T3.4r1-notsuz.md` "9.3").

### 7.4 Ek ölçümler (K113'ten önce)

Bugünkü modelin (18 sayı, komşuluk) ölçümleridir; yeni modeli ("9.") ölçmez. Eğitimsiz ya da saniyelik eğitimlidir (2026-11-29; `data/scripts/gate.py`, `accept.py`, `units.py`; sonuçlar `data/scores/r-gate`, `r-accept`, `r-accept-5`).

- **İlk basamağın fazlası arkası dönük yüzlerdir.** "7.2"nin basamağının süzgeçten fazla tuttuğu yüzlerin şehirlerde ~%85'i kapalı cisimlerin arkası dönük yüzleridir (bütün yüzlerin %25–36'sı): yüz, cisminin kapalı olduğunu tek başına bilemez. Basamak aynı cismin yüzlerinin öğrenilen özetini (durumların ortalaması ve en büyüğü; cismin kimliği sahnenin verisidir) görünce, üç tohumda, tuttuğu yüz şehirlerde süzgecin 2,9–3,6 katından 0,9–2,2 katına iner (iki tohumda 0,9–1,3; birinde 2,0–2,2), karışık cisimlerde 2,1–2,4 katından 1,4–1,8 katına. Eşik taze sahnelerdendir; bir tohumda testte 500 blokta en kötü %5 %98,67'dir (hedef %99,9).
- **İki yanlı ayrılma.** "7.1"in kafalarıyla aday "görünür" diye de ayrılır: hemen listelenir, durumu donar, öbür adaylar ona bakmayı sürdürür, kendisi için hesap yapılmaz. Fazla listelenen yüz doğruluğu düşürmez (K73), listeyi uzatır. Üst eşik taze sahnelerde seçilir: kafanın tek başına listelediklerinin en çok %0,5'i ya da %5'i, bütün modelin listelemeyeceği yüzlerdir. Tablo katman işidir.

| Görüşler | Yalnız gizli ("7.1") | İki yanlı, %0,5 | İki yanlı, %5 |
|---|---:|---:|---:|
| Test, sokak | %56,9 | %56,3 | %54,2 |
| Test, alçak uçuş | %99,2 | %96,0 | %86,5 |
| Test, uzaktan | %97,7 | %85,1 | %58,2 |
| Test, karışık cisimler | %82,8 | %79,5 | %72,9 |
| 25.600 blok | %63,1 | %62,8 | %61,0 |

- **%0,5'te** görünür diye ayrılma hemen yalnız 2. katmandan sonradır. Testte ve puanlamada en kötü %5 en çok 1,3 puan düşer; taze sahnelerde 1.600 blokta 2,5 puan.
- **%5'te** uzaktan bakışta liste 1.307'den 1.434'e uzar. En kötü %5 karışık cisimlerde %92,74'ten %88,36'ya, 200 cisimli karışıkta %91,43'ten %77,29'a, alçak uçuşta %99,08'den %93,81'e düşer: donmuş durumlar öbür adayların hesabını bozar. Birlikte eğitilen model ölçülmedi.
- **Önce cisim, sonra yüz.** Etiketlerden sayım: şehirlerde cisim başına 2,0–2,6 aday yüz vardır. Önce cisimlerle, sonra yalnız görünen cisimlerin yüzleriyle çalışan bir düzen en iyi durumda birim sayısını yarıya indirir (sokak 0,58; 6.400 ve 25.600 blok 0,51–0,52), uzaktan bakışta indirmez (1,14).
- **Okuma** (Claude'un). Bugünkü modelde ayrılma en çok ~2 katlık kazançtır. Çoğu görünür görüşte (uzaktan, yukarıdan) cevabın kendisi görüşteki yüzlerin çoğudur; orada belirleyici olan ağın yapısı değil, "görünür"ün tanımıdır ("6.").

## 8. Sahnesine eğitilen model: tanı (T3.4q; K111)

- **Soru.** Yalnız kameranın sayılarını alan, tek bir sahnenin kesin görünürlüğüyle eğitilen bir ağ, o sahnenin eğitimde görmediği pozlarında görünen yüzleri verir mi; kaç pozla, ne uzunlukta listeyle?
- **Model** (`data/scripts/scene.py`; PyTorch, RTX 3060, 2026-11-29). Girdi kameranın 11 sayısıdır (göz, bakış, yukarı, açı, oran), eğitim pozlarının ortalaması ve sapmasıyla ölçeklenir; her sayının 6 frekansta sinüsü ve kosinüsü eklenir. Üç gizli katman (512) ve sahnenin her yüzü için bir çıkış: 0,9–2,1 milyon parametre. Sahnenin geometrisi okunmaz: öznitelik, süzgeç, komşuluk yoktur (K110). Kayıp yüz modelininkidir.
- **Veri** (`data/scene-850/`). Tet kamerası, tek sahne, çok poz: `--export-session <dizin> 850 --cells <hücre> --scenes 1 --poses <n>`; K87'nin poz karışımı. Pozlar tohumlu karıştırılıp teste (eğitime girmez), doğrulamaya (eğitimi durdurur, eşikleri seçer) ve eğitim havuzuna bölünür.
- **Ölçü.** K73'ün doğruluğu (ortalama / en kötü %5) ve listenin boyu, test pozlarında. Eşik, doğrulama pozlarının basamağı tuttuğu en büyük değerdir; testte en kötü %5 basamağın biraz altına düşebilir. Yanında `yuz-o2` (bu sahneleri hiç görmedi) aynı test pozlarında, kendi eşikleriyle. "Aynı uzunlukta": sahne modelinin listesi `yuz-o2`'nin ilk basamak listesi kadar uzunken doğruluğu (K98'in ölçüsü).

| Sahne | Yüz | Eğitim pozu | Görünen yüz | 3. basamakta doğruluk | Liste | `yuz-o2`'nin listesi | Aynı uzunlukta doğruluk | `yuz-o2` |
|---|---:|---:|---:|---|---:|---:|---|---|
| 100 blok | 606 | 500 | 58,4 | %99,75 / %95,15 | 220,8 | 76,6 | %76,48 / %6,42 | %99,85 / %97,86 |
| 100 blok | 606 | 2.000 | 58,4 | %99,69 / %94,56 | 118,4 | 76,6 | %90,97 / %38,00 | %99,85 / %97,86 |
| 100 blok | 606 | 9.000 | 58,4 | %99,82 / %96,35 | 98,0 | 76,6 | %97,04 / %68,93 | %99,85 / %97,86 |
| 100 blok, ikinci veri | 606 | 9.000 | 60,9 | %99,78 / %95,68 | 97,6 | 79,4 | %96,47 / %62,10 | %99,88 / %98,36 |
| 100 blok, ikinci veri | 606 | 33.000 | 60,9 | %99,70 / %94,18 | 81,0 | 79,4 | %98,49 / %79,29 | %99,88 / %98,36 |
| Karışık cisimler | 1.698 | 1.000 | 116,6 | %99,61 / %92,26 | 625,5 | 295,9 | %82,39 / %0,35 | %99,28 / %90,57 |
| Karışık cisimler | 1.698 | 4.000 | 116,6 | %99,81 / %96,12 | 364,8 | 295,9 | %91,39 / %12,50 | %99,28 / %90,57 |
| 500 blok | 3.006 | 2.500 | 264,1 | %99,95 / %98,91 | 787,0 | 350,1 | %87,66 / %22,97 | %99,91 / %99,11 |

- **Öğrenir.** Yalnız kamerayla sorulan ağ, sahnesinin görmediği pozlarında üçüncü basamağın eşiğini 500 pozla bile bulur, ama uzun listeyle: 100 blokta 9.000 pozla görünenin 1,7 katı, 33.000 pozla 1,3 katı (`yuz-o2` 1,3 katı).
- **Kesinliği pozla gelir, yavaş.** Aynı uzunlukta listeyle en kötü %5: 500 pozda %6, 2.000'de %38, 9.000'de %62–69, 33.000'de %79; `yuz-o2` %98. Poz dört katına çıkınca 17–32 puan.
- **Sahne büyüdükçe zorlaşır.** 500 blokta 2.500 pozla liste görünenin 3,0 katıdır, aynı uzunlukta en kötü %5 %23'tür; 100 blokta 2.000 pozla 2,0 katı ve %38.
- **Ağın boyu sınır değil.** 100 blokta 9.000 pozla 0,26, 0,9 ve 3,9 milyon parametre üçüncü basamakta 93,5, 98,0 ve 102,2 yüzlük liste verir; 10 frekans 97,4. Sinüssüz girdi basamağı testte tutmaz (%99,58 / %91,58). Eğitim kaybı sıfıra iner, doğrulama kaybı 1.000–8.000 adımda en iyisindedir: ağ eğitim pozlarını ezberler.
- **Poz türü.** 33.000 pozla ilk basamak eşiğinde sokak %99,21 / %90,87, uzaktan %99,21 / %93,90; alçak uçuş %96,93 / %71,93, gezinti %96,86 / %62,85, rastgele %89,17 / %29,18. Hacme seyrek dağılan pozlar zayıftır.
- **Süre.** PyTorch'ta sorgu 0,2–0,7 ms'dir; çağrının sabit yüküdür. İşlem sayısı parametre sayısı kadardır (0,9–2,1 milyon çarpma) ve görüşteki yüz sayısına bağlı değildir; çıkış katmanı sahnenin yüz sayısıyla büyür (512 × yüz). WGSL'de ölçülmedi.
- **Verinin süresi.** Tet kamerası 100 blokta saniyede 150 poz verir (36.000 poz 238 s), karışık cisimlerde 55, 500 blokta 24 (4.000 poz 166 s), 1.600 blokta 5,7 (300 pozluk örnek). Eğitim 15–50 s.
- **Sınır.** Tek mimari ailesi (düz ağ), tek tohum; düzenlileştirme, başka girdi kodlaması ve 33.000'den çok poz denenmedi. 1.600 blok ve ötesi ölçülmedi.

### 8.1 Okuma

Claude'un okumasıdır; kullanıcı kararı değildir.

- **İlke olarak çalışır.** Sahnesine eğitilen model beklentinin en yalın biçimidir: kamera girer, görünen yüzler çıkar, elle yazılmış parça yoktur, sorgu görüşteki yüzlere bakmaz.
- **Bedeli veridir.** 606 yüzlü şehirde 33.000 pozla bile `yuz-o2`'nin kesinliğine varmaz; eğilim yüz binlerce poz gösterir (tahmin; ölçülmedi). Sahne büyüdükçe hem gereken poz artar hem tet kamerası yavaşlar; çok nesneli sahnenin tet ağı yoktur (Faz 2). Bugünkü veri kaynağıyla küçük sahnenin ötesine taşınamaz.
- **İki biçim.** Sahneyi sorguda okuyan model (`yuz-o2`) kesindir ve görmediği sahnede çalışır, ama sorgusu yüz sayısıyla büyür ("7.3"). Sahnesine eğitilen modelin sorgusu büyümez, ama kesinliği poz ister. İkisi de çok nesneli sahne hedefine (K108) bugün varmaz.

## 9. Yeni model: ilk sürüm (T3.4r; K110, K112–K117, K119–K121)

Kararın çerçevesidir; görevi `docs/gorevler/T3.4r.md`'dir. Modelin yapısı, notu, istekleri, puanı, kararlarının eğitimi ve aracı `okuyan-model.md`'dedir. Açık soru yoktur.

- **Karar** (K113, K114, K117). Model sahneyi yüklemede bir kez okuyup kendi notunu yazar. Sorguda kamera, not ve sahnenin sabit bilgisiyle sahne verisinin hangi kısmını okuyacağına kendisi karar verir, okuduğu veri üzerinde birkaç işlem daha yapar, gerekirse okuduğuna göre yeniden ister ve görünen yüzleri döndürür. Ham sahne verisinin tamamı sorguda modelden geçmez. Sonuç beklentiye (tet kamerasının kesin görünüşü) yakınlığıyla puanlanır; model bu puanla eğitilir. Elle yazılmış dört parçanın ("2.") hiçbiri yoktur.
- **Sahne verisi.** Ham hâliyle, sahnenin kendi dizilerinde durur: üçgenlerin köşe koordinatları ve sahnenin dizinleri (üçgenin yüzü, yüzün cismi; dizinlerin ham veri sayılması Claude'un okumasıdır). Model için yeniden sıralanmaz; arama yapısı kurulmaz ("1."). Tek özet modelin kendi yazdığı nottur. K132 ile yüklemede bir kez çalışan O(n) ön işlem (sıralama, gruplar, kutular) kabuldür: `okuyan-model-olcek.md` "3.1".
- **Okuma isteği** (Claude'un tasarımı; `okuyan-model.md` "4."). Notun her vektörü, dizide özetlediği 16 üçgenin hangilerinin okunacağını söyler; okunan yüz kalanını, dizideki komşularını ya da cisminin kalanını isteyebilir. Model cisim numarasıyla istemez (K117). Adım sayısının ve okunabilecek verinin tavanı sahnenin tamamından küçüktür.
- **Çıktı.** Model okuduğu yüzlere görünme puanı verir; okumadığı yüz listeye girmez.
- **Puan** (`okuyan-model.md` "5."). İki terim: doğruluk (kaçan görünür alan; okunmadığı için kaçan da) ve iş (okunan sahne verisinin miktarı ve yapılan hesap). İş teriminin ağırlığı ölçümle seçilir; kabul K73'ün basamaklarıdır.
- **Sahneler** (K113, K119, K122). İlk eğitimler 100 bloklu şehir (606 yüz) ve 32 cisimli karışık sahneyle (~1.700 yüz); zor görüşler oturum 4–6'dan. K122'den bu yana küçük şehir eğitimden çıkar; büyük şehirlerin (300, 500, 1.600 blok) ve 200 cisimli karışık sahnenin zor görüşleri sahne başına en çok 50 girer.
- **Ölçü.** İki tohumla: doğruluk (K73), listenin boyu, okunan pay ve iş; modelin eğitimde gördüğü ve görmediği sahnelerde ayrı ayrı; iş ağırlığı 0 olan modelle fark. Ölçümde her karar en olası olandır (K121). Bugünkü modellerle karşılaştırılmaz (K115). Cevap süresi doğruluk kadar önemlidir (K122): WGSL yazılana dek PyTorch'ta, bilgi olarak yazılır.
- **Ölçülen** (`okuyan-model-olcumleri.md` "9.5"–"9.7"). Model kendi yazdığı nottan seçmeyi öğrenir: şehirde üçgenlerin %15'ini okuyup görünür alanın %99,7'sini bulur. Karışık sahnede basamaklar tutmaz; zor görüşler ezberlenir. Görmediği büyük şehirde az okur ve okuduğunun yarısını listeler. Sıradaki adımlar `okuyan-model.md` "11."dedir (K119–K122).
- **Bilinmeyenler** (ölçülmedi). Karışık sahnede basamakları sahnenin ne kadarını okuyarak tutacağı; iki düzeyli notun (K120) eğitilip eğitilemeyeceği. Neyi okuyacağı kesikli bir karardır; puanla eğitilir (`okuyan-model.md` "6."), eğitimi yavaştır, süresi bilinmez.
