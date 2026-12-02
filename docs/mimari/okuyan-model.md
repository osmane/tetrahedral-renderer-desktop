# Seçtiğini okuyan model (T3.4r)

Tür T (T3.4r; K110, K112–K117, K119–K122, K125–K127). Yeni modelin ilk sürümünün yapısı, sahne notu, istekleri, puanı, kararlarının eğitimi ve eğitim aracı. Beklenti ve kararın çerçevesi `model-beklentisi.md` "1.", "9."dadır; görev `docs/gorevler/T3.4r.md`'dir. Yapı Claude'un tasarımıdır (K113, K114, K117). Belge bugünkü, notlu biçimi anlatır; notsuz ilk biçimin ölçümleri `arsiv/gorevler/T3.4r1-notsuz.md`'dedir ("9.1"–"9.3"). Ölçümle değişen parça burada güncellenir.

## 1. Bir sorgunun akışı

**Yüklemede, sahne başına bir kez** (K117). Model sahnenin üçgen dizisini baştan sona okur ve notunu yazar ("3."). Not yalnız sahneye bağlıdır; kamerayı görmez.

**Sorguda.** Girdi kameranın 11 sayısı (göz, bakış, yukarı, açı, oran), sahnenin sabit bilgisi ("3.") ve nottur. Sorgu turlarla ilerler:

1. **Geçiş.** Gövdenin katmanları kamera vektörü, notun vektörleri ve o ana dek okunan yüzler üzerinde koşar. İlk geçişte okunmuş yüz yoktur: model kamera ve notla çalışır.
2. **Bitirme.** İlk okumadan sonra model her geçişin ardından bitirip bitirmediğine karar verir.
3. **İstekler.** Notun vektörleri ve okunan yüzler isteklerini verir ("4.").
4. **Okuma.** İstenen ve henüz okunmamış üçgenler sahnenin dizisinden okunur, yüzlerinin vektörüne katılır.

- En çok 4 okuma, 5 geçiş vardır (`--steps`). Yeni bir şey okumayan görüş biter.
- Son geçişten sonra okunan her yüz bir görünme puanı alır. Hiçbir üçgeni okunmamış yüz listeye girmez.
- Ham sahne verisinin tamamı sorguda modelden geçmez: kayıt katmanlarına yalnız okunan üçgenler verilir ("8.").
- Notun tamamı her geçişte modelden geçer: 16 üçgene bir vektör ("10.").

## 2. Katman yapısı

| Sıra | Parça | Girdi | Boy |
|---|---|---|---|
| 1 | Sayı kodlayıcı | Ham sayı | Sayı başına sayının kendisi, 8–13 sinüs ve kosinüs; frekanslar öğrenilir |
| 2 | Kamera kodlayıcı | Kameranın 11 sayısı, kutunun 24 sayısı, 3 sayım | 2 katman, 128 |
| 3 | Not yazıcı | Dizinin sırasıyla 16 üçgen, her birinin ham sayıları | Üçgen başına 2 katman (128, çıkış 32); 16'sı yan yana 2 katman (256, çıkış 128) |
| 4 | Kayıt kodlayıcı | Üçgenin 9 koordinatı, dizideki yeri, 3 sıra numarası | 2 katman, 128 |
| 5 | Gövde | Kamera, notun vektörleri, okunan yüzler | 2 dikkat katmanı, 128, 4 baş, ileri besleme 256; dikkatin biçimi aşağıda |
| 6 | Notun istek kafası | Notun vektörü | 16 sayı: kendi 16 üçgeninin her biri için "okunsun mu" |
| 7 | Yüzün istek kafası | Okunan yüz | 7 seçenek |
| 8 | Bitirme ve değer kafaları | Kamera vektörü | Birer sayı |
| 9 | Puan kafası | Okunan yüz | Bir sayı |

- **Ağırlıklar turlar arasında ortaktır.** Aynı iki katman her geçişte koşar; vektörler geçişten geçişe taşınır. Kamera vektörüne geçişin numarasını söyleyen öğrenilen bir vektör eklenir.
- **Dikkat.** Bugünkü model (`buyuk-w003-s1`) tam dikkatlidir: kamera, notun vektörleri ve okunan yüzler birbirinin hepsine bakar; komşuluk yoktur (K113). Özet biçimi (T3.4s; `okuyan-model-olcek.md` "2."; `--attention summary --summaries 64 --camera`) satırları birbirine doğrudan baktırmaz: katman başına 64 özet satırlara ve birbirine, her satır özetlere ve kamera satırına bakar; iş satırla doğrusaldır. İlk uzun eğitimi okumada geride kaldı ("9.12").
- **Kafalar** birer normdan ve iki katmandan (128) oluşur. Değer kafası görüşün puanını öngörür; yalnız eğitimde koşar, hiçbir kararı beslemez.
- **Sayıların yazılışı.** Göz, kutu ve köşe koordinatları aynı tek sayıya bölünür (eğitim sahnelerinin koordinat sapması; bugünkü veride 0,0977). Sayımlar ikinin kuvveti olarak girer. Sinüssüz girdi T3.4q'da basamağı tutmamıştı; burada frekanslar da öğrenilir.
- **Boy.** ~0,71 milyon parametre (özet biçiminde ~1,12 milyon); ~0,21 milyonu yazıcıdır. Genişlik 128'dir: izdüşümü ağ ham koordinattan kendisi öğrenir.

## 3. Sahne verisi, not ve kayıt

