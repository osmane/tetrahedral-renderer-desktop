# Büyük şehrin sınırları

Şehrin kutu sayısının sınırı yoktur (K56, T1.31). Bu belge büyük şehrin nerede tıkandığını anlatır: pencerede görünenler, GPU tamponları, ölçülen sınırlar ve hangi sınıra önce varıldığı. Ölçüm makinesi K3'tür (Ryzen 5 8600G, 32 GB, RTX 3060); süreler release derlemededir.

## 1. Kutu sayısı

- **Panel ve komut satırı.** Şehir panelinin kutu alanı, `--city` ve `--measure-frame` istenen sayıyı alır. Ölçüm araçları zaten her boyu alıyordu.
- **Tek tavan 2^30'dur** (`panels.rs` `MAX_BOXES`). Bir bütçe değildir: nesne kimlikleri u32'dir ve karolu şehirde karolar kutulardan önce gelir; 2^30 kutuda her kimlik ve parsel sayısı sığar. Bellek ve süre şehri çok önce durdurur ("4.").
- **Izgara.** Girdi adımı sahnenin genişliği / 2^23'tür. Ayrık, zeminli şehirde zeminle kutular arasındaki 0,01'lik boşluk 1.600 kutuda ~210, 100 bin kutuda ~26 adımdır; tek adımın altına ~70 milyon kutuda iner (hesap). Bu da bellekten çok ötededir.

## 2. Pencerede görünenler

- **Kayıt.** Yüklenen şehrin bildirimi nesneleri, yerleşme süresini, üçgen ve tet sayısını yazar. Şehir panelinin satırı süreyi gösterir; satır sabit yüksekliktedir, uzun hâli üstüne gelince görünür.
- **İstatistik.** Kare sayıları kare süresini, çekirdeğin son adımını, çizim verisinin doldurulmasını, GPU tamponlarının boyunu ve tampon sınırını gösterir.
- **Kutu alanının ipucu** sınırın olmadığını ve bu belgeyi söyler.
- **Sığmayan dizi** ("3."): katmanı çizilmez, Uyarılar ve bildirimler paneline sarı bir satır düşer. Bütün diziler yeniden sığınca bir bildirim yazılır.

## 3. GPU tamponları

- **Kartın sınırı istenir** (K8). wgpu'nun varsayılanı tamponda 256 MiB, depolama bağlamasında 128 MiB'dir. Görüntüleyici bu ikisini bağdaştırıcının kendi sınırıyla ister (`gpu.rs` `Gpu::new`). RTX 3060'ta bir çizim tamponu Vulkan'da 4 GiB, Direct3D 12'de 2 GiB olabilir; konumların depolama tamponu iki API'de de 2 GiB'dir (ölçüldü, `--measure-frame` satırı).
- **Eski sınırda süreç kapanırdı** (hesap). Büyüyen tampon dizinin 1,5 katıdır. Kenar dizisi ~215 bin, köşe görüşünün hücreleri ~50 bin kutuda 256 MiB'ı geçerdi. wgpu'nun doğrulama hatası paniktir, release'te süreç kapanır (K12).
- **Büyüme sınırı geçmez.** Tampon dizinin 1,5 katıdır ama sınırdan büyük değildir. Kart belleği o boyu vermezse tam dizinin boyu denenir (`Growable::write`). Bellek hatası wgpu'nun hata kapsamıyla yakalanır; süreç kapanmaz.
- **Sığmayan dizinin katmanı çizilmez.** Dizi sınırdan büyükse ya da kart belleği tampon vermezse tampon eski hâlinde kalır, kayıt sayısı sıfırlanır. Konumlar sığmazsa ağın bütün katmanları, yüzey konumları sığmazsa yüzeyler çizilmez (`upload_mesh`). Görüşün dizileri de aynı yoldan geçer (`upload_view`).
- **Deneme seçeneği.** `--gpu-buffer-limit <MB>` tamponu kartınkinden küçük bir sınıra indirir. 1.600 kutuda `--show surfaces,edges --gpu-buffer-limit 1`: kenar dizisi (1,3 MB) çizilmez, uyarı düşer, yüzeyler çizilir.
- **Ölçülen** (T1.31; o günkü küçültülmüş tet katmanıyla, katman sonradan kaldırıldı). 115 bin kutuluk ayrık şehirde ~193 MB'lık dizi ~290 MB'lık tamponda çizildi; uyarı yok.

## 4. Ölçülen sınırlar

`--measure-limits` (T1.31): şehir pencerenin yolundan bir kez yüklenir (y yukarı, yarık nesnelerden önce). Sonra ağın boyu, yayılmış 3 kutunun üçer adımı, pencerenin ilk katmanlarının çizim verisi ve en büyük dizisi alınır. Tepe bellek sürecin tepe çalışma kümesidir; dışarıdan, her boy ayrı süreçte ölçüldü (2026-11-25).

