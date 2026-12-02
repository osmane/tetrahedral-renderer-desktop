# Hücrelerin zamanlanması ve yüke göre bölme (H4)

Tür S (K4, K7, K14, K26, K31; T1.8). Sahne hücrelerinin (`sahne-hucreleri.md`) işçi havuzunda zamanlanması ve hücrenin adımdaki poz sayısına göre bölünüp birleştirilmesi. Defter `rust/tetra/src/sectors.rs`'tedir (`Balance`, `Plan::build`, `Plan::sources`, `rearrange`); görüntüleyicinin yanı `rust/tetra-viewer/src/sectors.rs`'tedir. Görevi T1.8'dir (bitti; `arsiv/gorevler/T1.8.md`).

## 1. Dayanak

- **Hücre başına iş parçacığı** hücre sayısını çekirdek sayısına bağlıyordu: 12 hücrenin iş parçacıkları bu makinenin 12 mantıksal işlemcisini doldurdu, 200 kutunun adımı sürerken çizim karesi 17–19 ms'ye çıktı (B-6, K26).
- **Hareket tek hücrede toplanınca** hızlanma yoktu: 200 kutu tek hücrede 175–218 ms (T1.2). K31'in eşiği: bu karede bölmeden sonra adım pencerede tek dünyanınkinden en az 2 kat hızlıdır.

## 2. Zamanlama (T1.8a)

- **Havuz tektir.** Hücrelerin emirleri görüşün işçi havuzunda koşar (`pool.rs`; `--view-threads`, varsayılan mantıksal işlemcilerin iki eksiği, bu makinede 10). Çekirdek iş parçacığı havuzun bir iş parçacığıdır. Hücrelerin kalıcı iş parçacıkları kalktı.
- **Birim hücredir.** Emri olan her hücre bir birimdir: dünyası emirleriyle onu alan iş parçacığına taşınır, raporuyla döner (`unsafe` gerekmez, K14). Boşalan iş parçacığı sıradaki birimi alır; sıra emirlerin sayımıdır (eklenen ve poz alan nesneler, çıkarmalar), büyük önce. Emri olmayan hücre iş üretmez; tek birim çekirdek iş parçacığında koşar.
- **Aynı anda en çok havuz kadar hücre** çalışır; çizim iş parçacığına yer kalır (K26).
- **Hücrenin kabukları** (T1.17). Hücre dünyası bir değişikliğin kabuklarını aynı havuzun boştaki iş parçacıklarına ödünç verir: payını bitiren işçi ve turun sonunu bekleyen çekirdek iş parçacığı onları alır. İş yine yalnız havuzun iş parçacıklarındadır (`zarf-compute.md` "6.1").
- **Belirlenimcilik** (K4). Hücrenin çağrı dizisi kendi emirleridir; hangi iş parçacığının ve hangi sırayla aldığı sonucu değiştirmez. Sınandı: havuzun 3 iş parçacığında 4 ve 6 hücre, özetler aynı planların bu iş parçacığında sırayla uygulanmasınınkidir.
- **Panik** (K12). Birimin paniği turdan sonra çekirdek iş parçacığında yeniden kaldırılır; release'te süreç kapanır, kayıt havuzun iş parçacığını yazar (`--panic-test-cell`: `thread: pool-1`, `the panic asked for in cell 1`).
- **Ölçüm** (bölmesiz; 1.600 kutu, pencerede iki koşu). 12 hücrede 200 kutunun adımı sürerken en uzun kare 4,2–6,1 ms (önce 17,1–19,1 ms); adım 44,0–44,1 ms (önce 44). Yükleme 108 ms (önce 82–85): 12 hücre 10 iş parçacığında iki dalgada yüklenir. 4 hücrede yükleme 154 ms, adım 81 ms (önce 161, 82). Pencere olmadan 12 hücre yüklemeyi 5,05, adımı 4,76 kat hızlandırır (önce 6,7–6,9 ve 4,5–4,7).

## 3. Bölme ve birleştirme (T1.8b)

