# Zarfın çok çekirdeğe alınması: compute shader araştırması

Tür A (K4, K6, K8, K33; B-1). Araştırma: kesişen gövdelerin zarflı yarık sınırı (`rust/tetra/src/intersect/envelope.rs`) çok çekirdekle hızlandırılabilir mi, bunun için hesap gölgelendiricisi (compute shader) kullanılabilir mi. Kullanıcının isteğiyle yapıldı (2026-11-13). Sayılar K3'ün makinesinde, yerel release derlemede, 2026-11-13'te ölçüldü; ölçülmeyen her sayının yanında "hesap" ya da "tahmin" yazar. Sonucu K33'tedir: önerilerin (2)–(4)'ü T1.17–T1.19'dur (`zarf-hizi.md` "5."); (2) uygulandı ("6.1").

## 1. Kısa cevap ve tespitler

Compute shader bu makinede çalışır ve hızlıdır, ama zarflı adımın ona uyan kısmı küçüktür ve GPU'nun cevabı kesin karara giremez. Zarfın çok çekirdeğe giden yolu CPU iş parçacıklarıdır. Öneriler "10."dadır; karar K33'tür.

| No | Tespit | Dayanak | Bölüm |
|---|---|---|---|
| 1 | Zarflı adımın %44–81'i ağ yazımıdır (köşe silme ve yerleşme): kesin yüklemli, sıra bağımlı, tek yazarlı | Ölçüldü | "3." |
| 2 | Saf işlev (kurma, karşılaştırmanın kurması) adımın %12–54'üdür; yarıyı yalnız dar zarfta bulur | Ölçüldü | "3." |
| 3 | Compute shader'a biçimce uyan tek parça satır aralıklarıdır: adımın %1–9'u | Hesap | "3.", "5." |
| 4 | Sınır evresi adımın %3–37'sidir; satır sayısıyla büyür, çıktısı büyümez | Ölçüldü | "3." |
| 5 | Bir gidiş-dönüş Vulkan'da 0,09 ms, Direct3D 12'de 0,13 ms'den başlar; büyük işte süre taşımadır | Ölçüldü | "4.2" |
| 6 | Satır çekirdeğinde GPU tek iş parçacığını ~3 bin, 6 iş parçacığını 6–60 bin satırda geçer | Ölçüldü (rastgele veri) | "4.2" |
| 7 | f64 yalnız Vulkan'da, i64 Vulkan'da ve DXC'li Direct3D 12'de vardır; 128 bit tamsayı yoktur | Ölçüldü | "4.1" |
| 8 | GPU'da f64, f32'den ~18 kat yavaştır | Ölçüldü | "4.3" |
| 9 | GPU'nun kayan nokta sonuçları CPU'nunkiyle bit düzeyinde aynı değildir: sınırlar satırların üçte birinde, aralık milyonda 1–2'sinde ayrılır | Ölçüldü | "4.4" |
| 10 | Direct3D 12'nin FXC yolunda aynı gölgelendirici satırların %26'sında yanlış tamsayı verir; derleyiciyi ortam seçer | Ölçüldü | "4.4"; B-1 |
| 11 | Bir karenin kabukları 6 iş parçacığında 4,5–4,9 kat hızlı kurulur; iş parçacığı sayısı sonucu değiştirmez. Uygulamada 10 iş parçacığında 6,7 kat (T1.17) | Ölçüldü | "6.", "6.1" |
| 12 | Bir milisaniyenin altındaki iş iş parçacıklarına bölünmez: uyuyan işçiyi uyandırmak 0,03–0,3 ms'dir | Ölçüldü | "4.2" |
| 13 | Yüzeyler iş parçacıkları arasında paylaşılamıyordu (`Rc`, `OnceCell`); K21 ile paylaşılır (`Arc`, `OnceLock`) | Kod | "6." |
| 14 | 200 kabuklu karede GPU 1,03–1,07 kat, kurmanın 6 iş parçacığı 1,2–1,6 kat kazandırır; kareyi ağ yazımı belirler. Uygulamada 1,24 kat (T1.17) | Hesap; uygulama ölçüldü | "7.", "6.1" |
| 15 | Kazanç bildiren GPU çalışmaları toplu iştir; artımlı, kısıtlı, kesin bir tet ağı güncellemesinin GPU örneği bulunmadı | Özetler | "8." |

## 2. Zarflı adımın yapısı

