# Ayrık, zeminli şehir

Tür S (K55; T1.30). Ayrık şehrin nesneleri ve altlarında, hiçbirine değmeyen tek parça bir zemin. Şehrin öbür düzenleri `olcum-tabani.md` "1."de sayılır.

## 1. Düzen

- **Ad.** Çekirdekte `CityLayout::ApartFloor`, kodu 5, adı `apart-floor` (`rust/tetra/src/scenes/city.rs`). Şehir panelinde "ayrık, zeminli", komut satırında `--layout apart-floor`.
- **Nesneler.** Zemin nesne 0'dır. Ardından ayrık şehrin nesneleri bit düzeyinde aynı sayılarla gelir: rastgele sayılar ayrık düzenin kodundan üretilir (`CityLayout::objects_like`). Kimlikleri ayrık şehrinkinden bir fazladır.
- **Zemin.** Zeminli şehrin zemininin boyunda bir kutudur: parsellerin ızgarası kadar geniş, `FLOOR` = 1 kalın, 12 üçgen. Üstü z = −`FLOOR_GAP` = −0,01'dedir; nesneler z = 0'da durur. Karolu ya da ızgaralı değildir ("3.").
- **Sıra.** Zemin önce gelir. Yarık kipinde iki nesne kesişince kimliği büyük olan yarığı alır (`rust/tetra/src/world/gap.rs` "The order"): zemine giren kutu yarıklı olur, zemin bütün kalır.

## 2. Mesafe

- **Yarık ve zarf yalnız kesişmede açılır.** Bir nesne, kendinden önceki bir nesne onu keserse tutulur (`world/gap.rs` `holds`, `intersect::crosses`); temas ve yakınlık tutmaz. Kabuğun duvarları kutuları değen nesnelerdir (`walls_of`). Zeminin kutusu z = −0,01'de biter ve hiçbir nesnenin kutusuna değmez. Bu yüzden zarfın genişliği mesafeye alt sınır koymaz: w = 0,1 > 0,01'de de dinlenen şehirde yarıklı nesne yoktur (`rust/tetra/tests/gap.rs` `the_floor_of_an_apart_city_holds_nothing_until_a_box_crosses_it`).
- **Bileşen.** Kutuları en çok `COMPONENT_GAP` = 2⁸ ızgara birimi uzak nesneler komşudur (`intersect/parts.rs`); 200 kutuda bu ~7·10⁻⁸ dünya birimidir (hesap). Zemin kendi bileşenidir: adımda yalnız taşınan kutu etkilenir (`rust/tetra/tests/local.rs` `city_steps_are_local_and_the_rebuild_s`).
- **Izgara.** Sahnenin en uzun kenarı 2²³ girdi adımıdır (`grid.rs`, K14): bir adım 200 kutuda 1,8·10⁻⁵, 1.600 kutuda 4,8·10⁻⁵ dünya birimidir (hesap). 0,01, 1.600 kutuda ~210 adımdır; test 2⁷ adımdan fazlasını ister (`scenes/city.rs`). Adım şehrin kenarıyla büyür; Faz 2'de mesafeye yeniden bakılır.
- **Ölçüm** (T1.30; release, 200 kutu, tohum 1, iki üçgenli zemin, toplu yükleme). Mesafe 10⁻⁴ ile 1 arasında: yükleme 52–55 ms, 11.283–11.345 tet, tek kutunun adımı 0,54–0,60 ms; yarık kapalı ve zarflı (w = 0,1) aynı. Hiçbir nesne ağ dışı ya da yarıklı değildir, L2 temizdir.
- **Neden 0,01.** Görüntüde zemine oturur, ızgarada geniştir. Bedeli: 0,01'den fazla inen ya da eğilen kutu zemini keser ("4.").

## 3. Zeminin üçgenleri

- **Parsel ızgarası denendi** (T1.30). Üstü ve altı parsel başına iki, yanları parsel kenarı başına iki üçgen: 200 kutuda 956, 1.600 kutuda 6.720 üçgen. Amaç bölgesel hareketi kolaylaştırmaktı.
- **Çekirdek ızgarayı yüz olarak tutmaz.** Aynı düzlemde, aynı yöne bakan, kenar komşusu üçgenler tek yüzdür (`rust/tetra/src/surface.rs` `SurfaceFacet`). Izgaranın kenarları kısıt değildir; ağa yalnız parsel köşelerinde nokta girer. Kesişmede düzlemdeş yüzler bütün olarak döşenir (`intersect/patch.rs`).
- **Ölçüm** (`--measure-core 200 --view-threads 10 --layout <düzen> --gap off`; ızgaralı zemin aynı düzenin geçici kodu; tek koşu, görüşte üç görüşün en iyisi).

| 200 kutu | Ayrık | İki üçgenli zemin | Parsel ızgarası | Zeminli |
|---|---|---|---|---|
| Üçgen / tet | 2.400 / 11.238 | 2.412 / 11.345 | 3.356 / 14.385 | 2.412 / 12.781 |
| Toplu yükleme | 54 ms | 52 ms | 60 ms | 153 ms |
| Tek kutunun adımı, ortanca | 0,75 ms | 0,81 ms | 0,80 ms | 126 ms |
| Yayılmış 200 kutu bir karede, tek dünya | 122 ms | 135 ms | 182 ms | 411 ms |
| Aynısı 4 hücrede (kazanç) | 24 ms (5,1) | 30 ms (4,5) | 75 ms (2,4) | 581 ms (0,7) |
| Yukarıdan görüş, 10 işçi | 29 ms | 66 ms | 50 ms | 54 ms |

- **1.600 kutu** (geçici deneme; yayılmış 20 kutunun 200 adımı, iki koşu). Tek kutunun adımı ortancada aynıdır (0,58–0,65 ms); ızgarada kuyruk kısadır (p90 1,01–1,03 ms'ye karşı 1,24–1,42). Izgarada yükleme 0,53'ten 0,65 s'ye, tet 93.341'den 115.597'ye çıkar.
- **Karar** (K55): iki üçgen. Izgara çok kutunun adımını ve hücreleri yavaşlatır, kesişmeyi hızlandırmaz ("4.").
- **Yukarıdan görüş** zeminli şehirden yavaştır (66'ya karşı 54 ms). Neden (tahmin): zeminin üstü kutuların gölgeleriyle tek büyük yüzdür; zeminli şehirde temaslar onu böler (B-2'nin büyük yüz payı).

## 4. Kesişme

- **Zarfla** (w = 0,1) zemine 0,3 giren kutu yarıklı olur, zemin bütün kalır; adım ~1 ms'dir (200 ve 1.600 kutu, iki zeminde de).
- **Yarık kapalıyken** zemine giren kutunun adımı saniyeler, 1.600 kutuda dakikalar sürer (B-16).

## 5. Açık noktalar

- B-16: yarık kapalıyken zemine giren kutu.
- Zemin her hücrededir: kutusu bütün alt kutulara değer. 4 hücrede yayılmış 200 kutunun adımı ayrık şehirde 24, burada 30 ms'dir ("3.").
- Şehir panelinin seçeneğinin pencerede elle denenmesi beklenir.