- **Ölçü sayımdır** (K4): adımda poz verilen nesnelerin hücre başına sayısı (`Ledger::posed`). Poz alan nesne, bileşeninin giriş uzaklığıyla büyütülmüş kutusunun değdiği her hücrede sayılır; zarflı kipte kendi kutusunun (T1.21): gömülü şehirde kalabalık yeniden bölünür.
- **Eşikler bölmeyle birlikte girdidir** (`Balance`; `Ledger::set_balance`). Görüntüleyicinin hücreleri `Balance::STEPS` ile kurulur: bölme 32, birleştirme 8, sakin adım 16, en çok 64 hücre. 32: kalabalık hücrede bir kutunun adımı ~1–1,6 ms'dir, 32 poz çekirdek karesine (50 ms; K7) sığar. `Balance::OFF` bölmeyi tutar; T1.3 ve T1.7'nin kâhinleri bölmesizdir.
- **Bölme.** Bir hücrede eşikten çok poz varsa zar eklenir. Zar en çok pozu olan hücreden geçer: poz alanlar merkezlerine göre sıralanır, ortalarına en yakın aralıkta ayrılır. Önce iki yanın giriş uzaklığıyla büyütülmüş kutularının değmediği sokağın ortası aranır, yoksa iki merkezin arası alınır. Eksen, ayrımın ortaya en yakın, sonra merkezlerin en geniş yayıldığı eksendir. Her hücre eşiğin altına inene, sınıra varana ya da hiçbir zar ayıramayana kadar zar eklenir; hepsi tek değişikliktir.
- **Zar sıcak hücreyi rahatlatmalıdır** (T1.20; K35, B-12). Adaylar yukarıdaki sırayla denenir; bir aday, sıcak hücreden çıkan iki hücrenin her birinde pozlu nesne sayısı sıcak hücreninkinin en çok 3/4'ü ya da eşik kadarsa alınır. Bileşeni zarı aşan nesne iki yanda da sayılır. Hiçbir aday rahatlatmıyorsa bölme durur: tek bileşenli sahnede hücreler bölünmez. Yalnız "azaltma" ile genel sahnede 200 gövdenin adımı 4 hücrede 27,4 s, 3/4 ile 15,1 s idi (bir koşu; fark birkaç nesneyi ayıran zarlardır, tahmin).
- **Bölme ürün ızgarasında kalır.** Zar bütün dilimi keser: sıcak hücrenin dilimindeki öbür hücreler de bölünür. Zardan geçen görüş ve çizim verisi eksen başına zarlara dayanır (`sahne-hucreleri.md` "6."); ağaç biçiminde bölme onları değiştirirdi.
- **Birleştirme.** Bölmenin eklediği zarın iki yanındaki her hücre çiftinin poz toplamı art arda 16 adım 8'i aşmazsa zar kalkar; bir değişiklikte bir zar. Verilen bölmenin zarları kalkmaz. Değişiklikten sonra sayaçlar baştan başlar.
- **Kurma ve devralma.** Yeni bölmede alt kutusu eski bir hücreninkiyle aynı olan hücre o dünyayı tutar (`Source::Kept`). Öbürleri kararın adımında, yeni dünyalarda kurulur (`Plan::build`): dünya kutusu, bileşenleri (kutusu giriş uzaklığıyla alt kutuya değenler) genel sırayla ve dinlenmede, sonra pozları. Kutusu olmayan nesne, onu tutan eski hücreyle örtüşen yeni hücreye girer. Kurulan hücreler aynı turda havuzda koşar; yerlerini aldıkları eski hücreler o adımı atmaz. Defter raporları birleştirince yeni bölme devralır (`Ledger::join`): tablolar, evler ve gösterilenler yeni hücrelerindir (`rearrange`).
- **Tasarımdan ayrılış.** `sahne-hucreleri.md` "7." yeni hücrenin arka planda kurulup sabit bir adım numarasında devralmasını öneriyordu. Devralma kararın adımındadır: kurulum, yerine geçtiği sıcak hücrenin adımından kısadır (4 hücrede bölme adımı 95–101 ms; aynı adım tek dünyada 418–423 ms, bölmesiz tek hücre tek dünya kadar sürer, T1.2; "5."). Arka plan için havuzun dışında bir iş parçacığı (K26) ve adımlar arasında uzlaştırma gerekirdi. Bedeli birleştirmededir: sakin karede birleşen hücrelerin kurulumu adımı uzatır (B-9).
- **Satır.** Adımın satırı değişikliği yazar: "· bölme: <önce> → <sonra> hücre, <n> nesne kuruldu"; satırın hücre sayısı ("· k/N hücre") yeni bölmenindir.

## 4. Kâhin (T1.8c)

- **Defterin birim testi** (`sectors.rs` `a_crowd_splits_its_cell_and_the_quiet_cells_merge_again`): iki hücrede 10 kutu birlikte adım atar, hücre 6'ya bölünür, her hücrede en çok 4 poz; sakin adımlarda 6 → 4 → 2. Her adımda her kopya tek dünyanın temsilidir; iki koşu aynı bölmeyi ve özetleri verir.
- **Çekirdeğin kâhini** (`rust/tetra/tests/sectors.rs` `the_ledger_splits_and_merges_the_cells_as_the_crowd_steps`): 49 kutuluk ayrık şehir 2×2, küçük eşikler (4, 1, 4, 32), 53 adım. Bir köşedeki 9 kutu birlikte yükselip döner (4 → 8 hücre); bu sürerken bir kutu çatıların üstünden yeni zarları geçer; sonra kalabalık durur (8 → 6 → 4). Her adımda temsiller, örtüşmeler, olaylar, temaslar ve ağ dışı nesneler tek dünyanınkidir; bütün değişiklikler yereldir; hata ayıklama derlemesinde her karede kurulanlar dahil her hücrenin ağı denetlenir. Hücrelerin iş parçacıklarında, yeniden ve bu iş parçacığında aynı değişiklikler ve özetler.
- **Görüntüleyicinin oturumu** (`rust/tetra-viewer/tests/sectors.rs` `a_city_in_cells_splits_and_merges_on_the_pool`): aynı yol, y yukarı, havuzun 3 iş parçacığında; her adımda tek dünyanınki, özetler bu iş parçacığındaki koşununki.

