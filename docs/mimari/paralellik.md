# Paralellik: çok çekirdek ve GPU

Tür T (K1, K7, K9). Masaüstünde çok çekirdeğin ve GPU'nun nerede işe yarayacağına dair görüş ve aşama planı. Ölçülmüş iş parçacığı sayıları kamera görüşününki (`olcum-tabani.md` "4.") ve zarfın kabuk kurmasınınkidir (`zarf-compute.md` "6.", "6.1"); bu kâğıttaki öbür oranlar tahmindir ve ölçümle değişir. P1'in görevi T1.1'dir (K13); öbür aşamaların görevleri Faz 0'dan sonra yazılır.

## 1. Dayanak

- **Çekirdek iş parçacığı başlatmaz** ve dış bağımlılığı yoktur. Yerel iş parçacıklarını görüntüleyici açar ve doğrudan kullanır ("4.").
- **Ölçüm makinesi** 6 çekirdek, 12 iş parçacığıdır (K3).

## 2. Karenin yapısı

Çekirdek karesi, hareket eden nesnelerin adımı ve tek kameranın görüşüdür (bütçe 50 ms). Çizim karesi ayrıdır ve çekirdeği beklemez (K7; `kabuk.md` "5."); bu kâğıt çekirdek karesini anlatır.

| Parça | Ağa etkisi | Bugünkü süre |
|---|---|---|
| Kamera görüşü: silüet kamaları ve parça düzenlemeleri | Yalnız okur | 5–258 ms (200 kutu, yerel) |
| Zarfın kabuğunun kurulması | Dokunmaz; saf işlev, nesne başına | Zarflı adımın %12–54'ü (`zarf-compute.md` "3.") |
| Kesişim düzenlemesi | Dokunmaz; paylaşım bileşeni başına | Zarfsız kesişen sahnede adımın büyük kısmı |
| Köşe silme ve yerleşme | Yazar; tek ve ortak ağ | Zarflı adımın %44–81'i (aynı) |

- **Tek nesnenin adımı** 1–2 ms'dir ve birbirine bağlı işlemlerin zinciridir: bir köşenin eklenmesi bir öncekinin bıraktığı ağa bağlıdır.
- **Çok nesneli karede** nesneler ya da bileşenler birbirinden bağımsız iş birimleridir (`sahne-hucreleri.md` "3.").

## 3. Aşamalar

Kazanç 6 çekirdek içindir.

| Aşama | İş | Sonuç değişir mi | Beklenen | Tür |
|---|---|---|---|---|
| P1 | Kamera görüşünün kamaları ve düzenlemeleri iş parçacıklarında | Hayır | 10 işçide kamalarda 4,7–6,7 kat, düzenlemelerde 1,1–6,3, görüşte 1,5–6,0 | Ölçüldü (T1.1; `olcum-tabani.md` "4.") |
| P2 | Saf parçalar: kabuğun kurulması ve kesişim düzenlemesi, nesne ya da bileşen başına | Hayır | Kabuk kurma uygulandı (T1.17): 10 işçide kurma 6,7 kat, gömülü şehirde 200 kutunun karesi 1,24 kat | Kabuk kurma ölçüldü (`zarf-compute.md` "6.1"); düzenleme tahmin |
| P3 | Ağ yazımı: birbirinden uzak nesnelerin silmesi ve yerleşmesi | Evet: ağ düzeni değişir (`ag-yazimi.md` "3.2") | Salt okunur pay %75 (ölçüldü); standart sahnede silme ve yerleşme ~2 kat, genel sahnede ~1,2–1,4 kat | Kâğıt T1.19 (`ag-yazimi.md`), uygulaması T1.22 (K40); ölçüldü: standart sahnede birimlerin hemen hepsi yeniden koşar, adım uzar (`ag-yazimi.md` "3.6"); paralel yol kapalı (K41) |
| P4 | Toplu yükleme: nesneler ya da bileşenler arasında | Tasarıma bağlı | 3–4 kat | Tahmin |

