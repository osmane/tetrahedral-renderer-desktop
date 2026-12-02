# Seçtiğini okuyan modelin ölçümleri, 9.15'ten sonrası (T3.4s)

Tür S (T3.4s, T3.4t2; K125, K128–K130, K132). `okuyan-model-olcumleri.md`'nin devamıdır; numaralar onunkileri sürdürür, "9.x"e verilen atıf hangi belgedeyse odur. Ölçüm makinesi K3, RTX 3060; kararlar en olasıdır (K121).

### 9.15 256 özet ve sürdürmenin getirisi (T3.4s; K130)

**256 özet** `ozet256-w003-s1` (2026-12-01): `ozet64-w003-s1-d2`'den `--init` (124 tensörün 122'si; yalnız özet vektörleri yeni), "11.4"ün düzeni, 8 tur, tohum 4; 4.911 s (tur ~615 s), kartta 6,2 GB. Kayıp karışık sahnede 0,192. Günlük `data/logs/okuyan-ozet256-w003-s1.log`.

| Okunan alanın en kötü %5'i, test | `city100` | `city300` | `city500` | `city1600` | `clutter` | `clutter200` |
|---|---|---|---|---|---|---|
| 256 özet | %56,1 | %71,6 | %68,9 | %61,1 | %85,7 | %71,1 |
| 64 özet (`-d2`) | %57,9 | %74,5 | %73,8 | %69,9 | %82,2 | %78,3 |
| `buyuk-w003-s1` | %79,3 | %92,5 | %94,3 | %73,1 | %85,8 | %91,7 |