- **Sahne ham hâliyle durur.** Üçgenlerin köşe koordinatları (`triangles`), üçgenin yüzü (`face_triangles`) ve yüzün cismi (`face_object`), sahnenin kendi sırasıyla. Yeniden sıralanmaz; arama yapısı kurulmaz; normal, alan, merkez, açıklık ve izdüşüm verilmez. Tek özet modelin kendi yazdığı nottur.
- **Sahnenin sabit bilgisi** (K117; kullanıcının önerisi). Kutusunun 8 köşesi (koordinatların en küçüğünden ve en büyüğünden) ve üçgen, yüz, cisim sayıları. Kameranın sayılarıyla birlikte kamera kodlayıcıya girer; boyu sahneyle büyümez. Nokta sayısı verilmez: sahnenin dizilerinde yoktur.
- **Not** (K117). Üçgen dizisi kendi sırasıyla 16'şar üçgenlik koşulara bölünür (`--run`); yazıcı her koşudan bir vektör (128) yazar. 100 bloklu şehirde 76, karışık sahnede 167–325 vektördür. Koşunun sınırı dizideki yerdir: sahne sıralanmaz, cisim ya da uzay gözetilmez.
- **Notu model yazar.** Vektörün ne taşıdığı elle seçilmez (kutu, merkez, yön yok). Yazıcının ayrı bir hedefi yoktur; yalnız sorgunun eğitimiyle eğitilir ("6.").
- **Üçgenin ham sayıları** 9 koordinat, dizideki yeri (dizinin uzunluğuna oranı: isteklerin kullandığı birim) ve 3 sıra numarasıdır (üçgen, yüz, cisim).
- **Kayıt bir yüzdür.** Yüzün vektörü, okunan üçgenlerinin kayıt kodlayıcıdan çıkan vektörlerinin toplamıdır; sonradan okunan üçgeni eklenir. Çıktının birimi de yüzdür (K71).
- **Neden yüz.** İlk biçimde kayıt üçgendi. Karışık sahnede (2.659–5.189 üçgen, 1.467–1.849 yüz) bir görüşün eğitimi 70 ms, bütün verinin bir turu ~50 dakikaydı; yüz birimiyle görüş 16 ms'dir (`arsiv/gorevler/T3.4r1-notsuz.md` "9.1"). Dikkatin işi kayıt sayısının karesiyle büyür.

## 4. İstekler

- **Notun isteği.** Notun her vektörü, kendi koşusunun henüz okunmamış her üçgeni için ayrı ayrı karar verir: okunsun ya da okunmasın. Model okuyacağını nota ve kameraya bakarak, üçgenin kendisini okumadan seçer. Her turda yeniden isteyebilir.
- **Okunan yüzün isteği.** Yedi seçenekten biri: hiçbir şey; yüzünün kalan üçgenleri; dizide yüzden sonraki 2 ya da 8 üçgen; önceki 2 ya da 8 üçgen; cisminin kalanı. "Yüzün kalanı" ve "cismin kalanı" sahnenin kendi dizinleriyle bulunur.
- **Cisim numarasıyla istek yoktur** (K117): model bir cisme sıra numarasıyla uzanmaz.
- **Tavan.** Bir görüş sahnenin üçgenlerinin en çok `--cap` payını okur (ilk değer 0,75). Görünen üçgenlerin payı şehirde en çok %49, karışık sahnede %35'tir; tavan ölçümle indirilir.
- **Tavanı aşan istek modelin kendi sırasıyla kesilir:** önce okunan yüzlerin istedikleri, sonra notun istekleri en olasıdan başlayarak okunur. Dizinin sırasıyla kesilince iş ağırlığı 0 olan model her şeyi ister, dizinin son çeyreği hiç okunmazdı ("9.4").
- **Karar biçimi** (K121). Eğitimde kararlar olasılığından çekilir; ölçümde ve kabulde her karar en olası olandır. Araç raporu ve puanlamayı en olası kararla yazar; `--drawn` çekilen kararla. "9.4" ve "9.5"in sayıları çekilen karar varsayılanken alındı.
- **Aynı kamera, aynı cevap.** Çekimin rastgele sayısı görüşün anahtarından, turdan, kararın türünden ve sahnedeki yerinden (üçgenin ya da yüzün sıra numarası) türetilir: 32 bitlik bir karma, WGSL'de aynı adımlarla yazılabilir. Ölçümde anahtar tohumdan ve kameranın sayılarından gelir; cevap yığındaki öbür görüşlere ve sıraya bağlı değildir. Eğitimde anahtar her gösterimde yenidir.

## 5. Puan

Bir görüşün puanı iki terimdir (K113); büyük olan iyidir.

- **Doğruluk.** Yüz modelinin kaybıdır (`loss_weights`: görünen yüz 2 + 100 × ekrandaki payı, gizli yüz 1), sahnenin bütün yüzleri üzerinden, bütün yüzlerin ağırlığına bölünür. Okunmayan görünür yüz, puanı 0,01 verilmiş gibi sayılır (`--miss`); okunan görünür yüzün cezası bunu aşamaz. Okunmayan gizli yüz ceza getirmez; okunan gizli yüz, puanı ne kadar yüksekse o kadar ceza getirir.
- **İş.** Okunan üçgenlerin sahneye oranı, artı 0,5 (`--compute`) çarpı katmanlardan geçiş payı: okunan üçgenlerin ve notun vektörlerinin geçişleri (üçgen sayısı × 4 geçişe oranla). Terimin ağırlığı `--work`'tür.
- **Notun payı** kararlara bağlı değildir: geçiş başına üçgen sayısının 1/16'sı kadar vektör. Hiçbir isteğe yazılmaz; yalnız bitirme kararı onu görür.
- **Puan** = −doğruluk kaybı − `--work` × iş. Ağırlığı 0 olan model karşılaştırmadır; seçilen ağırlık, basamakları taze sahnelerde tutan en büyüğüdür.
- **Ağırlık yükselir.** `--work-rise n` ile ağırlık eğitimin ilk n turunda 0'dan `--work`'e çıkar; `--load` ile ağırlığı 0 olan modelden devam edilebilir. Notsuz biçimde baştan 1 olan ağırlık okumayı erken kesmişti (`arsiv/gorevler/T3.4r1-notsuz.md` "9.2"); notlu biçimde ikinci turdan gelen 0,3 kesmedi ("9.4").
- **Görünen ağırlık** (`--visible-norm`, K131; "9.15", "9.16"). Görünen yüzün kaybı görüşün görünen yüzlerinin ağırlığına, gizli yüzünki sahnenin bütün ağırlığına bölünür: kaçan görünür alan küçük ve büyük sahnede aynı tartılır (K73 gibi). Doğruluk terimi ~10 kat büyür; iş ağırlığı 0,3, kararların ve değerin kaybı 0,1 ve 0,005 ile tartılır. Bugünkü varsayılan değildir.
- **Kabul değişmez:** K73'ün basamakları, eşikler taze sahnelerde K79'un yoluyla.

