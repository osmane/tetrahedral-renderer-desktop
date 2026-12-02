# Zarflı örtüşmenin hızı: standart sahne ve iş yolları

Tür T (K4, K7, K8, K10, K32, K33). Hareket eden gövdeler başka gövdelere girdiğinde ağın zarfla uyumlu kılınması ve bunun çok çekirdekle hızlandırılması: standart sahne, genel örtüşme sahnesi, ölçüm tabanı, iş yolları ve her görevin kabul ilkeleri. Görevleri T1.13–T1.19'dur (K33). Zarfın çekirdekteki yolu `rust/tetra/src/world/gap.rs`'in modül yorumundadır. Zarflı adımın içi ve compute shader araştırması `zarf-compute.md`'dedir.

## 1. Dayanak

- **Zarf adımı kısaltır.** Gömülü 200 kutuluk şehirde tek kutunun adımı tek dünyada zarfla 1,9–2,1 ms, yarık kapalıyken 1,35 s'dir (ölçüldü; B-10).
- **Hücreler zarfı taşır** (T1.14). Önce zarfı reddediyor ve zarfsız koşuyorlardı: adım 2–6 hücrede 1,4–1,8 s, 12 hücrede 3,1–3,6 s (B-10). Zemin bütün kutuları tek bileşene bağlar, her hücre bütün şehri tutar: tek kutunun adımı 4 hücrede tek dünyanınkinin 1,4 katıdır; çok kutunun adımında denge hücreleri boşuna böler (B-12).
- **Zarfın tutma kuralı bileşeni daraltır** (`gap.rs`). Yarık kipi açıkken, kendinden önceki bir nesnenin kestiği nesne kesişim düzenlemesinin dışında tutulur. Yüzeyi sonra, kestiği yüzeyler boyunca yarıkla açık nesne olarak ağa girer. Kabuğu duvarlarına bağlıdır: kutusu kutusuna değen nesneler, bütün yüzeyleriyle. Defterin bileşeni ise kutulardan bulunur (`intersect::components`); zarfı bilmez (`sahne-hucreleri.md` "3.").
- **Zarflı adımın payları** (`zarf-compute.md` "3."; dört durum, d = 4 / 6 / 8):
  - ağ yazımı (silme ve yerleşme) %44–81;
  - saf kurma %12–54;
  - sınır evresi %3–37.

  Bir karenin kabukları birbirinden bağımsızdır ve 6 iş parçacığında 4,5–4,9 kat hızlı kurulur ("6.").
- **Tek gövdenin adımı bölünmez.** Hücreler ve kabukların iş parçacıkları aynı karede çok gövde hareket edince kazandırır (`paralellik.md` "3."). Tek gövdenin adımını yalnız tek çekirdekteki iş kısaltır.

## 2. Standart sahne (K32)

- **Sahne.** `City::boxes(CityLayout::Sunk, 200, 1)`: 200 kutu ve zemin levhası (nesne 0). Her kutu levhanın üst yüzünü keser; levhaya kalınlığının dörtte biri ile dörtte üçü arasında gömülüdür. 201 nesne, 1.608 köşe, 2.412 üçgen.
- **Yükleme.** Pencerenin yüklediği gibi y yukarıdır (`Up::Y`), güncelleme yereldir. Ölçüm araçları ve pencere yarığı nesnelerden önce verir (`measure::setup_requests`; T1.29). Yarık yüklemeden sonra verilince yükleme ~10 kat uzar (B-11).
- **Zarf.** `Gap::Envelope(0.1)`; panelde "zarf, w = 0,1". Zarfla 200 kutunun hepsi yarıklıdır, örtüşme satırı boştur.
- **Açılışı.**
  - Ölçüm araçlarının varsayılanıdır (`--measure-core`, `--measure-draw`, `--measure-cells`, `--measure-envelope`, `--measure-frame`); `--layout` ve `--gap off|e<w>` başkasını seçer, `--layout apart --gap off` eski satırları verir (`docs/test-ve-dogrulama.md` "1.").
  - Pencerede `tetra-viewer --city 200 --layout sunk --gap e0.1`.
  - Panellerde: Şehir "gömülü", kutu 200, tohum 1; Hareket "zarf, w = 0,1".