Kod: `rust/tetra/src/world/gap.rs` (`gap_before`, `gap_after`), `rust/tetra/src/intersect/envelope.rs` (`enveloped`).

| Evre | Kod | Ağa etkisi | İş birimi |
|---|---|---|---|
| Tutma: hangi nesne yarıklıdır | `holds`, `crosses` | Okumaz | Nesne çifti |
| Değişmeyen kabuk: komşunun kabuğu kurulur, ağdakiyle karşılaştırılır | `shells_after` | Okumaz; saf işlev | Kabuk |
| Silme: eskiyen kabuklar ağdan çıkar | `gap_lift`, `unplace` | Yazar | Köşe, sırayla |
| Kurma: yeni kabuk | `enveloped` | Dokunmaz; saf işlev | Kabuk; içinde kesilen üçgen |
| Yerleşme: kabuk açık nesne olarak ağa girer | `gap_place`, `place_open` | Yazar | Köşe ve kısıt, sırayla |

- **Kurmanın evreleri** (`EnvelopePhase`). *Arama:* kesilen üçgenin yakınındaki duvar parçaları (kutu ağacı sorgusu, `within`), çift başına ayırıcı eksenler (`Facing::new`), satır başına değen hücre aralığı (`Facing::rows`). *Sınır:* aralıklardan birim adımlar, zincir, doğrudaş adımların birleşmesi (`row_steps`, `chain`, `straighten`). Sonra kirişler, üçgenleme, birleştirme.
- **Sayılar.** Izgara koordinatları 2^41'in, eksenler 2^82'nin, izdüşümler 2^125'in altındadır: kararlar i128'dedir. f64, hata sınırı kanıtlı bir süzgeçtir; karar veremediği yerde i128'e düşülür. Kafes koordinatları küçük tamsayılardır (en çok 2^16).
- **Kabuklar birbirinden bağımsızdır.** Bir kabuk, nesnenin ve duvarlarının pozlanmış bütün yüzeylerinin ve w'nin işlevidir; başka kabuğa bağlı değildir. Bir karenin kabukları yan yana kurulabilir.
- **Tek bağ.** Bir kabuk ağa yerleşemezse sonraki kabukların duvar kümesi değişir (`gap_after`'daki duvar kuralı). Seyrektir; o kabuklar yeniden kurulur ("6.1").
- **Tek adımda** bir kabuk kurulur (sıkışık şehirde komşuların karşılaştırmasıyla 2,75): tek gövdenin adımında paralel birim azdır.

## 3. Adımın içi (ölçüm)

`the_envelope_base_measurement` (`TETRA_CASES=sunk-tiles,sunk,cylinder,crowded`); durumlar ve yöntem testin içindedir (`rust/tetra/tests/envelope.rs`). Adım başına ortalama, ms; w = kenar / 2^d, d = 4 / 6 / 8.

| Durum | Adım | Silme | Yerleşme | Kurma | Tutma ve karşılaştırma |
|---|---|---|---|---|---|
| Karolu şehir | 0,96 / 1,36 / 2,08 | 0,41 / 0,51 / 0,52 | 0,29 / 0,40 / 0,41 | 0,13 / 0,30 / 0,99 | 0,04 |
| Tek parça zemin | 1,06 / 1,78 / 2,42 | 0,51 / 0,77 / 0,75 | 0,33 / 0,55 / 0,55 | 0,13 / 0,30 / 0,99 | 0,001 |
| Silindir | 5,55 / 9,29 / 16,1 | 2,62 / 4,76 / 8,17 | 1,62 / 2,72 / 4,18 | 0,72 / 1,10 / 2,99 | 0,002 |
| Sıkışık şehir | 1,90 / 2,67 / 3,75 | 1,14 / 1,48 / 1,25 | 0,38 / 0,42 / 0,40 | 0,12 / 0,23 / 0,69 | 0,23 / 0,45 / 1,32 |

Kurmanın içi, kurma başına ms:

| Durum | Arama | Sınır | Kiriş, üçgenleme, birleştirme | Satır |
|---|---|---|---|---|
| Karolu şehir | 0,07 / 0,08 / 0,19 | 0,04 / 0,20 / 0,74 | 0,02 / 0,03 / 0,06 | 638 / 1.573 / 6.200 |
| Silindir | 0,40 / 0,38 / 0,67 | 0,16 / 0,48 / 1,88 | 0,24 / 0,37 / 0,81 | 1.584 / 4.015 / 13.743 |
| Sıkışık şehir | 0,05 / 0,06 / 0,14 | 0,04 / 0,13 / 0,50 | 0,03 / 0,03 / 0,05 | 321 / 1.257 / 5.001 |

- **Ağ yazımı** (silme ve yerleşme) adımın %44–81'idir: karolu şehirde %73 / %67 / %45, silindirde %76–81.
- **Saf işlev** (kurma ve karşılaştırmanın kurması) adımın %12–54'üdür; yarıyı yalnız dar zarfta (d = 8) bulur.
- **Arama** adımın %4–11'idir. İçindeki satır döngüsü satır başına ~25 ns'dir (hesap: d = 6 ile 8'in farkından); kalanı çift başına ~4,5 µs'lik hazırlıktır (ağaç sorgusu, i128 eksenler).
- **Sınır** adımın %3–37'sidir ve satır sayısıyla büyür. Çıktısı büyümez: karolu şehirde 6.200 satırdan 56 köşe çıkar. T1.18a sınırı aynı çıktıyla 2,3–2,6 kat kısalttı (`zarf-siniri.md` "2.").

## 4. Compute shader bu makinede

Araç görüntüleyicinin grafik katmanıdır: wgpu 30.0.2, gölgelendirici WGSL (K6); yeni bağımlılık gerekmez. Ölçüm `rust/tetra-viewer/examples/compute_probe.rs`'tedir ("11."). GPU RTX 3060'tır (sürücü 616.92).

### 4.1 Sayı türleri

| Tür | Vulkan | Direct3D 12, FXC | Direct3D 12, DXC |
|---|---|---|---|
| f32, i32, u32 | Var | Var | Var |
| f64 | Var | Yok | Yok |
| i64, u64 | Var | Yok | Var |
| 128 bit tamsayı | Yok | Yok | Yok |

- Bağdaştırıcının bildirdiğidir (ölçüldü). f64 ve i64, wgpu'nun yalnız yerel hedefte bulunan isteğe bağlı özellikleridir (`wgpu-types` `SHADER_F64`, `SHADER_INT64`).
- Direct3D 12'de derleyiciyi wgpu ortama göre seçer: gömülü DXC (`static-dxc` özelliği; bizde kapalı), `PATH`'teki `dxcompiler.dll`, yoksa eski derleyici FXC (B-1). Bu makinede olağan ortamda FXC çalışır; DXC sütunu Windows SDK'nın derleyicisi `PATH`'e eklenerek ölçüldü. f64 o arka uçta hiç yoktur.
- Zarfın kesin kararı (i128) hiçbir arka uçta doğrudan yazılamaz; 32 bitlik basamaklarla elle kurulması gerekir.

### 4.2 Gidiş-dönüş

Çekirdek: satır başına 24 eksen, her eksen satırın aralığını iki yandan sınırlar (`Facing::rows`'un iç döngüsü); veriler rastgeledir. GPU'da kare başına eksenler ve satırlar yüklenir, çekirdek koşar, sonuç eşlenen tampona kopyalanır ve geri okunur (satır başına 16 bayt gider, 16 bayt döner). CPU'da işçiler kareler arasında yaşar ve kare başlarken uyur. Direct3D 12 sütunu FXC'yledir; DXC ile süreler aynı düzeydedir (0,14–16,9 ms). Ortanca, ms.

| Satır | CPU, 1 iş parçacığı | CPU, 6 | CPU, 12 | GPU, Vulkan | GPU, Direct3D 12 |
|---|---|---|---|---|---|
| 64 | 0,002 | 0,04 | 0,03 | 0,09 | 0,13 |
| 1.536 | 0,06 | 0,08–0,11 | 0,05 | 0,10 | 0,14 |
| 6.144 | 0,23 | 0,12–0,35 | 0,09 | 0,11 | 0,16 |
| 61.440 | 2,3 | 0,73 | 0,60–0,65 | 0,32 | 0,37 |
| 245.760 | 9,2 | 2,2 | 2,1 | 1,0 | 1,1 |
| 1.000.192 | 37,5 | 7,1 | 6,6 | 3,9 | 4,4–4,8 |
| 4.000.000 | 150 | 28–32 | 26 | 15,5 | 16,4 |

- **Taban.** Boş sayılacak işte gidiş-dönüş Vulkan'da 0,09 ms, Direct3D 12'de 0,13 ms'dir. `paralellik.md`'nin "0,1–1 ms" tahmininin alt ucudur.
- **Büyük işte süre taşımadır.** Bir milyon satırda 3,9 ms'nin 1,6'sı yükleme, 0,6'sı geri okumadır; hesap bekleyişin (1,7 ms) bir kısmıdır.
- **Eşik.** GPU tek iş parçacığını ~3 bin satırda, 6 iş parçacığını 6–60 bin satır arasında geçer; bir milyon satırda 6 iş parçacığının 1,8 katı hızlıdır.
- **Uyandırma.** Uyuyan işçilerle 0,23 ms'lik iş 6 iş parçacığında ortanca 0,12–0,35 ms sürer (en iyisi 0,06–0,08): bir milisaniyenin altındaki iş iş parçacıklarına bölünmez.
- **CPU çekirdeği** satır başına 37 ns'dir; çekirdeğin kendi döngüsünden (~25 ns, erken çıkışlı) yavaştır. Karşılaştırma CPU'nun aleyhinedir.

### 4.3 Aritmetiğin hızı

Aynı çekirdek satır başına 64 kez, bir milyon satırda (taşıma küçük pay kalır):

| Yer | Süre |
|---|---|
| CPU, f64, 1 iş parçacığı | 2.124 ms |
| CPU, f64, 12 iş parçacığı | 369 ms |
| GPU, f32 (Vulkan / Direct3D 12) | 15 / 13 ms |
| GPU, f64 (Vulkan) | 238 ms |

- GPU'da f64, f32'den ~18 kat yavaştır. CPU'nun süzgeciyle aynı genişlikte (f64) çalışan GPU, 12 iş parçacığının yalnız 1,5 katı hızlıdır.
- f32 bu çekirdeğe yeter: kafes koordinatları küçüktür ve hata sınırı δ < 1/4 kalır (hesap: n = 2^16'ya kadar, |q| < 7 için). Sayı genişliği burada engel değildir; engel "4.4"tür.

### 4.4 Sonuçların aynılığı

GPU'nun sonucu CPU'nun aynı aritmetikteki (f32) sonucuyla karşılaştırıldı.

| Karşılaştırma | Vulkan | Direct3D 12, FXC | Direct3D 12, DXC |
|---|---|---|---|
| Dört sınırı bit düzeyinde aynı olan satır | %67 | %67 | %67 |
| Aralığı (tamsayılar) aynı olan satır | Milyonda 1–2'si dışında hepsi | %74 | Milyonda 1–2'si dışında hepsi |
| f64 çekirdekte aralığı aynı olan satır | Bir milyonun hepsi | — | — |

- **Yuvarlama başkadır.** Satırların üçte birinde sınırlar son basamakta ayrılır; tamsayı sınırına denk gelince aralık da ayrılır. Gölgelendirici derleyicisi çarpma ile çıkarmayı kaynaştırabilir ve işlemleri cebirsel özdeşliklerle yeniden düzenleyebilir; Vulkan şartnamesi buna izin verir (bilinen).
- **Direct3D 12'nin FXC yolunda tamsayılar yanlıştır** (B-1). Aynı WGSL, satırların %26'sında `ceil` ve `floor`'un sonucu yerine yuvarlanmamış değerin tamsayısını verdi (108,28 için 109 yerine 108). İki işlev tek başına doğru çalışır; fark çekirdeğin içinde çıkar. DXC ile sonuç Vulkan'dakidir. Hangi derleyicinin çalışacağını ortam belirler.
- **Kanıt taşınmaz.** CPU'daki süzgecin hata sınırı, her işlemin IEEE kuralıyla yuvarlandığına dayanan bir kanıttır (Rust bunu güvence eder). GPU'da bu güvence yoktur: sınır kanıt olmaz, aralık ipucu olur.
- **İpucunun bedeli.** İpucu olan aralığın iki ucu CPU'da bütün hücre sınamasıyla doğrulanmalıdır (i128, `Facing::meets`): satır başına 2–4 sınama, aramanın kendisinden pahalıdır (tahmin).

### 4.5 Ölçülmeyenler

- Çizim sürerken gecikme: ölçümde GPU boştaydı; uygulamada kuyruk çizim karesiyle paylaşılır.
- Başka GPU ve sürücüler.

## 5. Zarfın evreleri compute shader'a uyar mı

| Evre | Adımdaki payı | Uyar mı | Neden |
|---|---|---|---|
| Tutma ve karşılaştırma | %0–4; sıkışık şehirde %12–35 | Hayır | Payı karşılaştırmanın kurmasıdır: aşağıdaki evreler |
| Arama: yakın parçalar, eksenler | %2–7 (hesap) | Hayır | Ağaç sorgusu işaretçi izler; eksenler i128'dir |
| Arama: satır aralıkları | %1–9 (hesap) | Biçimi uyar, kazancı yoktur | Bir kabukta CPU 0,01–0,34 ms, gidiş-dönüş en az 0,09 ms; sonuç ipucudur ("4.4") |
| Sınır | %3–37 | Hayır | Değişken boylu çıktı, sıralama, zincirin izlenmesi |
| Kiriş, üçgenleme, birleştirme | %2–5 | Hayır | Sıralı; yan sınamaları kesin |
| Silme ve yerleşme | %44–81 | Hayır | Tek yazarlı ağ, sıra bağımlı işlemler, 128 bit ve üstü yüklemler; yuva sırası ağ özetine girer (K4) |

- **Uyan tek parça satır aralıklarıdır** ve adımın en çok %9'udur. Tümüyle bedavaya gelse adım en çok 1,1 kat hızlanır.
- **Çok kabuklu karede** satırlar toplanır (200 kabukta 0,3–1,2 milyon) ve GPU CPU'yu geçer; kazanç yine o paydır ("7.").

## 6. CPU iş parçacıkları: kabuk kurma (ölçüm)

`the_builds_on_threads` (`rust/tetra/tests/envelope.rs`): bir sahnenin bütün kabukları, her biri dünyanın saydığı duvarlarına karşı, iş parçacıklarına paylaştırılarak kurulur. Her iş parçacığı sahneyi kendisi yükler (yüzeyler iş parçacığı değiştiremez, `paralellik.md` "4."); kare son iş parçacığı bitince biter. İki koşunun aralığı, ms.

| Sahne | d | Kabuk | 1 iş parçacığı | 2 | 4 | 6 | 12 | Hızlanma, 6 | Hızlanma, 12 |
|---|---|---|---|---|---|---|---|---|---|
| Karolu şehir | 4 | 200 | 20,7 | 10,5 | 5,6–5,8 | 3,7–6,2 | 3,2–4,4 | 3,3–5,6 | 4,7–6,4 |
| | 6 | 200 | 58 | 30 | 16 | 12,0–12,9 | 9,3–10,2 | 4,5–4,9 | 5,7–6,2 |
| | 8 | 200 | 202 | 102 | 56 | 43 | 37 | 4,6–4,7 | 5,4–5,5 |
| Sıkışık şehir | 4 | 32 | 3,2 | 1,6 | 0,9–1,1 | 0,7–0,8 | 0,6–1,0 | 4,2–4,5 | 3,1–5,4 |
| | 6 | 32 | 7,0 | 3,6–4,4 | 1,9 | 1,8–1,9 | 1,2 | 3,7–4,0 | 5,7–5,9 |
| | 8 | 32 | 23,8 | 12,4 | 6,5 | 5,7–6,0 | 3,8–3,9 | 3,9–4,2 | 6,1–6,4 |

- **Kazanç.** On milisaniyeyi aşan karede 6 iş parçacığı 4,5–4,9 kat, 12 iş parçacığı 5,4–6,2 kat hızlandırır. `paralellik.md` P2'nin kabuk kurma için tahmini (4–5 kat) tuttu.
- **Küçük karede oynar.** Birkaç milisaniyelik karede koşudan koşuya 3,1–6,4 kat.
- **Sonuç aynıdır.** Her iş parçacığı aynı kabukları kurar (test sayıları karşılaştırır); kabuk saf işlev olduğundan iş parçacığı sayısı ağı değiştirmez (K4).
- **Engel.** Yüzeyler `Rc<Surface>` ile paylaşılır ve kutu ağacını, dış çizgilerini `OnceCell`'de saklar (`rust/tetra/src/surface.rs`): iş parçacıkları arasında paylaşılamaz. Ölçüm bunu her iş parçacığına kendi dünyasını yükleterek aştı; uygulamada paylaşımın iş parçacığına uygun hâle gelmesi gerekiyordu. K21 ile yüzeyler `Arc<Surface>`, önbellekleri `OnceLock`'tur (T1.7a0).

### 6.1 Uygulama (T1.17)

Kod: `rust/tetra/src/world/gap.rs` (`ShellJob`, `ShellWork`, `World::set_shell_work`), `rust/tetra-viewer/src/pool.rs` (`ShellThreads`, `Pool::lend`, `Pool::share`).

- **Çekirdek birimleri dışarı verir.** `gap_after` önce değişikliğin bütün kabuklarını kurar, sonra onları sırayla, tek elden yerleştirir. Kurulumlar bir iş olarak (`ShellJob`) dünyanın `ShellWork`'üne verilir; sonuçlar birim sırasıyla döner. Çekirdek iş parçacığı açmaz; `ShellWork`'ü olmayan dünya kabukları kendi iş parçacığında kurar. `gap_before`'un karşılaştırma için kurduğu komşu kabuklar da birimdir.
- **Duvarların öngörüsü.** Her kabuk, kendinden önceki kabukların hepsi yerleşmiş sayılarak kurulur. Sırası gelince duvarları eski kuralla yeniden bulunur. Kurulduğu duvarlar değilse (önündeki komşu bir kabuk yerleşemedi) kabuk orada, sırayla yeniden kurulur; yerleşemeyen kabuğun sonraki denemeleri de öyle. Kabuk girdisinin saf işlevi olduğundan sonuç bit düzeyinde sıralı kurmanınkidir (K4).
- **Havuz.** Görüntüleyicide dünyaların ve hücre dünyalarının kabuklarını görüşün havuzu kurar (`ShellThreads`; dünya havuzu yaşatmaz). Tek dünyanın kabukları kendi turunda koşar (`Pool::map`), en büyük önce (`ShellJob::weight`: nesnenin ve duvarlarının üçgenleri).
- **İç içe iş.** Hücrenin kabukları hücrelerin turundayken kurulur. Hücre onları turun boştaki iş parçacıklarına ödünç verir (`Pool::lend`).
  - Kendi birimlerini kendisi de alır; kalanları biterken başka ödünçlerin birimlerini yapar.
  - Payını bitirip turdan çıkan işçi ve turun sonunu bekleyen çekirdek iş parçacığı da ödünç birimleri alır.
  - İş yalnız havuzun iş parçacıklarında koşar: aynı anda en çok havuz kadar iş parçacığı çalışır (K26). Ödünç verilmeyen turun sonu öncekiyle aynıdır.
- **Küçük iş bölünmez.** `SHELLS_APART` = 4 kabuktan azı çağıran iş parçacığında kurulur (sayım, K4). Tek gövdenin adımında kabuk 1–3'tür.

**Ölçüm** (`--measure-shells`, 10 iş parçacığı, bir koşu, önce ve sonra aynı komut; 6 adımın ortancası, ms). Standart sahne 200 kutu, w = 0,1; genel sahne `Clutter::MEASURED`. Kurma ve tutma evreleri tek dünyada adım başına ortalamadır.

| Sahne | Hücre | Tek gövde, önce / sonra | Kare, önce / sonra | Kurma, önce / sonra | Tutma ve karşılaştırma, önce / sonra |
|---|---|---|---|---|---|
| Standart, k = 200 yayılmış | 1 | 2,04 / 1,79 | 349,2 / 281,6 | 78,85 / 11,85 | 0,37 / 0,41 |
| Standart, k = 200 yayılmış | 4 (2×2) | 1,52 / 1,62 | 60,1 / 52,5 | – | – |
| Genel, k = 50 yürüyüş | 1 | 7,90 / 7,87 | 1.419 / 1.366 | 32,43 / 6,09 | 21,12 / 7,19 |
| Genel, k = 50 yürüyüş | 4 (2×2) | 8,67 / 8,54 | 1.517 / 1.473 | – | – |

- **Kurma** standart sahnede 6,7, genel sahnede 5,3 kat kısalır; karşılaştırma genel sahnede 2,9 kat.
- **Kare** tek dünyada 1,24, 4 hücrede 1,14 kat; genel sahnede 1,04 ve 1,03 kat. Kareyi ağ yazımı belirler ("7."): genel sahnede kurma önce de karenin %2'siydi.
- **Tek gövde** değişmez: 4 hücrede +0,10 ms, tek dünyada −0,25 ms (koşudan koşuya oynama bu düzeydedir); kabuklar bölünmez.
- **İlk tasarım.** Boştaki iş parçacıkları turun son birimini turda bekliyordu: 4 hücrede tek gövdenin adımı 1,86 ms oldu (bir koşu). Bugünkü tasarım onları turdan çıkarır.

## 7. Bir karenin hesabı

Karolu şehrin 200 kutusu aynı karede adım atarsa (hesap: adım başına sürelerin toplamı; "3.", "6."):

| | d = 6 | d = 8 |
|---|---|---|
| Bugün, tek iş parçacığı | 272 ms | 416 ms |
| İçinde: ağ yazımı / kurma / kalan | 182 / 60 / 30 ms | 186 / 198 / 32 ms |
| Satır aralıkları GPU'da | ~265 ms (1,03 kat) | ~390 ms (1,07 kat) |
| Kurma 6 iş parçacığında | ~224 ms (1,2 kat) | ~261 ms (1,6 kat) |
| Ayrıca ağ yazımı 2–3 kat (P3, tahmin) | ~105–135 ms | ~135–170 ms |

- Kare bütçesi 50 ms'dir (K7): tek iş parçacığı karolu şehirde karede 24–52 zarflı adım atar.
- Bütçeyi belirleyen ağ yazımıdır; kurmanın paralelliği onu aşamaz. Compute shader'ın katkısı gürültü düzeyindedir.
- **Ölçülen** (T1.17; "6.1"): gömülü şehirde (w = 0,1) 200 kutunun karesi 10 iş parçacığında 349'dan 282 ms'ye iner (1,24 kat).

## 8. Literatür

Yalnız özetler ve proje sayfaları okundu.

- **Toplu Delaunay.** gDel3D (Cao, Nanjappa, Gao, Tan, I3D 2014): noktalar GPU'da eklenir ve çevrilir, kalan hatalar CPU'da yıldız yaymayla onarılır; CGAL'e göre 6–10 kat. Kısıtsızdır, CUDA'dır, yüz binlerce–milyonlarca nokta içindir.
- **Kısıtlı incelme.** Chen ve Tan, "Computing Three-dimensional Constrained Delaunay Refinement Using the GPU" (2019): toplu ağ üretimidir, artımlı güncelleme değildir.
- **Kesin yüklemler.** Menezes ve diğerleri, "Fast Parallel Evaluation of Exact Geometric Predicates on GPUs" (CAD 2022): GPU'da aralık aritmetiği süzgeçtir, kararsız kalanlar CPU'da kesin hesaplanır; kazanç yüz milyonlarca sınamalık toplu işlerdedir. GPredicates (IEEE Access 2019): Shewchuk'un yüklemlerinin CUDA'sı, Delaunay kurulumunda 3–4 kat.
- **Devingen ağ.** Mahmoud, Porumbescu, Owens, "Dynamic Mesh Processing on the GPU" (ACM TOG 2025): üçgen yüzey ağları, yamalar ve çakışmada geri alınan iyimser işlem; tet ağı ve kesin yüklem değil.
- **Ortak yön.** Kazanç bildiren her çalışma toplu iştir (10^5 ve üstü öğe) ve kesinliği CPU'ya bırakır. Kare başına onlarca köşeyi değiştiren, kısıtlı, kesin bir tet ağı güncellemesinin GPU örneği bulunmadı.

## 9. Kurallarla ilişki

- **K6.** Geometri çekirdektedir; GPU yalnız görüntüleme dönüşümü yapar. Satır aralıklarının WGSL'de yazılması aynı hesabın ikinci yazımıdır: kural değişikliği ister.
- **K4, K10.** Aynı girdi aynı ağı verir. CPU iş parçacıklarında kabuk saf işlevdir; kâhin (`yarik.txt`) olduğu gibi kalır. GPU'da sonuç arka uca ve derleyiciye göre değişir ("4.4").
- **K8.** wgpu zaten bağlıdır. f64 uygulamayı Vulkan'a bağlar; i64 Direct3D 12'de DXC ister, DXC'nin uygulamayla gelmesi yeni bir bağımlılıktır (B-1).
- **İş parçacığını çekirdek açmaz.** Çekirdek iş birimlerini (kabuk) dışarıya verir, havuzu uygulama tutar (`paralellik.md` "4.").
- **Ölçüm örneği** (`compute_probe.rs`) rastgele veriyle bir çekirdeğin maliyetini ölçer; uygulamanın parçası değildir ve hiçbir ağ kararını vermez.

## 10. Öneriler

| No | Öneri | Beklenen kazanç | Dayanak | Kayıt |
|---|---|---|---|---|
| 1 | Compute shader zarfa uygulanmaz | — | Tespit 1, 3, 9, 14 | K33 |
| 2 | Kabuk kurma CPU iş parçacıklarına alınır | Kurma payında 4,5–4,9 kat; çok kabuklu karede 1,2–1,6 kat. Uygulamada 6,7 ve 1,24 kat | Ölçüldü | T1.17 (bitti; "6.1"); `paralellik.md` P2 |
| 3 | Ağ yazımının paralelliği kâğıda dökülür | Bu payda 2–3 kat; kâğıtta ~2 kat (standart sahne) | Tahmin; hesap | T1.19 (bitti; `ag-yazimi.md`); `paralellik.md` P3 |
| 4 | Zarfın sınırı satırsız kurulur | Dar zarfta (d = 8) adımın %20–35'i | Tahmin | T1.18 (`zarf-siniri.md`: (a) bitti; satırsız sınır tasarlandı, ertelendi, K39) |
| 5 | Compute shader büyük sahnenin toplu işlerinde yeniden değerlendirilir | Eşik: 6–60 bin bağımsız öğe | Ölçüldü (eşik) | `docs/fikirler.md` |
| 6 | Direct3D 12'nin gölgelendirici derleyicisi sabitlenir | Hız değil, aynılık | Tespit 10 | B-1 |

1. **Compute shader zarfa uygulanmaz.** Uyan parça adımın en çok %9'udur, sonucu kesin karara giremez ve K6'yı değiştirir.
2. **Kabuk kurma CPU iş parçacıklarına alınır** (`paralellik.md` P2'nin zarf kısmı). Uygulandı (T1.17; "6.1"): paylaşım K21 ile, kurma yerleşmeden ayrıldı, birimler görüşün havuzunda koşar. Birim kabuktur: tek kabuğun kurması bölünmez (tespit 12). Kazanç çok kabuklu karededir; tek gövdenin adımı hızlanmaz.
3. **Ağ yazımı asıl paydır** (%44–81). P3'ün kâğıdı (plan paralel, yazma kimlik sırasıyla) zarftan bağımsız olarak en büyük kazancın yeridir. Kâğıt kullanıcıya sorulur (`paralellik.md` "6.").
4. **Sınırın satırsız kurulması.** Sınır evresi satır başına birim adımlar üretir, sıralar ve zincirler; sonunda karolu şehirde 6.200 satırdan 56 köşe kalır. Sınır değen hücrelerin çokgeninden kurulursa iş çıktıyla orantılı olur (`zarf-siniri.md` "3."). Çekirdek sayısından bağımsızdır ve her adımı kısaltır. Kabuğu değiştirebilir; o zaman sabit satırlar yenilenir (K10). Daha küçük adım: bugünkü sınırın satır başına bellek ayırmadan yazılması; çıktı değişmez, kazancı ölçülmedi.
5. **Compute shader'ın yeri** büyük sahnedir (Faz 2): on binlerce ve üstü bağımsız, küçük sayılı, sonucu CPU'da ucuza doğrulanabilen işler (toplu yüklemede aday çiftlerin elenmesi gibi). GPU'nun cevabı orada da ipucudur, kararı CPU verir; K6'ya dokunduğu için sorulur. Görüntüleme tarafındaki adaylar `docs/fikirler.md`'dedir.
6. **Direct3D 12'nin derleyicisi.** Görüntüleyici derleyiciyi ortama bırakmaz; adaylar B-1'dedir. Zarftan bağımsızdır.

- **Sıra.** Etkiye göre: (3), (2), (4). Hazırlığa göre: (2) ölçülmüştür ve sonucu değiştirmez; (3) kâğıt ister; (4) kabuğu değiştirebilir. K33'ün sırası: (2) T1.17, (4) T1.18, (3) T1.19; önlerinde hücrelerin zarfı ve büyük bileşen gelir (T1.13–T1.16).

## 11. Ölçümlerin yinelenmesi

`rust/` içinde, makine boştayken:

| Komut | Ölçtüğü | Süre |
|---|---|---|
| `TETRA_CASES=sunk-tiles,sunk,cylinder,crowded cargo test --release -p tetra --test envelope the_envelope_base_measurement -- --ignored --nocapture` | "3." | ~40 s |
| `cargo run --release -p tetra-viewer --example compute_probe` | "4." (`vulkan` ya da `dx12` yalnız birini ölçer) | ~40 s |
| `cargo test --release -p tetra --test envelope the_builds_on_threads -- --ignored --nocapture` | "6." | ~15 s |
| `cargo run --release -p tetra-viewer -- --measure-shells` | "6.1" | ~25 s |