## 6. Kararların eğitimi

- **Türevle eğitilen.** Kodlayıcılar, gövde ve puan kafası, okunan yüzlerin kaybıyla.
- **Puanla eğitilen.** Notun istekleri, yüzün isteği ve bitirme kesikli kararlardır; türev onlardan geçmez. Model dener, sonuç puanlanır, puanı artıran seçimin olasılığı artar.
- **Yüzün isteğinin payı.** Okunan yüzün isteği, getirdiği üçgenlerin görüşün puanına kattığıyla ödüllenir: bulunan görünür yüz artı, boşuna okunan gizli yüz ve yapılan iş eksi. Aynı turda aynı üçgeni isteyenler payı bölüşür. İstememenin payı sıfırdır.
- **Notun isteği: okumanın getirisi.** Her üçgen için "okunsaydı puana ne katardı" hesaplanır. Okunan üçgende bu, gözlenen paydır. Okunmayan üçgende puandaki karşılığıdır: yüzü görünürse kazanılacak pay eksi iş, yüzü gizliyse yalnız harcanacak iş. Getiri artıysa isteğin olasılığı artar, eksiyse azalır; adımın boyu getirinin boyudur.
- **Neden bu kural.** İlk denemede notun isteği de yalnız verdiği kararın olasılığıyla eğitiliyordu. İş ağırlığı 0 iken her üçgenin olasılığı 1'e gitti ve orada kaldı: görünen ile gizli ayrışmadı, iş ağırlığı gelince okuma azalmadı ("9.4"). Yeni kural emin ve yanlış isteği de geri çeker; okunmayan üçgen de eğitime girer.
- **Yazıcı** sorgunun içinden eğitilir: notun isteklerinin kuralıyla ve puan kafasının kaybıyla (okunan yüzler nota bakar).
- **Payın görmediği.** Bir yüzü okumanın başka yüzlerin puanına etkisi (örteni okumak) paya girmez; o etki puan kafasının kaybından gelir. Bütün puanı her karara dağıtan biçim denenmedi.
- **Bitirme: sürdürmenin getirisi.** Sürdüren görüşte "o kararda bitirseydi" puanı hesaplanır: okunan yüzler o andaki hâlleriyle puanlanır, sonraki okumalar ve geçişler sayılmaz. Görüşün puanı bundan büyükse sürdürmenin olasılığı artar, küçükse azalır; adımın boyu farkın boyudur. Bitiren görüşün karşılaştıracağı puan yoktur, kararı itmez.
- **Sürdürülen pay.** Eğitimde her bitirme kararında görüşlerin dörtte biri (`--explore 0.25`) karara bakılmadan sürdürülür: sonraki turların istekleri ve puanları eğitilmeye devam eder, sürdürmenin getirisi ölçülür. Ölçümde zorlama yoktur.
- **Neden bu kural.** İlk biçimde bitirme yalnız verdiği kararın olasılığıyla, öngörülen puana göre eğitiliyordu. Sonraki turlar henüz bir şey getirmezken iş ağırlığı geldi; model hep bitirdi ve sürdürmeyi bir daha denemedi ("9.5").
- **Keşif.** Kararların entropisi küçük bir ağırlıkla (0,01) ödüle eklenir.
- **Örnekleme üzerinden türev** (görevdeki karşılaştırma yolu) yazılmadı.

## 7. Araç

`tools/train/reader.py` (PyTorch 2.0.1; yeni paket yok).

```
python -I -X utf8 -u -B tools/train/reader.py <çıktı dizini> --train <dizin>[,<dizin>…] --fresh <dizin>[,…] --test <dizin>
    [--cells city100,clutter] [--epochs n] [--seed n] [--work w] [--work-rise n] [--cap pay] [--steps n]
    [--run 16] [--near 2,8] [--views n] [--explore 0.25] [--memory pay] [--load <model.pt>] [--drawn]
    [--hard <pool.tsv> --hard-share 0.6] [--train-cells <hücre>,…] [--fine 4] [--see 2] [--init <model.pt>]
    [--attention full|summary|linear] [--summaries 64] [--camera]
python -I -X utf8 -u -B tools/train/reader.py <çıktı dizini> --load <model.pt> --score <dizin>[,…] [--pool n]
    [--pool-scene n --pool-kinds flight,far] [--threshold t]
```