- **Boylar.** Kutu sayısı duruma göre seçilir: 50, 200, 800, 1.600 (1.600 kutu 19.212 üçgendir, K7'nin sınırı). Gömülü 1.600 kutunun tek dünyaya toplu yüklenmesi zarfsız 81 s (`sahne-hucreleri.md` "11." 1), zarf önce verilince 1,6–1,7 s sürer ("4.").
- **w.** Duruma göre seçilir; ölçümlerin seçimi 0,03 / 0,1 / 0,3'tür (T1.13 doğrular). Nesne başına genişlik de kullanılabilir (`World::set_gap_width`).
- **Hareketler.** k = 1 / 10 / 50 / 200:
  - tek kutu: ortadaki nesnenin `measured_step`'i ya da "Oynat"ın çemberi;
  - yayılmış k kutu: `spread`;
  - kalabalık k kutu: `crowded`, bir çeyreğin ortasına en yakınlar;
  - geçen k kutu (`measure::passing`, `passing_step`): yayılmış k kutunun her biri satırındaki komşusuna doğru x boyunca adım başına 1,25 gider, 8 adımda 10 (bir parsel), sonra geri döner; küçük dönmesi `measured_step`'inkidir. Çift sütundaki kutu sonrakine, öbürleri öncekine gider; komşu da geçiyorsa ikisi birbirinin içinden geçer. Kutu hep zemine gömülüdür; komşusuna 1–6 adımda girer, sonra çıkar.
- **Ayrık şehir** eski ölçümlerle karşılaştırma ve mevcut kâhinler için kalır (`--layout apart`).

## 3. Genel örtüşme sahnesi

Şehrin dışındaki çoklu örtüşme ve çoklu hareket için (K32). Çekirdekte `scenes::Clutter` (`rust/tetra/src/scenes/clutter.rs`; T1.13b).

- **Şehir değil.** Zemin, parsel, sokak ve yukarı ekseni yoktur.
- **Gövdeler** çekirdeğin şekilleridir (`scenes::ObjectKind`). Küçük gövdeler sırayla kutu (yarı boyları 0,35s–0,8s), ikosfer (1 bölme, 80 üçgen), silindir (12 kenar, 48 üçgen), 20 noktalı rastgele dışbükey; ölçek s 0,6–1,2. Büyük gövdeler önce gelir: levha (1,1 L genişlik, 0,5 kalınlık) ve çubuk (24 kenarlı silindir, yarıçap 1,2, boy 1,1 L) sırayla. Büyük gövde şehirdeki zeminin karşılığıdır: bütün kalır, kestiği küçük gövdeler yarık alır.
- **Yerleşim.** Küçüklerin merkezi L kenarlı küpte, büyüklerinki küpün orta yarısında düzgün dağılır; hepsi rastgele döner; tohuma bağlıdır. **Yoğunluk** bir küçük gövdenin topunun ortalama kaç topa değdiğidir; L ondan hesaplanır (`Clutter::side`).
- **Hareket** (`clutter_walk`). m gövde küçüklerin sırasına yayılmıştır. Her adımda her biri eksen başına ±0,25 ötelenir (merkezi küpe yansıtılır) ve rastgele eksende en çok 0,2 radyan döner: `RandomWalk`'un genellemesidir. Gövdeler birbirinin ve büyüklerin içinden geçer.
- **Ölçülen boy** (`Clutter::MEASURED`). 200 küçük ve 4 büyük gövde, yoğunluk 1, tohum 1: L = 16,9; 204 nesne, 8.952 üçgen (K7). Zarfla (w = 0,1) 93 gövde yarıklıdır, ağ dışında nesne yoktur.
- **Sınama.** Birim testi aynı tohumun aynı nesneleri ve yürüyüşü verdiğini, boyu ve yoğunluğu denetler. `tests/clutter.rs` küçük boyda (24 + 2 gövde) zarfla 8 adımı hata ayıklama derlemesinde ağ denetiminden geçirir; ağ özetleri başka iş parçacığında aynıdır (K4).

## 4. Ölçüm tabanı (T1.13)

Komutlar `docs/test-ve-dogrulama.md` "1."dedir: `--measure-envelope` (tek dünya, hücreler), `tests/clutter.rs` `the_memory_of_the_scenes` (bellek), `--measure-frame 200` (pencere). Release, y yukarı, yarık nesnelerden önce; her satır bir koşu, adımlar 6 adımın ortancası. Evreler çekirdeğin kancasıyla ölçülür (`World::set_probe`, `Stage`): çekirdek saat okumaz, kanca ağı değiştirmez (`tests/clutter.rs`).

**Tek dünya: yükleme, tek gövdenin adımı, çizim verisi ve bellek.** Şehirde ortadaki kutunun `measured_step`'i; genel sahnede bir gövdenin yürüyüşü. Evreler ms; tutma ve karşılaştırma, hazırlık ve noktalar her satırda 0,13 ms'nin altındadır.

| Sahne | w | Tet | Yükleme | Adım | Silme | Değişiklik | Kurma | Yerleşme | Çizim verisi | Bellek |
|---|---|---|---|---|---|---|---|---|---|---|
| 200 kutu | 0,03 | 21.772 | 304 ms | 1,97 ms | 0,55 | 0,03 | 0,88 | 0,50 | 6,7 ms, 1,4 MB | 4,4 MB |
| 200 kutu | 0,1 | 21.805 | 165 ms | 1,80 ms | 0,84 | 0,03 | 0,32 | 0,66 | 6,6 ms, 1,4 MB | 4,4 MB |
| 200 kutu | 0,3 | 18.289 | 108 ms | 1,26 ms | 0,53 | 0,03 | 0,20 | 0,50 | 4,7 ms, 1,1 MB | 3,7 MB |
| 800 kutu | 0,03 | 88.831 | 1.289 ms | 3,39 ms | 0,86 | 0,10 | 1,69 | 0,68 | 28,6 ms, 5,7 MB | 17,0 MB |
| 800 kutu | 0,1 | 88.671 | 743 ms | 2,06 ms | 0,79 | 0,09 | 0,51 | 0,64 | 27,2 ms, 5,7 MB | 17,0 MB |
| 800 kutu | 0,3 | 74.277 | 485 ms | 1,52 ms | 0,65 | 0,08 | 0,20 | 0,55 | 19,1 ms, 4,6 MB | 14,4 MB |
| 1.600 kutu | 0,03 | 179.331 | 2.720 ms | 3,15 ms | 0,59 | 0,17 | 1,61 | 0,61 | 54,9 ms, 11,5 MB | 34,1 MB |
| 1.600 kutu | 0,1 | 178.269 | 1.542 ms | 1,96 ms | 0,57 | 0,16 | 0,47 | 0,59 | 54,6 ms, 11,4 MB | 34,0 MB |
| 1.600 kutu | 0,3 | 149.080 | 1.025 ms | 1,58 ms | 0,65 | 0,16 | 0,14 | 0,45 | 40,8 ms, 9,2 MB | 28,5 MB |
| Genel sahne | 0,1 | 87.315 | 826 ms | 8,62 ms | 1,69 | 4,56 | 0,16 | 0,96 | 11,5 ms, 5,1 MB | 15,4 MB |

- Bellek yüklemeden sonraki canlı bayttır: şehirde üçgen başına 1,5–1,8 KB, yüklemenin tepesi %8–16 üstünde. Genel sahne w = 0,03 / 0,3'te 20,8 / 10,4 MB'tır.
- Tek kutunun adımı boydan neredeyse bağımsızdır (1,3–3,4 ms). **Kurma** dar zarfta ve büyük zeminde büyür (1.600 kutuda w = 0,03'te 1,6 ms): zeminin büyük üçgenlerinde satır çoktur (Z6).
- **Çizim verisi** tet sayısıyla büyür: 1.600 kutuda 55 ms, adımın ~28 katı. Hücrelerde T1.15'ten beri hücre başına ve yalnız değişen hücre doldurulur (Z3).
- Genel sahnede yürüyen gövde yarıksız olabilir: düzenlemeye girer, "değişiklik" evresi payı alır.

**Tek dünya: k gövdenin birlikte adımı** (w = 0,1; ms). Paylar 200 gövdede, ortalama adıma göre.

| Sahne | Hareket | k = 10 | k = 50 | k = 200 | Silme / kurma / yerleşme |
|---|---|---|---|---|---|
| 200 kutu | yayılmış | 18,9 | 94,5 | 350 | %49 / %22 / %29 |
| 200 kutu | kalabalık | 20,3 | 166 | 350 | %55 / %19 / %25 |
| 200 kutu | geçen | 33,7 | 223 | 713 | %60 / %17 / %22 |
| 800 kutu | yayılmış | 25,5 | 111 | 401 | %47 / %19 / %33 |
| 800 kutu | kalabalık | 20,5 | 106 | 618 | %56 / %12 / %31 |
| 800 kutu | geçen | 62,0 | 218 | 1.024 | %51 / %15 / %29 |
| 1.600 kutu | yayılmış | 25,7 | 123 | 447 | %47 / %18 / %34 |
| 1.600 kutu | kalabalık | 24,4 | 121 | 700 | %53 / %10 / %35 |
| 1.600 kutu | geçen | 40,0 | 325 | 1.250 | %53 / %14 / %27 |
| Genel sahne | yürüyüş | 174 | 1.445 | 2.257 | %55 / %3 / %24 (değişiklik %17) |

- **Adım gövde sayısıyla doğrusal büyür:** gövde başına ~2 ms (yayılmış). Çekirdek karesi (K7, 50 ms) w = 0,1'de ~20 gövdeye yeter.
- **Silme payın yarısıdır** (%47–60); ağ yazımı (silme ve yerleşme) %78–89. Kurma %10–22'dir; w = 0,03'te 1.600 kutuda yayılmış 200 kutu 623 ms'dir, kurma %36.
- **Geçen kutular** komşularının kabuklarını da yeniden kurdurur: 200 kutuda adım başına 200–291 kabuk çıkar; tutma ve karşılaştırma w = 0,03'te 205 ms'ye çıkar.
- w'nin etkisi (1.600 kutu, yayılmış 200): 0,03 / 0,1 / 0,3'te 623 / 447 / 335 ms.

**Hücreler** (200 kutu, zarf w = 0,1 istenir; evre 20 s'de kesilir). B-10'un satırı araçla yinelenir: hücreler zarfı reddeder, her hücre bütün şehri tutar (201 nesne).

| Hücre | Zarf | Yükleme | Tek kutu | 10 / 50 / 200 kutu | Tet |
|---|---|---|---|---|---|
| 1 | açık | 173 ms | 1,74 ms | 18,9 / 96,6 / 341 ms | 21.805 |
| 4 (2×2) | ret | 1.291 ms | 1.270 ms | 1,28 / 22,0 / 23,6 s | 93.896 |
| 12 (4×3) | ret | 2.926 ms | 2.915 ms | 2,95 / 23,6 / 24,3 s | 281.688 |

50 ve 200 kutuda hücrelerin satırı tek adımdır. 800 ve 1.600 kutu hücrelerde ölçülmedi: zarfsız gömülü 1.600 kutunun yüklemesi tek dünyada 81 s'dir.

**Hücreler zarfla** (T1.14; aynı komut, `--widths 0.1`; bir koşu). Yarık nesnelerden önce verilir.

| Sahne | Hücre | Yükleme | Tek gövde | 10 / 50 / 200 gövde | Tet |
|---|---|---|---|---|---|
| 200 kutu | 1 | 168 ms | 1,70 ms | 18,8 / 96,8 / 341 ms | 21.805 |
| 200 kutu | 4 (2×2) | 179 ms | 2,34 ms | 22,3 / 816 / 3.156 ms | 87.220 |
| 200 kutu | 12 (4×3) | 424 ms | 4,75 ms | 46,0 / 881 / 3.141 ms | 261.660 |
| Genel sahne | 1 | 843 ms | 9,13 ms | 161 / 1.391 / 2.340 ms | 87.315 |
| Genel sahne | 4 (2×2) | 866 ms | 7,84 ms | 194 ms / 20,5 s / 26,8 s | 337.420 |
| Genel sahne | 12 (4×3) | 1.979 ms | 14,0 ms | 440 ms / 22,8 s / 28,8 s | 1.006.216 |

- **Tek kutu** 4 hücrede tek dünyanın 1,4, 12 hücrede 2,8 katıdır: her hücre bütün şehri tutar (T1.16). Yükleme 4 hücrede 1.291'den 179 ms'ye iner.
- **50 ve 200 gövde** hücrelerde tek dünyadan 8–17 kat yavaştır: pozlar her hücrede sayılır, denge hücreleri bütün sahneyi tutan yeni hücrelere böler (B-12). Genel sahnede bu satırlar tek adımdır.

**T1.20'den sonra** (aynı komut, bir koşu; ms): denge yalnız sıcak hücreyi rahatlatınca böler, bu sahnelerde hücreler bölünmez.

| Sahne | Hücre | Tek gövde | 10 / 50 / 200 gövde |
|---|---|---|---|
| 200 kutu | 1 | 1,87 | 19,2 / 102,5 / 349 |
| 200 kutu | 4 (2×2) | 2,71 | 27,7 / 139,9 / 487 |
| 200 kutu | 12 (4×3) | 5,37 | 51,5 / 273 / 928 |
| Genel sahne | 1 | 8,24 | 176 / 1.431 / 2.439 |
| Genel sahne | 4 (2×2) | 8,48 | 246 / 2.175 / 15.075 (2 adım) |
| Genel sahne | 12 (4×3) | 14,0 | 487 / 4.026 / 29.434 (2 adım) |

- Gömülü şehirde çok gövdenin adımı 4 hücrede tek dünyanınkinin 1,36–1,44 katıdır (önce 8–9). Her hücre bütün şehri tutar ve aynı işi yapar (B-13).
- Genel sahnede 200 gövde bileşenin sırası için yüzlerce nesneyi yeniden ekletir (B-13); ikisi de T1.16'nın konusudur.

**T1.21'den sonra** hücre zarflı kipte kendi nesnelerini ve kapanışlarını tutar (`zarf-birimi.md` "8."): gömülü 200 kutuda 50 kutunun adımı 4 hücrede 39,3 ms, tek dünyada 109,1 ms; genel sahnede 2.053 / 1.590 ms.

**Pencere** (`--measure-frame 200`; RTX 3060, Vulkan, dikey eşlemesiz; tek dünya). Pencere yarığı o gün yüklemeden sonra veriyordu (B-11, T1.29'dan önce): yükleme 1.226 ms ve zarf. "Oynat" ortadaki kutuyu sahnenin ortası çevresinde döndürür, kutu komşularının içinden geçer: 3 s'de 194 adım, adım 7,9 ms, çizim verisi 6,1 ms. 200 kutunun birlikte adımı 356 ms (kalabalık 363 ms). Kare ortancası 0,56–0,58 ms, en uzun kare 1,44 ms: çizim karesi çekirdeği beklemez (K7).

**Ayrık şehrin eski satırları** (`--layout apart --gap off`) T1.7d ve T1.8c'nin sayılarına yakındır: `--measure-cells` 1.600 kutuda tek dünyanın yüklemesi 477 ms (531–536), yayılmış 200 kutu 188 ms (208), 4 hücrede kalabalık 25,3 ms (29,9–30,9); pencerede 4 hücrede kalabalık 28,5 ms (30,8), yayılmış 42,2 ms (45,1), yükleme 150 ms (154).

## 5. İş yolları

| Yol | İş | Görev | Beklenen | Tür | Sonuç değişir mi |
|---|---|---|---|---|---|
| Z1 | Standart sahne, genel sahne, ölçüm tabanı | T1.13 (bitti) | – | – | Hayır |
| Z2 | Zarf hücrelerde | T1.14 (bitti) | B-10'un farkı kalktı: tek kutu 4 hücrede tek dünyanın 1,4 katı; çok gövdede denge boşuna böler (B-12) | Ölçüldü ("4.") | Hayır: kâhin tek dünya |
| Z3 | Hücreli çizim verisi: hücre başına, yalnız değişen hücre | T1.15 (bitti) | Standart sahnede 4 hücrede 19,7'den 4,9 ms'ye (tek dünya 6,1); tek kutunun oynatması 3 s'de 94'ten 169 adıma | Ölçüldü | Hayır: diziler aynı |
| Z2b | Denge yalnız sıcak hücrenin yükünü azaltınca böler (K35; B-12) | T1.20 | Gömülü şehirde 50 kutu 4 hücrede 816'dan 140 ms'ye (tek dünya 103); genel sahnede 50 gövde 20,5 s'den 2,2 s'ye (1,4 s) | Ölçüldü ("4.") | Hayır: kâhin tek dünya |
| Z4 | Zarflı kipte büyük bileşenin hücrelere bölünmesi | T1.16, T1.21 (bitti) | 4 hücrede 50 kutu tek dünyadan 2,8 kat hızlı; genel sahnede 1,29 kat yavaş (`zarf-birimi.md` "8.") | Ölçüldü | Üyelik kuralı (K38); kâhin tek dünya |
| Z5 | Kabuk kurma iş parçacıklarında (P2) | T1.17 (bitti) | Kurma 10 işçide 6,7 kat; 200 kutunun karesi tek dünyada 1,24, 4 hücrede 1,14 kat; genel sahnede 50 gövde 1,03–1,04 kat | Ölçüldü (`zarf-compute.md` "6.1") | Hayır |
| Z6 | Zarfın sınırı satır başına iş olmadan | T1.18 (bitti; satırsız sınır ertelendi, K39) | (a) aynı kabukla sınır 2,6 kat, w = 0,03'te tek kutu %17 kısa; satırsız sınır w = 0,03'te %25–30, w = 0,1'de %6–7 (`zarf-siniri.md`) | (a) ölçüldü; satırsız tahmin | (a) hayır; satırsız sınır evet (K10) |
| Z7 | Ağ yazımının paralelliği (P3), kâğıt | T1.19 (bitti), uygulaması T1.22 (bitti, K40; ölçülen çakışmayla kazanç yok, paralel yol kapalı, K41) | Standart sahnede silme ve yerleşme ~2 kat, genel sahnede ~1,2–1,4 kat (`ag-yazimi.md`) | Salt okunur pay ölçüldü; kazanç hesap ve tahmin | Evet: ağ düzeni (K10) |
| Z8 | Kabuğun parça düzeyinde güncellenmesi (`yerinde-tasima.md` "3.") | T1.26 (bitti; K48–K53) | Genel sahnede 10 gövde %18, 50 gövde %45 kısa; standart sahnede %12–13 (`yerinde-tasima.md` "5.6") | Ölçüldü | Ağ düzeni değişir, sabit dosyalar değişmedi; kabuk aynı |
| Z9 | Yerinde taşıma (`yerinde-tasima-tasarim.md`) | T1.27 (bitti; K48) | Standart sahnede tek kutu 2,04 → 0,29 ms, yayılmış kutular 4,5–6,3 kat; genel sahnede kayıpsız ("9.") | Ölçüldü | Ağ düzeni değişir, sabit dosyalar değişmedi |

- **Tek gövdenin oynatması** Z3 ve Z6'dan kazanır; Z2 hücrelerdeki yavaşlığı kaldırır.
- **Farklı yerlerde çok gövde** Z2 ve Z4 ile hücrelere dağılır. Z5 her dünyanın içinde kabukları paylaştırır; hücrelerde kabuklar turun boştaki iş parçacıklarına gider.
- **Bir yerde toplanan çok gövde** (sıkışık örtüşme) için hücreler zarla bölünür (T1.8); bölünemeyen yoğunlukta Z5 ve Z7 kalır.

## 6. Kabul ilkeleri

Her görevin dosyası kendi eşiklerini yazar; şu ilkeler hepsinde geçerlidir:

- **Kâhin tek dünyanın zarflı ağıdır.** Her adımda karşılaştırılanlar: temsiller, yarıklı nesneler ve kabukları, örtüşmeler, olaylar, temaslar, ağ dışı nesneler. Sabit dosyalar değişmez (K10). İstisnası Z6'nın kabuğu değiştiren kısmıdır: önce sorulur, gerekçesiyle yenilenir.
- **Aynı girdi, aynı ağ** (K4): iş parçacığı sayısı ve atama sonucu değiştirmez.
- **İki sahne.** Standart sahnede ve genel örtüşme sahnesinde sınanır ve ölçülür. Ölçüm önce ve sonra aynı komutla yapılır, boy ve w yanına yazılır.
- **Şehre özgü bilgi kullanılmaz** (K32): zemin, parsel, sokak ve yukarı ekseni.
- **Çizim karesi çekirdeği beklemez** (K7, K26).
- **Ölçüm kısa tutulur** (K36). Görev yalnız kabulünün okuduğu sayıları ölçer: kabulün sahneleri, bir koşu, önce ve sonra aynı komut. Evre ölçümü, ek boy, w, hücre sayısı ve hareket kabul istemedikçe yapılmaz; testin güvence verdiği şey (örneğin sözcükleri aynı dizilerin yakalanan karesi) ayrıca denenmez. Birkaç dakikayı aşacaksa önce sorulur.
- **Hedef** (K36): hücreler açıkken hareket eden gövdelerin zarflı adımı, tek dünyaya karşı.

## 7. Açık noktalar

1. **Hücrelerde yarığın düzeyleri** taşınmaz (K32): reddedilir, ret Hareket panelinde seçicinin altında kalır (T1.14c). Kapalı yarık hücrelerde çalışır, iyileştirme hedefi değildir.
2. **Pencere zarfla açılır** (K101): kişinin penceresinde Kesişim yarığı "zarf, w = 0,1"dir. Betik seçeneksiz kapalı açar; standart sahne zarfı `--gap e0.1` ile alır.
3. **Tutma sırası** kimlik sırasıdır: kesişen iki nesneden sonra gelen yarığı alır (`gap.rs`). Hücrelerde yerel kimlikler genel sırayı izler (`sahne-hucreleri.md` "5.").
4. **Yerleşemeyen kabuk** seyrektir. Sonraki kabukların duvar kümesini değiştirir ve onlar yeniden kurulur (`zarf-compute.md` "2."). Bu yol sıralı kalır.