**Ayrık şehir, yarık kapalı** (panelin ilk seçimi).

| Kutu | Üçgen | Tet | Yükleme | Tepe bellek | Adım, ortanca | Çizim verisi | Veri | En büyük dizi (kenarlar) |
|---|---|---|---|---|---|---|---|---|
| 1.600 | 19.200 | 93 bin | 0,7 s | 52 MB | 1,5 ms | 14 ms | 3,1 MB | 1,3 MB |
| 6.400 | 76.800 | 381 bin | 2,9 s | 112 MB | 1,2 ms | 53 ms | 12 MB | 5,3 MB |
| 25.600 | 307 bin | 1,5 milyon | 13,6 s | 454 MB | 1,4 ms | 225 ms | 50 MB | 21 MB |
| 102.400 | 1,2 milyon | 6,1 milyon | 89,6 s | 1,77 GB | 2,9 ms | 972 ms | 199 MB | 85 MB |

**Standart sahne** (gömülü, zarf w = 0,1; K32).

| Kutu | Tet | Yükleme | Tepe bellek | Adım, ortanca | Çizim verisi | Veri |
|---|---|---|---|---|---|---|
| 1.600 | 178 bin | 1,4 s | 88 MB | 1,3 ms | 62 ms | 7,0 MB |
| 6.400 | 711 bin | 6,8 s | 306 MB | 2,6 ms | 240 ms | 28 MB |
| 25.600 | 2,9 milyon | 34,3 s | 1,18 GB | 11,8 ms | 966 ms | 113 MB |

**Pencerede 25.600 ayrık kutu** (`--measure-frame 25600 --layout apart --gap off`, Vulkan, bir koşu).

- Çizim karesi ortanca 6,2–7,1 ms (140–160 kare/s); kareyi GPU sınırlar (wgpu'nun "al" süresi 4,8–5,5 ms). 200 kutuda 0,6 ms'dir.
- Bir değişiklik: adım ~10 ms, çizim verisi ~214 ms, yükleme (50 MB) 4,5 ms. Yayılmış 200 kutunun birlikte adımı 255–301 ms.
- Görüş: çatı 56 ms, köşe 160 s. İstatistik'in geçişi 2,1–2,9 s.

## 5. Hangi sınıra önce varılır

Ayrık şehir, bu makine. Doğrusal büyüyenlerin sınırı ölçülen orandan hesaplanmıştır.

1. **Çekirdek karesi (K7: saniyede 20, 50 ms)** ~6 bin kutuda: her değişiklik bütün çizim verisini yeniden doldurur (kutu başına ~8,5 µs; `kabuk.md` "6."). Standart sahnede 1.600 kutuda doldurma 62 ms'dir.
2. **Kamera görüşü.** Köşe görüşü 25.600 kutuda 160 s'dir; 400 nesneden büyük şehirde sürekli yenileme kendiliğinden kapanır.
3. **Çizim karesi (K7: saniyede 60)** ~60 bin kutuda (hesap: 25.600 kutuda 6,2–7,1 ms, kenar sayısıyla doğrusal).
4. **Yükleme** 102.400 kutuda 1,5 dakikadır ve doğrusaldan hızlı büyür (B-17): 400 bin kutu 10 dakika mertebesindedir (tahmin, ölçülmedi).
5. **Bellek.** Tepe kutu başına ~17 KB'tır (standart sahnede ~46 KB). 32 GB'a ~1,8 milyon, 24 GB'lık bütçeye ~1,4 milyon ayrık kutu sığar (hesap). Yükleme oraya varmadan saatler sürer (tahmin).
6. **GPU tamponu** (Vulkan, 4 GiB). Kenar dizisi ~5 milyon kutuda sınırı geçer; GPU belleği (12 GB) ~4 milyon kutuda dolar (hesap). Bunlar bellekten sonradır.

## 6. Açık noktalar

- **Artımlı ve kısmi çizim** Faz 2'nin işidir (`kabuk.md` "6.", `docs/fikirler.md`): çekirdek karesinin ilk sınırını o kaldırır.
- **Nesne seçicileri.** Nesneler panelinin "Nesne" listesi açılınca bütün nesneleri çizer; yüz binlerce nesnede açıkken kare uzar (ölçülmedi). Hareket panelininki sayı alanıdır.
- **Yüklemenin büyümesi** B-17'dir.
- **Sürecin belleği** pencerede gösterilmez: Windows'un sayacını okumak `unsafe` (K14) ya da yeni bir bağımlılık (K6) ister.