## 5. Ölçüm (T1.8c)

1.600 kutuluk ayrık şehir (19.200 üçgen), release, `Balance::STEPS`. Kalabalık: şehrin ilk çeyreğinin ortasına en yakın 200 kutu (`measure::crowded`); 2×2'de hepsi ilk hücrededir. Tek dünya aynı kutuları adımlatır.

**Pencere olmadan** (`--measure-cells`, T1.13'ten beri `--layout apart --gap off` ile; üç koşu, birleştirme bir koşu). Yayılmış 200 kutu önce adımlar; kalabalık şehir yeniden yüklenince adımlar: ilk adım bölmedir, sonraki altısının ortancası. Sonra kalabalık durur, yalnız ortadaki nesne adımlar.

| Hücre | Yayılmış 200: adım, kat, sonra hücre | Kalabalık: bölme adımı (defterin planı) | Sonraki adımlar, kat, hücre | Birleştirme: sayı / adım, en uzunu |
|---|---|---|---|---|
| 1 | 208,0–208,9 ms | 417,6–422,9 ms (bölmesiz ilk adım) | 248,8–252,4 ms | – |
| 2 (2×1) | 56,0–57,9 ms, 3,60–3,72, 8 | 207,8–226,2 ms (1,8–2,5) | 29,4–32,1 ms, 7,85–8,47, 12 | 4 / 64, 372 ms |
| 4 (2×2) | 52,7–55,9 ms, 3,73–3,95, 8 | 95,2–101,4 ms (1,8–2,4) | 29,9–30,9 ms, 8,18–8,34, 15 | 4 / 64, 193 ms |
| 6 (3×2) | 33,2–33,8 ms, 6,15–6,29, 12 | 76,8–78,6 ms (2,0–2,2) | 27,1–28,1 ms, 8,84–9,30, 20 | 4 / 64, 121 ms |
| 12 (4×3) | 45,1–47,6 ms, 4,37–4,63, 12 | 75,2–81,0 ms (1,8–3,0) | 33,0–34,0 ms, 7,41–7,54, 24 | 3 / 48, 62 ms |

**Pencerede** (`--measure-frame 1600 --cells <n>`, aynı seçeneklerle; RTX 3060, Vulkan, dikey eşlemesiz; bir koşu). "step 200 boxes in one cell" evresi yayılmış kutulardan önce gelir: 3 s boyunca çekirdek her boşaldığında kalabalığa sıradaki adımı verir.

| Hücre | Kalabalık: adım (ortanca), sonra hücre | En uzun kare | Yayılmış 200: adım, sonra hücre | En uzun kare | Yükleme |
|---|---|---|---|---|---|
| 1 | 225,4 ms | 2,25 ms | 200,3 ms | 2,2 ms | 529 ms |
| 4 | 30,8 ms (7,3 kat), 20 | 3,8 ms | 45,1 ms (4,4 kat), 24 | 3,7 ms | 154 ms |
| 12 | 33,6 ms (6,7 kat), 24 | 2,7 ms | 43,0 ms (4,7 kat), 24 | 4,7 ms | 108 ms |

- **K31 sağlandı.** 4 hücrede kalabalığın adımı pencerede tek dünyanınkinin 7,3 katı hızlıdır (eşik 2).
- **K26 sağlandı.** 12 hücrede en uzun kare 4,7 ms'dir (16,7 ms'nin altında; B-6 kapandı).
- **Bölme adımı kısadır.** Kurulan hücreler sıcak hücrenin adımını atmaz; 4 hücrede bölme adımı 95–101 ms, tek dünyanın aynı adımı 418–423 ms. Defterin kararı ve kurulum emirleri 1,8–3,0 ms'dir.
- **Yayılmış 200 kutu da bölünür.** 4 hücrede hücre başına ~50 poz eşiği aşar: 8 hücreye çıkar, adım 2,1–2,3 yerine 3,7–3,95 kat hızlanır.
- **Birleştirme kareyi uzatır** (B-9): birleşen hücreler o adımda baştan kurulur, 2×1'de 372, 2×2'de 193 ms.

## 6. Açık noktalar

1. **Yükleme ve bellek ölçüsü.** Görev toplam gövde ya da üçgen sayısını da ölçü sayıyordu; yalnız adımın pozları bölmeyi tetikler. Ölçüm sahneleri 20 bin üçgende kaldıkça (K7) toplu yükleme hücre başına eşit bölünür; sayıya göre yükleme bölmesi büyük sahne fazının işidir (`docs/fikirler.md`).
2. **Arka planda kurma** ("3."): birleştirmenin bedelini (B-9) kaldırır; havuz dışında iş parçacığı ve devralmada uzlaştırma ister.
3. **Dikey zar.** Eksen ölçüyle seçilir; şehirde yatay eksenler seçilir. Dikey zar bütün sütunları ikiye böler; sınıra çabuk varılır.
4. **Ağaç biçiminde bölme** yalnız sıcak hücreyi bölerdi; zardan geçen görüşün komşuluğunu değiştirir ("3.").