- **Tek gövdenin tek adımı** hiçbir aşamada hızlanmaz.
- **Sıkışık sahnede** komşu kabuklar birbirini etkiler; bağımsız iş azalır ve kazanç düşer.
- **Sıra.** P1 önce gelir: ölçülmüştür, sonucu değiştirmez ve kare bütçesinin en büyük payıdır. P2 sonucu değiştirmez. P3 ve P4 tasarım kâğıdı ister.
- **P3 için yol.** Ağ işlemleri "önce salt okunur plan, sonra yazma" biçimindedir (işlem kabı; `ag-yazimi.md` "1."). Kâğıdı `ag-yazimi.md`'dir (T1.19): nesne birimleri turun başındaki ağı katmanda planlar, kimlik sırasıyla tek elden işlenir, çakışan sonraki tura kalır. Sonuç iş parçacığından bağımsızdır ama bugünkü sıralı ağdan farklıdır (K10).
- **P3 ve P4 için ikinci yol: sahne hücreleri.** Sahne, her biri kendi ağını tutan dünyalara bölünür; her ağ tek yazarlı kalır ve yazma sırası sorunu doğmaz (`sahne-hucreleri.md`). Ayrık 1.600 kutuda 4 hücre dengeli adım karesini 2,5, toplu yüklemeyi 2,9 kat, 12 hücre 5,1–6,2 ve 8,0–8,2 kat hızlandırır; zeminli, gömülü ve karolu şehirde bütün şehir tek bileşendir ve bölünmez (ölçüldü, T1.2). Aktarım uygulandı (T1.3): 4 hücrede geçişli kare geçişsizinin en çok 2,5 katıdır ve tek dünyanınkinin altındadır. Hücreler görüşün işçi havuzunda koşar ve adımdaki poz sayısıyla bölünür (T1.8): bir çeyrekte toplanan 200 kutunun adımı 4 hücrede tek dünyanınkinin 7,3 katı hızlıdır (`hucre-zamanlama.md` "5.").

## 4. Engeller

- **Paylaşım `Arc` ile** (K21; T1.7a0). Yüzeyler `Arc<Surface>` ile paylaşılır, önbellekleri `OnceLock`'tur: dünya ve defter iş parçacıkları arasında taşınabilir (`Send`), ağ birden çok iş parçacığından okunur (`Sync`). Arka arkaya ölçümde `Arc` `Rc`'nin %98–102'sidir (tek dünyanın yüklemesi ve adımı, hücreler; `rust/tetra/tests/sectors.rs` `the_cells_measured`).
- **Görüş paylaşılabilir.** Kamalar ağı ve taşkını yalnız okur; ağ, kamera ve taşkın iş parçacıkları arasında paylaşılır (`Sync`).
- **İş parçacığını kim açar.** Çekirdek açmaz; iş birimini dışarıya verir, iş parçacıklarını masaüstü uygulaması açar (`kabuk.md` "5."). Görüşün iş birimleri kama ve düzenlemedir (T1.1a, T1.1c): `PartView::view_with` taşkından sonra kamaları (`WedgeJob`), kamalardan sonra aday parçaların düzenlemelerini (`ArrangementJob`) çağırana iş olarak verir (`ViewWork`). Çağıran her silüetin kamasını kendi iş parçacığında ve kendi çalışma alanıyla (`WedgeFlood`) izletir, her adayı kendi iş parçacığında böldürür; iki sonuç da saf değerdir (`Wedge`: kama düzleminin normali, örtülü yan, koşular, sayaçlar; `Arranged`: parçalar, hücreler, iz parçaları, parça içi birleşmeler). Görüş sonuçları silüet ve aday sırasıyla toplar: izlerin çift ayıklaması, koşuların sırası ve birleşmelerin sırası tek iş parçacığındakidir. Halkalar, yüzler arası bağ ve silüetler de iş birimidir (`RingJob`, `LinkJob`, `SilhouetteJob`; T1.25d, T1.25f). Tek iş parçacıklı `PartView::view` aynı yoldan geçer (`OneThread`). Zarfın kabukları da iş birimidir (T1.17): dünya bir değişikliğin kabuklarını `ShellJob` olarak `World::set_shell_work` ile verilen `ShellWork`'e verir, sonuçları birim sırasıyla alır ve tek elden yerleştirir; hücrenin kabukları hücrelerin turunda boştaki iş parçacıklarına ödünç verilir (`zarf-compute.md` "6.1"). Kesişim düzenlemesinin bileşen birimleri (P2'nin kalanı) yazılmadı.
- **Çekirdek değişikliği** gerekirse burada, bu projenin görev akışıyla yapılır (K9); çekirdeğin kuralları ve aynı ağ denetimi geçerlidir.
- **Tek yazarlı ağ.** Tet ve köşe yuvaları, boş yuva listeleri, geri alma günlüğü ve çalışma alanları (`mesh::Marks`) tek yazara göredir.
- **Belirlenimcilik.** Yuva ve kimlik sırası ağ özetine girer; iş parçacığı sayısı sonucu değiştirmemelidir (`CLAUDE.md` "Değişmez kurallar").
- **Küçük iş.** 1–2 ms'lik adımda iş parçacığını uyandırmanın maliyeti belirgindir; kalıcı bir işçi havuzu gerekir.