- **Özet sayısı açığı kapatmaz.** Zor görüşlerde 256 özetli model de az okur (300 blokta üçgenlerin %5,3'ü) ve ilk geçişte biter. Sürdürülünce 64 özetten biraz iyidir (en kötü %5: 1.600 blok %84,4 / %81,2, 32 cisim %93,1 / %89,5).
- **Bedeli.** Sorgunun işi 1.600 blokta ortanca 3,96 milyar işlem (64 özette 2,45; dikkatin payı %47); pencerede 4.000 blokta 13,3 ms (11,2), 6.400 blokta 19,6 ms (14,6); doğru alan %99,98 ve %99,92. Eşlik: okuma 358/360, liste 360/360 (`clutter200`'de iki görüş sınırdaki bir kararla).

**Zor görüşlerin kararları** (`-d2`; git dışındaki `data/scripts/reader_decide.py`, `reader_gain.py`; günlükler `data/logs/okuyan-tani-karar.log`, `okuyan-tani-getiri.log`). Kaçan görünür alan, ilk geçişteki istek olasılığına göre; bitirme kararı ilk okumadan sonra.

| Hücre, görüşler | Okunan alan | Kaçan alan: olasılık 0,25–0,5 / 0,1–0,25 / 0,1'in altı | Bitirme logiti, ortanca (biten pay) | Sürdürülse okunan alan |
|---|---|---|---|---|
| `city300` en kötü %5 | %74,5 | %23,0 / %2,4 / %0,0 | 1,16 (%100) | %97,7 |
| `city300` kalanı | %99,6 | %0,3 / %0,1 / %0,0 | 1,25 (%100) | %99,9 |
| `city1600` en kötü %5 | %69,9 | %18,4 / %8,6 / %3,2 | 1,51 (%100) | %85,7 |
| `clutter` en kötü %5 | %82,2 | %10,7 / %4,4 / %2,4 | 0,63 (%73) | %90,6 |
| `clutter` kalanı | %99,7 | %0,0 / %0,0 / %0,0 | −1,36 (%29) | %99,8 |
| `clutter200` en kötü %5 | %78,3 | %13,5 / %7,1 / %0,3 | 0,71 (%83) | %96,5 |
| `clutter200` kalanı | %99,6 | %0,1 / %0,0 / %0,0 | −1,13 (%27) | %99,7 |

- **Kaçan alan eşiğin hemen altındadır:** istek olasılığı 0,25–0,5. Sonraki turlarda yeniden istenebilirdi.
- **Bitirme kararı terstir:** zor görüşlerde kolaylardakinden çok bitirir. `buyuk-w003-s1`'de de aynıdır (32 cisim: 0,54'e karşı −1,10).
- **Çekilen karar yardım etmez** (raporun testi): `-d2`'de en kötü %5 çekilen kararla 1.600 blokta %72,5, 32 cisimde %70,2.

**Sürdürmenin getirisi** (her bitirme kararında sürdürülen görüşler, eğitimin `--explore`'u gibi; ilk bitirme kararında görüşün puanı eksi orada bitirseydi puanı, `view_scores`'un `gain`'i).

| Hücre, görüşler | İş 0,03 ile: ortalama (artı olan pay) | İşsiz: doğruluk teriminin kazancı | İş teriminin bedeli |
|---|---|---|---|
| `city300` en kötü %5 | −0,0133 (%20) | 0,0093 | 0,0226 |
| `city1600` en kötü %5 | −0,0194 (%0) | 0,0029 | 0,0223 |
| `clutter` en kötü %5 | 0,0082 (%53) | 0,0296 | 0,0214 |
| `clutter200` en kötü %5 | −0,0116 (%13) | 0,0075 | 0,0191 |
| `clutter200` kalanı | −0,0017 (%40) | 0,0135 | 0,0152 |

- **Puan zor görüşte sürdürmeyi ödüllendirmez.** Sürdürmek 1.600 blokta görünen alanı ~16 puan artırır, doğruluk terimi 0,003 artar, iş terimi 0,022 düşer. Bitirme kararı puanın söylediğini öğrenmiştir.
- **Neden** (Claude'un okuması): doğruluk terimi sahnenin bütün yüzlerinin ağırlığına bölünür (gizli yüz 1, görünen 2 + 100 × ekrandaki pay; `okuyan-model.md` "5."). Büyük sahnede payda gizli yüzlerle dolar, görünen alanın bir kısmını kaçırmak puanda erir. Kabul ölçüsü (K73) görünen alanın payıdır, sahnenin boyundan bağımsızdır. İstek de aynı payla eğitilir: sınırdaki üçgenler istenmez.
- **Genel:** sahnenin gizli yüzü çoğaldıkça büyür; şehre özgü değildir. Küçük sahnede (32 cisim) sürdürmek hâlâ artıdır.

**Görünen yüzün ağırlığına bölünen doğruluk** (eğitimsiz ön sınama; `reader.py --visible-norm`: görünen yüzün kaybı görüşün görünen yüzlerinin ağırlığına, gizli yüzünki bugünkü gibi sahnenin bütün ağırlığına bölünür; günlük `data/logs/okuyan-tani-getiri-gorunen.log`). Aynı `-d2` bölümlerinde ilk bitirme kararında sürdürmenin getirisi, ortalama (artı olan pay).

| Hücre, görüşler | Bugünkü puan, iş 0,03 | Görünen, işsiz | Görünen, iş 0,1 | Görünen, iş 0,3 | Görünen, iş 1 |
|---|---|---|---|---|---|
| `city1600` en kötü %5 | −0,019 (%0) | 0,258 (%97) | 0,183 (%87) | 0,034 (%60) | −0,486 (%0) |
| `city1600` kalanı | −0,018 (%2) | 0,163 (%79) | 0,095 (%52) | −0,043 (%31) | −0,523 (%4) |
| `clutter` en kötü %5 | 0,008 (%53) | 0,824 (%90) | 0,753 (%87) | 0,610 (%77) | 0,109 (%53) |
| `clutter` kalanı | 0,007 (%38) | 0,262 (%66) | 0,216 (%56) | 0,125 (%46) | −0,194 (%19) |
| `clutter200` en kötü %5 | −0,012 (%13) | 0,556 (%83) | 0,492 (%73) | 0,365 (%73) | −0,080 (%33) |
| `clutter200` kalanı | −0,002 (%40) | 0,369 (%75) | 0,318 (%66) | 0,217 (%59) | −0,138 (%28) |

- **Ayrım geri gelir:** görünen yüze bölünce sürdürmenin getirisi zor görüşlerde kolaylardakinden büyüktür; bitirme kararının öğreneceği fark ödüldedir.
- **İş ağırlığı yeniden seçilir:** doğruluk terimi ~10 kat büyür. 0,3'te 1.600 blokta zor görüş sürdürmeyi, öbürleri bitirmeyi seçer; karışık sahnelerde ikisi de sürdürür.

### 9.16 Görünen ağırlıklı puanla eğitim (K131)

Model `gorunen-w03-s1` (2026-12-01): `ozet64-w003-s1-d2`'den (`--load`), "11.4"ün düzeni, 8 tur, tohum 5; `--visible-norm --work 0.3 --policy 0.1 --value 0.005`. Puanın ölçeği ~10 kat büyüdüğünden kararların ve değerin kaybı küçültüldü: ilk denemede (onlarsız) gradyan normu ortalama ~9'a çıkıp 1'e kırpıldı, puan kafasının kaybı arttı (karışık sahnede 0,235 → 0,282); 3. turda durduruldu (`data/logs/okuyan-gorunen-w03-s1-dengesiz.log`). Eğitim 3.611 s, kartta 3,6 GB; kayıp karışık sahnede 0,205. Günlük `data/logs/okuyan-gorunen-w03-s1.log`.

| Okunan alanın en kötü %5'i | `city100` | `city300` | `city500` | `city1600` | `clutter` | `clutter200` |
|---|---|---|---|---|---|---|
| Test: yeni / `-d2` / `buyuk-w003-s1` | %71,2 / %57,9 / %79,3 | %92,1 / %74,5 / %92,5 | %83,9 / %73,8 / %94,3 | %85,9 / %69,9 / %73,1 | %92,3 / %82,2 / %85,8 | %90,4 / %78,3 / %91,7 |
| Taze: yeni / `buyuk-w003-s1` | %75,1 / %75,6 | %86,2 / %88,7 | %92,0 / %84,9 | %90,2 / %71,5 | %78,1 / %71,5 | %88,6 / %86,7 |
| Okunan üçgen (test) | %21,2 | %19,9 | %17,8 | %17,1 | %43,6 | %44,4 |

- **Açık büyük ölçüde kapanır.** 1.600 blokta ve 32 cisimde eski modeli geçer; 300 blokta ve 200 cisimde 1,3 puan içindedir. 500 blok testte 10,4 puan aşağıda, tazede 7,1 puan yukarıdadır (test iki sahne, en kötü %5'i 30 görüş).
- **İlk basamak dört hücrede tek başına tutar** (eşik hücrenin taze sahnelerinde): 300 blok (eşik 0,0104; test %98,90 / %85,14, liste 304 yüz), 500 blok (0,0142; %98,28 / %80,08), 1.600 blok (0,0058; %98,88 / %81,95), 200 cisim (0,0204; %97,90 / %75,84). Bütün hücreler birlikte tutmaz (100 blok ve 32 cisim tazede tutmaz).
- **Zor görüşte daha çok okur:** en kötü %5 görüşlerinde 300 blokta üçgenlerin %12,2'si, 1.600 blokta %11,0'i (`-d2` %5,9 ve %3,3). Bütün görüşlerde okunan pay ve iş az değişir: 1.600 blokta sorgunun işi ortanca 2,60 milyar işlem (`-d2` 2,45).
- **Bitirme kararı hâlâ ayırmaz:** zor görüşlerde de çoğunlukla bitirir (1.600 blokta logit 0,86, %100); sürdürülse 500 blokta en kötü %5 %98,7, 1.600 blokta %95,9 olurdu.
- **Pencere ve eşlik:** eşlik 360/360 (okuma ve liste), bölünen sorguda da. 4.000 blokta köşeden alçak bakışta sorgu 11,0 ms, doğru alan %98,11 (pencerenin eşiği 0,01; okunan 18.484 yüz, tavan); 6.400 blokta 16,0 ms, %99,37. Eğitilmediği boyda yine tavana dek okur (T3.4u).

### 9.17 Çok düzeyli model (T3.4t2; K132, K134)

Model `kat-w01-s7` (2026-12-01; `reader.py --levels`, `okuyan-model-olcek.md` "3."): gövde ve kafalar `gorunen-w03-s1`'den (`--init`), kodlayıcılar ve yazıcı yeni; "11.4"ün düzeni (tur 21.600 görüş, havuz 16.402), 12 tur, tohum 7, öğrenme hızı 5·10⁻⁴; `--visible-norm --work 0.1 --policy 0.1 --value 0.005`, tavan 16.384 üçgen, derin not. Eğitim 8.730 s (tur ~10–14 dk), kartta 4,4 GB. Günlük `data/logs/okuyan-kat-w01-s7.log`; karşılaştırma `data/scripts/levels_compare.py`.

| Okunan alanın en kötü %5'i: yeni / `gorunen-w03-s1` | `city100` | `city300` | `city500` | `city1600` | `clutter` | `clutter200` |
|---|---|---|---|---|---|---|
| Test | %90,8 / %71,2 | %95,3 / %92,1 | %68,9 / %83,9 | %75,7 / %85,9 | %97,0 / %92,3 | %91,2 / %90,4 |
| Taze | %92,5 / %75,1 | %93,6 / %86,2 | %63,7 / %92,0 | %69,3 / %90,2 | %90,1 / %78,1 | %92,7 / %88,6 |
| Okunan üçgen, test | %47,9 / %21,2 | %39,6 / %19,9 | %25,8 / %17,8 | %21,4 / %17,1 | %35,3 / %43,6 | %28,5 / %44,4 |
| Satır (görüş başına en çok), test | 371 | 956 | 1.050 | 2.736 | 872 | 4.297 |

- **Tek düzeyli notta iyi, iki düzeylide kötü.** 100 ve 300 bloklu şehrin standart notu tek düzeydir (en çok 256 yaprak); en kötü %5 eskisinden 3–20 puan yukarıdadır. 500 ve 1.600 blokta not iki düzeydir: en kötü %5 10–28 puan aşağıdadır (görev dosyasının durma koşulu).
- **Neden bitirme kararıdır** (`data/scripts/levels_gostop.py`, eğitimsiz). Model her görüşte ilk okumadan sonra biter (tur 1,00; B-21). Bitirme kapatılınca, model kendi istekleri bitene dek sürer: test en kötü %5 500 blokta %93,0, 1.600 blokta %89,6 (eskisi %83,9 ve %85,9); okunan üçgen %28,6 ve %22,5; tur 2,7–2,9.
- **Görmediği boy** (kayıtlı 6.400 ve 25.600 blok, eğitime girmez; eski modelin sayıları aynı araçla). Yeni model az okur ve kaçırır; eski model çok okur, kaçırmaz.

| | 6.400: okunan alan (en kötü %5) | okunan üçgen | satır | 25.600: okunan alan (en kötü %5) | okunan üçgen | satır |
|---|---|---:|---:|---|---:|---:|
| Yeni | %89,0 (%56,1) | %2,2 | 2.246 | %81,3 (%30,2) | %2,7 | 11.075 |
| Yeni, bitirmesiz | %94,7 (%66,0) | %2,4 | 2.380 | %84,1 (%50,9) | %2,7 | 11.135 |
| `gorunen-w03-s1` | %98,9 (%77,0) | %20,5 | – | %100 (%99,98) | %52,1 | – |

- **Boyu taşımaz.** Okunan pay boyla düşer (1.600 blokta %21, 25.600'de %2,7); 25.600 blokta görüş başına satır ortalama 11.075 (en çok 26.394). En kötü %5'in görüşleri sokak bakışlarıdır: uzaktaki görünen yüzlerin grupları açılmaz (T3.4u'nun girdisi).
- **Z-buffer ölçüsü** (K135; `okuyan-model-cikarim.md` "9."). Aynı 6.400 ve 25.600 bloklu şehirlerde (30'ar görüş) kimlik görüntüsünün payı tet kamerasının doğru alanından ortalama < 0,0001, en çok 0,0001 ayrılır.
- **Eşlik** (`--levels-parity models/kat-w01-s7`): 360 test görüşünün hepsinde okuma, açma ve liste PyTorch'unkidir; logit farkı en çok 8,5·10⁻⁵.

**Bitirmesiz model** `kat-w01-s7-g` (Claude'un kararı, K122; B-21): `kat-w01-s7`'den `--load --no-stop`, 4 tur, tohum 8, öğrenme hızı 2·10⁻⁴, öbür ayarlar aynı; 2.827 s. Görüş, model ne açıp ne yeni okuyunca ya da turlar (düzey + 2) bitince biter. Günlük `data/logs/okuyan-kat-w01-s7-g.log`. Bugünkü en iyi çok düzeyli modeldir (`models/kat-w01-s7-g`).

| Okunan alanın en kötü %5'i: yeni / `gorunen-w03-s1` | `city100` | `city300` | `city500` | `city1600` | `clutter` | `clutter200` |
|---|---|---|---|---|---|---|
| Test | %90,0 / %71,2 | %97,7 / %92,1 | %92,6 / %83,9 | %86,1 / %85,9 | %98,5 / %92,3 | %97,6 / %90,4 |
| Taze | %94,6 / %75,1 | %97,4 / %86,2 | %93,7 / %92,0 | %90,7 / %90,2 | %92,4 / %78,1 | %94,0 / %88,6 |
| Okunan üçgen, test | %48,2 | %41,8 | %28,6 | %22,2 | %34,8 | %29,6 |
| Okunanın görünene oranı (ortanca), test | 10,6 | 10,3 | 4,9 | 4,8 | 6,1 | 7,5 |
| Tur, test | 2,03 | 2,29 | 3,01 | 2,88 | 2,69 | 3,45 |

- **Her hücrede eskisinin üstünde ya da eşit.** Durma koşulu kalkar.
- **İlk basamak bütün hücrelerde birlikte tutar** (K73; tek eşik 0,0241, taze sahnelerde K79'un gruplarıyla): test en kötü %5 100 blokta %77,1, 300'de %96,8, 500'de %92,1, 1.600'de %85,5, 32 cisimde %94,5, 200 cisimde %89,1 (eşik ≥ %75). İkinci basamak tutmaz. Eski modelde ortak basamak yoktu; hücre başına eşikle tutuyordu.
- **Görmediği boy:** 6.400 blokta okunan alan %94,0 (en kötü %5 %58,4), okunan üçgen %1,5, satır ortalama 1.691; 25.600 blokta %84,0 (%52,4), %2,6, satır 10.995 (en çok 26.879). En kötü görüşler sokak bakışlarıdır. Satır 16 kat üçgende ~4 kat artar: doğrusal değildir.
- **Bedeli turdur.** Tur 1,0'dan 2,0–3,5'e çıkar; satırların her turda geçişi sorgunun süresini artırır.
- **Eşlik** (`--levels-parity models/kat-w01-s7-g`): 360/360 görüş aynı; logit farkı en çok 1,4·10⁻⁴; sorgu ortanca 21–66 ms (CPU'nun sürdüğü turlarla; `okuyan-model-cikarim.md` "9.").