- **Veri.** Oturumların dizileri (`oturumlu-egitim.md`): `--train` ve `--fresh` oturumların `train` ve `fresh` dizinleri, `--test` sabit test. Yalnız `--cells`'in hücreleri okunur; `--train-cells` turda olağan görüşleri gösterilen hücrelerdir (verilmezse `--cells`), öbür hücreler yalnız havuzda, tazede ve testte yer alır. Üç oturumda `city100` 18 eğitim, 6 taze sahne; `clutter` 72 eğitim, 24 taze sahne; 300, 500 ve 1.600 bloklu şehirler 18 eğitim, 6 taze sahne; sahne başına 600 görüş. 200 cisimli karışık sahnenin (`clutter200`) eğitim ve taze sahneleri oturum 7'dedir (9 ve 3; K122), testi sabit puanlama kümesinin iki sahnesidir (`data/fixed/score`).
- **Tur.** `--views n` her hücreden turda n görüş gösterir (0: hepsi). Yığın 16 görüştür; dikkatin çiftleri bütçeyi (`--pairs`, 32 milyon) aşarsa parçalara bölünür, gradyanlar toplanır. `--load` bir modelden devam eder; `--epochs 0` ile yalnız raporlar. `--memory pay` koşunun kartın belleğinden tutabileceği payı sınırlar (kart başka işle paylaşılırken).
- **Çıktı.** `model.pt` (yapı ve ağırlıklar, her turda), `report.json`, `thresholds.txt`. Günlükte tur ve hücre başına kayıp, puan, okunan görünür alan, okunan üçgen payı, geçiş payı, tur sayısı ve süre.
- **Rapor.** Eğitim (örnek), taze ve test görüşlerinde okunan pay ve iş; taze sahnelerde seçilen eşiklerle basamaklar ve listenin boyu; tanı olarak her hücre tek başına, eşiği kendi taze sahnelerinde; puan kafası ayrıca, okunan yüzlerde: sabit eşiklerde (0,5, 0,1, 0,01) okunan görünür alanın listede kalan payı ve liste. Kararlar en olasıdır (K121); test görüşleri çekilen kararla da yazılır (bilgi). Zor havuz verilince havuzun görüşleri de (`hard`, örnek) yazılır. Bugünkü modellerle karşılaştırma yoktur (K115).
- **Puanlama** (`--score`, K119). `--load`'un modeli dizinlerin bütün görüşlerini cevaplar; `scored.tsv` görüş başına dizini, dizindeki görüş numarasını, sahneyi, hücreyi, bakış türünü, okunan alanı, okunan üçgen payını, tur sayısını ve puanı yazar. Dizinler tek tek yüklenir. Zorluk görüşün kaçırdığı görünür alandır: `--threshold t` verilince K73'ün o eşikteki doğru alanıyla (sütun `correct`), verilmezse okunan alanla (1 − okunan alan). `--pool n` en zor n görüşü `pool.tsv`'ye yazar; eşitlerde önce gelen. `--pool-scene n` sahne başına en çok n görüş alır: önce `--pool-kinds`'ın her bakış türünden en zor n / (tür sayısı + 1) görüş, sonra sahnenin öbür en zor görüşleri (K122).
- **Zor havuz** (`--hard`, K119). Eğitimin her turu hücre başına `--views` görüş ve onların yanında turun `--hard-share` payı kadar havuz görüşü gösterir. Havuzun hücreleri görüş sayılarıyla orantılı pay alır (yuvarlamada en büyük kalanlar); turda bir görüş, havuz yetiyorsa, en çok bir kez gösterilir. Günlük havuzun boyunu, turdaki payını ve bir görüşün tur başına gösterimini yazar; tur satırları havuzu `hard:<hücre>` diye ayrı verir. Havuzsuz tur eski aracın çekimlerini aynen verir.
- **Not** her yığında yeniden yazılır (eğitimde yazıcının ağırlıkları değişir); yalnız sahneye bağlıdır, ölçümde sahne başına bir kez yazılmasıyla aynı sonucu verir. Sorgu önceden yazılmış notu da alır (`episode(..., notes=)`; süre ölçümünde).
- **Büyük sahne** (K122). Dolgusuz bir parçada (tek görüş; büyük sahnenin parçaları tektir) dikkat maskesiz koşar: PyTorch çiftlerin ağırlıklarını tutmayan çekirdeğini seçebilir, sonuç aynı, bellek az ("9.7"). Bir parça kartı taşırırsa değerlendirme parçayı yarıya bölüp yeniden alır, eğitim yığını baştan yarım parçalarla alır ve günlüğe yazar; cevap yığındaki öbür görüşlere bağlı olmadığı için sonuç değişmez.
- **Dikkatin biçimi** (`--attention`, T3.4s). `full` her satır her satıra; `summary` katman başına `--summaries` özet, `--camera` ile satırlar kamera satırına da bakar; `linear` doğrusal dikkat (ön koşuda elendi; pencere almaz). `--init` biçimler arasında gövdenin aynı adlı parçalarını (satırların dikkati, normlar, ileri besleme) alır, özetler yeni başlar. Parça bütçesi (`--pairs`) yeni biçimlerde satır başına 1.024 çift sayar.
- **Görme katmanları** (`--see n`, T3.4r3; "11.2"). Okuma bitince kamera vektörü ve okunan yüzler üzerinde n dikkat katmanı; puan kafası onların çıktısından okur, "burada bitirseydi" puanı da. İş terimi okunan her üçgene n / gövdenin katman sayısı kadar geçiş ekler. `--see 0` bugünkü modeldir.
- **İki düzeyli not** (`--fine k`, T3.4r4; "11.3"). `--run` o zaman kaba vektörün ince vektör sayısıdır. `--init` bir modelin aynı adlı ve boylu parçalarıyla başlatır; yazıcının koşu katmanı (`note`) ve istekler (`ask`) yeni başlar. `--fine 0` tek düzeydir; tek düzeyli modelin cevapları ve çekimleri değişmez.
- **Cevap süresi** (git dışındaki `data/scripts/reader_time.py <depo kökü> <model.pt> <dizinler> <hücreler> [görüş]`). Hücre başına: sahnenin notunun yazılması ve notu yazılmış tek görüşün sorgusu, kartta iki eşzamanlama arasında; en olası karar. PyTorch'un süresidir, bilgidir.
- **Çok düzeyli model** (`--levels`, T3.4t2; `tools/train/levels.py`, `okuyan-model-olcek.md` "3."): `--cap-rows` (bir görüşün okuyacağı en çok üçgen, 16.384), `--work-floor` (iş teriminin bölündüğü görünen üçgenin alt sınırı, 128), `--extra` (düzeylerin ötesindeki tur, 2), `--no-deep` (derin not yok). Veri dizinlerinde okuma sırası (`--reading-order`) gerekir. Yükleme, rapor, puanlama ve dışa yazım modelin yapısına göre ayrılır; bu belgedeki modeller eskisi gibi yüklenir.
- **İlk biçimin modelleri** (`w0-s1`, `w03-s1`) bu araçla yüklenmez; aracın o hâli git geçmişindedir (06d28d0).