## 5. GPU

Görüş: ağın kurulması ve güncellenmesi GPU'ya taşınmaz.

- **Artımlı adım çok küçüktür.** 1–2 ms ve onlarca köşe; GPU'ya bir gidiş-dönüş en az 0,09–0,13 ms'dir (ölçüldü; `zarf-compute.md` "4.2").
- **İş düzensizdir.** Köşe silme ve yerleşme dallı, işaretçi izleyen, sırası birbirine bağlı işlemlerdir.
- **Yüklemler geniştir.** Kesin yüklemler 128 bit ve üstü tamsayı ister (`rust/tetra/src/predicates`). Görüntüleyici GPU'ya wgpu ile erişir (K6); gölgelendiricide f64 bu makinede yalnız Vulkan'da, 64 bit tamsayı Vulkan'da ve DXC'li Direct3D 12'de vardır; 128 bit tamsayı hiçbir arka uçta yoktur (ölçüldü; `zarf-compute.md` "4.1").
- **İkinci çekirdek.** GPU'daki yüklemler aynı geometri hesabının ikinci yazımı olur ve bit düzeyinde aynı ağ güvencesini zorlar. GPU'nun kayan nokta sonuçları CPU'nunkiyle aynı değildir; Direct3D 12'de derleyiciye göre de değişir (ölçüldü; `zarf-compute.md` "4.4", B-1).
- **Zarf.** Compute shader'ın zarfa uygulanması araştırıldı (`zarf-compute.md`): uyan parça adımın en çok %9'udur ve sonucu kesin karara giremez; uygulanmaz (K33).
- **Denenebilecek tek yer** ilk kurulumun toplu, kısıtsız kısmıdır. Bilinen: kısıtsız nokta kümesinin Delaunay ağı GPU'da 5–10 kat hızlanır. Yüklemenin süresinin ne kadarının bu kısımda olduğu ölçülmedi.
- **GPU'nun yeri** görüntülemedir: görünen yüzeylerin çizilmesi ve kamera görüşüne aday elenmesi.

## 6. Ölçüm planı

1. **P1.** Kamalar ve düzenlemeler masaüstünde ölçüldü (T1.1; `olcum-tabani.md` "4."); görüşün sonucu tek iş parçacığındakiyle aynıdır. Kalan: bölünmeyen büyük düzenleme (10 işçide zeminli sokakta görüşün ~%50'si; yukarıdan görüşte T1.5'ten sonra %27–39'u, önce %59–77'si) ve tek iş parçacığındaki taşkın, bağ, etiket, halka (10 işçide görüşün %6–39'u; T1.5'ten sonra yukarıdan görüşte %37–51'i).
2. **P2.** Çok nesneli bir karede kabukların kurulması ve düzenlemeler iş birimi başına koşturulur; pay ve hızlanma ölçülür. Paylaşım engeli K21 ile kalktı. Kabuk kurma uygulandı ve ölçüldü (T1.17; `zarf-compute.md` "6.1"); düzenlemeler ölçülmedi.
3. **P3 ve P4.** Önce kâğıt: yazma düzeni, belirlenimcilik, geri alma günlüğü. Kâğıt kullanıcıya sorulur. P3'ün kâğıdı ve ölçümü `ag-yazimi.md`'dir (T1.19); uygulaması T1.22'dir (K40); paralel yolu kapalıdır (K41).

Ölçümler kısa tutulur (`CLAUDE.md` "Kullanıcının çalışma tercihleri"). Sahneler 10–20 bin üçgendir; standart sahne 200 kutudur (K32). Hızlanma gürültüde kayboluyorsa sahne büyütülür ve nedeni yazılır (K7).