## 8. Sınama

Eğitilmemiş modelle, iki hücrenin 12'şer görüşünde, çekilen ve en olası kararlarla (2026-11-30; git dışındaki `data/scripts/reader_check.py <depo kökü> [--fine k] [--attention biçim --summaries m --camera] [--cpu] [--mechanism]`; tek düzeyde 84 denetim, özet biçiminde 87; iki düzeyde mekanizmanın 68'i ve iki düzeyin 12'si; görme katmanlarıyla mekanizmanın 68'i ve katmanların 4'ü; CPU'da da):

- Hiçbir görüş tavanını aşmaz; yalnız kendi sahnesinin üçgenleri okunur. Tavanı aşan istekten, notun istediklerinin en olasıları okunur.
- Kayıt katmanlarına verilen üçgen sayısı, görüşlerin okuduğu üçgen sayısıdır.
- Bir sahnenin notu tek başına ve başka sahnelerin yanında aynıdır; not yalnız sahnenin okunmamış üçgenlerini ister.
- Bir yüz ancak bir üçgeni okunmuşsa puan alır.
- Okunan üçgenlerin değeri isteklere eksiksiz dağıtılır (en büyük fark 6·10⁻⁸).
- Görüşün puanı, hiçbir şey okunmamış puanla okunanların değerinin toplamından notun geçiş payı çıkınca kalandır.
- Notun isteği, okumanın getirisi artı olan her üçgende yukarı, eksi olan her üçgende aşağı itilir; okunmuş üçgene dokunulmaz.
- Bütün gradyanlar sonludur; yazıcı sorgunun içinden gradyan alır.
- Çekimin sayıları [0, 1) aralığında düzgündür; başka anahtar ya da tur başka sayı verir. Görüşün anahtarı kamerasınındır.
- Çekilen kararla da en olası kararla da bir görüşün cevabı yığındaki öbür görüşlere ve sıraya bağlı değildir; başka tohum başka karar çeker.
- Bütün görüşler sürdürülünce hiçbir bitirme kararı görüşü bitirmez; tur sayısı artar.
- "İlk kararda bitirseydi" puanı, aynı anahtarla orada gerçekten biten görüşün puanıdır (fark 0).
- Bitirme, sürdürmenin puanı artırdığı görüşte aşağı, azalttığı görüşte yukarı itilir; biten görüş kararı itmez.
- Rapor en olası kararı alır, `--drawn` ile çekileni (görüşlerin anahtarıyla).
- Puanlama bir dizinin iki hücresinin her görüşünü bir kez yazar; satırın kamerası, sahnesi, türü ve okunan alanı görüşünkidir.
- Havuz okunan alanı en küçük görüşlerdir; dosyadan okunan havuz yalnız o görüşleri, kameralarıyla ve yalnız onların sahnelerini tutar.
- Turda havuzun payı ve hücrelerinin orantısı istenendir; havuz yettikçe hiçbir görüş iki kez gösterilmez, yetmezse görüşler eşit sayıda (ya da bir fazla) tekrar eder; havuzsuz tur eski aracın çekimlerini verir.
- Tek başına sorgulanan görüş (dolgusuz, maskesiz), notu önceden yazılmış da olsa sorgunun yazdığı notla da, öbür görüşlerin yanındaki cevabını verir.
- Görme katmanlarıyla: iş teriminin geçişleri okunan her üçgene katmanların payını ekler; puanların kaybı katmanları eğitir, gradyanlar sonludur.
- İki düzeyde: notun kaba ve ince vektörleri sahnenin kendisinden yazılır (başka sahnenin yanında aynı); yalnız açılan grupların ince vektörleri istek verir; kaba vektör bir kez ve görüş sürerken açılır; notun geçişleri ince vektörleri açıldıkları turdan sonra sayar; açılış, açtığının getirisi artı olan yerde yukarı, eksi olan yerde aşağı itilir; ince yazıcı ve açılış eğitilir.
- Dikkatin biçiminde (T3.4s): geçişin işinde satırların karesiyle büyüyen terim yoktur (ikinci fark 0; tam dikkatte var), biçimin kendi parçaları eğitilir, dolgu yanındaki satırın çıkışını değiştirmez (fark 5·10⁻⁷). Denetimler PyTorch'un düz dikkat çekirdeğiyle koşar: hızlı çekirdekler (flash, bellekte verimli) iki çağrıda toplamları başka sırayla alabilir, eşitliğe yakın kararlar ayrılır (her biçimde; tavan kıyısında eğitilmemiş modelle görüldü).
- Eşikle puanlamada satırın doğru alanı K73'ünkidir; zorluk ondan kaçan alandır. Sahne başına havuz en çok n görüştür, istenen türlerin en zorlarını payınca tutar, payın ötesinde sahnenin öbür en zor görüşlerini; satırların sırası korunur.

## 9. Ölçümler

Ölçümler `okuyan-model-olcumleri.md`'dedir, aynı numaralarla; bu belgede "9.x"e verilen atıf o belgenindir. Notsuz ilk biçimin ölçümleri ("9.1"–"9.3") `arsiv/gorevler/T3.4r1-notsuz.md`'de; notlu biçimin ön koşuları "9.4"te, uzun eğitimi "9.5"te, zor görüşlerle eğitimi "9.6"da, büyük sahnelerdeki ölçümü ve cevap süresi "9.7"de, büyük sahnelerle eğitimi "9.8"de, iş ağırlığı 0,1 "9.9"da, 0,03 "9.10"da, cevap süresi ve sorgunun işi "9.11"de, dikkatin biçimi "9.12"de, boyu taşıyan girdilerin tanısı "9.13"te, özet biçiminin tanısı "9.14"te, 256 özet ve sürdürmenin getirisi "9.15"te, görünen ağırlıklı puanla eğitim "9.16"dadır (`okuyan-model-olcumleri-2.md`).

## 10. Açık noktalar

- **Sorgu notun tamamına bakar.** Not tek düzeydir; gövdeden geçen vektör sayısı sahneyle büyür (üçgenlerin 1/16'sı). Büyük sahnede notun da seçilerek okunması gerekir. İki düzeyli not yazıldı, eğitilmedi (K120; "11.3"); çok düzeyli not T3.4t'dir (`okuyan-model-olcek.md` "3.").
- **Koşu dizinin sırasıdır.** Notun bir vektörü dizide yan yana duran 16 üçgeni özetler. Üst düzeyler ancak dizinin sırası uzayda da yakınlık taşıyorsa bilgi verir; sırası rastgele bir sahnede üst düzey bulanık kalır (ölçülmedi).
- **Yükleme.** Not yazımı sahne boyunda bir geçiştir (üçgen başına iki küçük katman, koşu başına iki katman); PyTorch'ta sahne başına 1–2 ms ("9.7"). Hareketli sahnede değişen koşunun notu yeniden yazılır.
- **Tam dikkat karesel büyür** (özet biçimi satırla doğrusal; ilk uzun eğitimi okumada geride kaldı, "9.12"). 1.600 bloklu şehrin uzak bakışında model ~8.800 yüz okur: maskeli eğitim adımı kartı taşırır, maskesiz adım 0,4 GB'de kalır ama 1,7 s sürer ("9.7"). Sorgunun işinin 1.600 blokta %85'i, `clutter200`'de %91'i okunan yüzler arasındaki bütün çiftlerin dikkatidir; `yuz-o2`'nin WGSL hızıyla 1.600 blokta ortanca ~19–27 ms, uzak bakışta 100 ms'yi aşar (`yuz-o2` orada 1,35 ms; "9.11"). Büyük sahnede bu parça değişmek zorundadır: T3.4s (`okuyan-model-olcek.md` "2."; özet biçiminde sorgunun işi 1.600 blokta ortanca 2,4 milyar işlem, "9.12").
- **Seçim boyla taşınmaz.** Eğitilmediği boyda (4.000 ve 6.400 blok) model alçak uçuşta tavana dek okur: görünenin ~9 katı yüz, sorgu 198 ve 443 ms (`okuyan-model-cikarim.md` "6."). Nedeni ölçülmedi; girdinin sahnenin boyunu taşıyan sayıları (sayımlar, dizideki yer, sıra numaraları) ve notun boyla çoğalan vektörleri adaydır (Claude'un okuması). Tanısı T3.4u1, büyük sahneye benzeyen küçük sahnelerle eğitim T3.4u'dur (`okuyan-model-olcek.md` "4.", "6.").
- **Süre.** PyTorch'un süresi yalnız bilgidir; sorgu süresi WGSL'de ölçülür (T3.4r2).

## 11. Sıradaki adımlar

### 11.1 Zor görüşlerle eğitim (K119, K121; yapıldı)

Sonucu "9.6"dadır: bitirme kuralı tur sayısının çöküşünü önledi; zor havuz ezberlendi, karışık sahnenin görmediği sahnelerdeki en kötü %5'i değişmedi; basamaklar tutmadı. Açık kalan yerler: iş ağırlığı (0,3 karışık sahnede fazla olabilir), koşunun boyu (koşu 8 ön koşuda şehirde yardım etti; "9.4"), "11.2" ve "11.3". İş ağırlığı 0 olan karşılaştırma modeli ve ikinci tohum basamaklar tutunca yapılır.

### 11.2 Görme için ayrı katmanlar (K120; T3.4r3; yazıldı, eğitilmedi)

**Uygulama** (2026-11-30; Claude, K122'nin izniyle; `--see 2`). Katmanlar gövdeninkilerle aynı boydadır (128, 4 baş, ileri besleme 256) ve kendi ağırlıkları vardır; girdileri son geçişten sonraki kamera vektörü ve okunan yüzlerin vektörleridir, not girmez. Bitirme kararının karşılaştırdığı "burada bitirseydi" puanı da onlardan geçer. "9.9"un ölçtüğü sınır budur: eşik 0,1'de okunan görünür alanın en kötü %5'te %61–69'u listededir. İki düzeyli notla birlikte sınanmadı (CPU'nun belleği).

- **Ne.** Okuma bittikten sonra yalnız kamera vektörü ve okunan yüzler üzerinde koşan ek dikkat katmanları; puan kafası onların çıktısından okur. Gövdenin iki ortak katmanı seçmeye kalır.
- **Neden.** Okunan yüzler gövdeden bir kez geçer ("9.5"). Karışık sahnede okunan görünür alanın %99'u için 117 görünen yüze 465 yüzlük liste gerekir; notsuz biçimin çok turlu okumasında aynı pay 248 yüzle tutuluyordu (`arsiv/gorevler/T3.4r1-notsuz.md` "9.3").
- **Bedel.** Dikkat okunan yüz sayısının karesiyle büyür ve iş teriminin hesabına girer (K113).
- **Ölçü.** Okunan yüzlerde listede kalan pay ve listenin boyu ("9.5"in tablosu); basamaklar. Katman sayısı ölçümle seçilir (başlangıç 2).
- **Sıra.** "11.1"in sonucundan sonra. Yeni bitirme kuralıyla turlar artarsa okunan yüzler gövdeden zaten birkaç kez geçer; kazanç o modele göre ölçülür.

### 11.3 İki düzeyli not (K120; T3.4r4; yazıldı, eğitilmedi)

**Uygulama** (2026-11-30; Claude, K122'nin izniyle; `--fine 4`). İnce vektör dizinin 4 üçgenlik koşusundandır, kaba vektör 16 ince vektörden (64 üçgen): üçgen kısa vektörünü verir, ince vektör onlardan, kaba vektör ince vektörlerin kısa vektörlerinden yazılır. Her turda açılmamış her kaba vektör "aç"ı çeker (en olası ya da çekilen); açılan grubun ince vektörleri aynı turda, kaba vektörleri yanlarına eklenerek istek verir ve sonraki geçişlerden başlayarak gövdeye girer. Açılmamış grubun üçgenini not isteyemez; okunan yüzün istekleri ulaşabilir. "Aç"ın getirisi: grubun o tura dek okunmamış üçgenlerinden okunmaya değenlerin payı ("6."nın getirisi, artı olanlar), eksi ince vektörlerinin bundan sonraki geçişlerinin işi. Notun geçişleri iş terimine kaba vektör başına her geçiş, ince vektör başına açıldığı turdan sonraki her geçiş olarak girer. Eğitilmemiş model grupların yarısını açar ("aç"ın ilk eğilimi 0).

- **Ne.** Not iki düzeyde yazılır. İnce düzey: dizinin sırasıyla küçük koşular (başlangıç 4 üçgen), her birinden bir vektör. Kaba düzey: yan yana ince vektörlerin koşularından (başlangıç 16) birer vektör. Sorgu kaba düzeyin tamamını okur; kaba vektör "aç" derse altındaki ince vektörler gövdeye girer, üçgen isteğini ince vektör verir.
- **Neden.** Seçim keskinleşir: 16 üçgenlik özet karışık sahnede kabadır ("9.5": isteğin olasılığı görünende 0,69, gizlide 0,25), koşu 8 ön koşuda şehirde yardım etti ("9.4"). Sorgunun işi açılan kısımla büyür: bugün gövdeden üçgenlerin 1/16'sı kadar vektör geçer, iki düzeyde 1/64'ü ve açılanlar.
- **"Aç" kararı** kesiklidir; notun isteği gibi getirisiyle eğitilir. İş terimine açılan vektörlerin geçişleri girer.
- **Elle yazılmış parça yoktur.** İki düzeyi de model yazar; koşuların sınırı dizinin sırasıdır, sahne sıralanmaz (K114, K117). Çok düzeyli biçimde dizi yüklemede sıralanır (K132; `okuyan-model-olcek.md` "3.1").
- **Açık noktalar.** Dizinin sırası uzayda yakınlık taşımıyorsa kaba düzey bulanık kalır ("10."); büyük sahnede düzey sayısı ikiyi aşar.
- **Sıra.** "11.2"den sonra; büyük iştir: yazıcı, sorgunun dizisi, kararın eğitimi ve denetimler değişir. Kullanıcının kabulü koşulsuzdur (K120).

### 11.4 Büyük sahnelerle eğitim (K122; yapıldı)

Kullanıcının kararıdır; düzen Claude'undur (kullanıcı uyurken, onun izniyle): ölçümle değişir, kullanıcıya söylenir. Önceki modelin büyük sahnelerdeki ölçümü ve havuz "9.7"de, sonuç "9.8"dedir: büyük sahneler belirgin iyileşti, küçük şehir geriledi, basamaklar tutmadı.

- **Model** `buyuk-w03-s1`: `zor-w03-s1`'den devam (`--load`), 8 tur, iş ağırlığı baştan 0,3, tohum 1, `--cap 0.75`. Baştan eğitilen model ilk turlarda tavana dek okur; 1.600 bloklu şehrin uzak bakışında bu görüş başına ~8.800 kayıt ve 1,7 s'lik adımdır ("9.7").
- **Tur** 21.600 görüş, toplam artmaz. %40'ı (8.640) olağan görüştür, yalnız 32 cisimli karışık sahneden (oturum 1–3; `--train-cells clutter --views 8640`); küçük şehir eğitimden çıkar. %60'ı (12.960) havuzdan (K119): 16.402 görüş, bir görüş turda 0,79 kez; büyük sahnelerin görüşleri turda ~2.490'dır.
- **Havuz.** Büyük şehirler ve `clutter200` sahne başına en çok 50 görüşle ("9.7"); yanında `zor-w03-s1`'in havuzunun karışık görüşleri.
- **Ölçüm.** Bütün hücrelerde, eşikler bütün hücrelerin taze sahnelerinde; cevap süresi `reader_time.py` ile.
- **Kart** 10 GB'ye dek (`--memory 0.83 --pairs 24000000`). Büyük sahnenin parçaları tek görüştür ve maskesiz koşar; taşan yığın yarım parçalarla yeniden alınır ("7.").
- **Süre** (tahmin, "9.7"nin adımlarından): tur ~22 dakika, eğitim ve rapor ~3 sa 20 dk. Turun yarısını 1.600 bloklu şehrin ve `clutter200`'ün uzak bakışları tutar.
- **Bakılacaklar.** Büyük şehirlerde okunan pay ve okunan alan; puan kafasının listede tuttuğu pay; 32 cisimli sahnenin ve küçük şehrin gerileyip gerilemediği; cevap süresi.

### 11.5 İş ağırlığı (K113, K122)

- **Neden.** "9.8"de basamakları bağlayan okumadır: hiçbir hücrede taze sahnelerin en kötü %5'i okumada %75'e varmaz, okunan her yüz listelense bile. Model şehirde ilk okumadan sonra hep bitirir. "9.5"in tanısında karışık sahnede modelin kendi sırasıyla üçgenlerin yarısı okunsa en kötü %5 %87 olurdu: sıra iyidir, okunan az. Tasarımın kuralı ("5."): seçilen ağırlık basamakları taze sahnelerde tutan en büyüğüdür.
- **Eğitim** `buyuk-w01-s1` (Claude'un kararı, K122'nin izniyle): "11.4"ün düzeni, aynı başlangıçtan (`zor-w03-s1`), yalnız iş ağırlığı 0,1. İki model yan yana okunur: okunan pay, okunan alan, basamaklar, cevap süresi.
- **Rapor** artık her hücreyi tek başına da yazar: eşiği o hücrenin taze sahnelerinde seçilir (tanı; kabul bütün hücrelerin birlikte seçilen eşiğidir).
- **Sonuç** ("9.9"). Her hücre iyileşir; testte dört hücrede okumanın en kötü %5'i %75'i aşar. Basamaklar tutmaz, hücre tek başına da: puan kafası okunanın bir kısmını listelemez, 32 cisimli sahnede ve 1.600 bloklu şehrin taze sahnelerinde okuma da yetmez. Cevap süresi az uzar (1.600 blokta ortanca 8,8 → 10,0 ms).
- **0,03** ("9.10"). İlk basamak üç hücrede (300, 500 blok, `clutter200`) tek başına tutar, bütün hücreler birlikte tutmaz: 1.600 bloklu şehrin ve 32 cisimli sahnenin taze sahnelerinde okuma yetmez; listeler uzundur. Seçilecek ağırlık henüz yoktur.
- **Durdu** (kullanıcı, 2026-11-30: bu eğitimden sonra yeni eğitim başlamaz). Açık yerler: dikkatin biçimi (büyük sahnede işin %85–91'i; "10.", "9.11"), görme katmanları ("11.2"; liste), iki düzeyli not ("11.3"), 1.600 bloklu şehrin ve 32 cisimli sahnenin okuması.

### 11.6 İndirilen sahneler ve insan modelleri (kullanıcı, 2026-11-30)

Sonraki eğitimler için, git dışında `data/glb/` (259 MB). Her klasörde kaynak, lisans, eser sahibi ve SHA-256 yazan bir `MANIFEST.tsv` vardır. Okuyucunun desteklemediği uzantı (sıkıştırma, nicemleme, seyrek veri) yoktur; görüntüleyicide açılarak sınanmadılar.

- `khronos/`: Khronos glTF örnek modellerinden 19 sahne (CC0, CC-BY 4.0), 3,6 bin – 1,5 milyon üçgen; 97 parçalı araba, 10.000 nesneli başarım sınaması, saat, buzdolabı, bitkiler, satranç takımı.
- `rocketbox/`: Microsoft Rocketbox'ın 19 yetişkin kadın avatarı (MIT), 4,3–10,3 bin üçgen, 1,72–1,79 m; FBX'ten Blender 5.0.1 ile çevrildi (gövde ağı, dinlenme duruşu, kollar açık).
- `kenney-mini-characters/`: 6 basit kadın karakter (CC0), ~800–900 üçgen. `babylon/`: bir kadın karakter (1.872 üçgen) ve perili ev (~10 bin üçgen; CC BY 4.0).
- **Alınmayanlar.** `VirtualCity` (tek şehir sahnesi; lisansı yalnız sınama için: eğitimde kullanımı kullanıcının kararıdır), IKEA'nın oyun sahnesi (ticari olmayan kullanım). Daha ayrıntılı CC0 kadın karakterleri (Quaternius, ~13 bin üçgen) elle indirilir.
- **Eğitime girmeleri yazılmadı.** Veri üretimi (`--export-session`) yalnız şehri ve karışık cisimleri tanır; glb sahnesinin tet kamerasıyla görüşleri, ölçeği ve pozları bir görevin işidir.

### 11.7 Sonraki işler (K125–K127, K132–K134)

T3.4s kapandı (K132). Sırayla T3.4t (yükleme ön işlemi, çok düzeyli not, boyu taşımayan girdiler; hedef 5–10 milyon blok) ve T3.4u'dur (büyük sahnenin sorunlarını temsil eden küçük sahnelerle eğitim; sabit havuz). Tasarımları `okuyan-model-olcek.md` "3." ve "4."tedir; bu belgenin "2."–"5."indeki girdileri, notu ve iş terimini değiştirir. "11.3" T3.4t'nin başlangıç kodudur. Eğitimlerde poz sayısı artmaz (K127).
