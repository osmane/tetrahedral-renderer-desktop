# Kurma, Denetim ve İstatistik panelleri

Tür S (T0.8; K6, K7, K11). Faz 0'ın son panelleri. Kod `worker.rs`, `stats.rs`, `panels.rs` ve `app.rs`'tedir.

## 1. Kurma (T0.8a)

- **Komut** `Command::Build` (`worker::Build`): `To(n)`, `Forward(n)`, `Play`, `Flips(n)`. Oturumun istekleri `Build`, `Advance`, `Flips`'tir (`world_build`, `world_step`, `world_flips`; `docs/test-ve-dogrulama.md` "3.").
- **Adım.** N'inci adım tabandan N'inci noktaya yeniden kurulur (`World::build`): Sıfırla, −1, kaydırıcı, Sona git. İleri adım (+1, +10, +100) ve oynatma yeniden kurmadan sürer (`World::advance`). İkisi aynı ağı verir. Taban yerel adımdan sonra ilk kurmada yeniden yerleşir (çekirdeğin `ensure_base`'i).
- **Oynatma** çekirdek iş parçacığındadır: çekirdek karesinde 5 nokta (`PLAY_POINTS`), sona varınca durur; sondayken basılırsa tabandan başlar. Sıfırla, −1, kaydırıcı, Sona git ve çevirme onu durdurur; Hareket'in oynatması ve yeni sahne de.
- **Kaydırıcı** karede bir kez, çekirdek gönderilenleri bitirince adıma gider (Hareket dizisininki gibi); oynatmayı durdurur.
- **Rastgele çevirme** (1 ve ×100; `scenes::random_flips`). Tohum dünyanınki ve işlem sayısındandır (`seed ^ (op_seq << 20)`, `world_flips`). Çevirme dünyanın nesnelerini korur; sonraki kurma onu atar.
- **Satır.** `Adım k / n · son işlem: …`; son işlem, işlem kaydının son satırıdır (`OpLogEntry::text`: numara, tür, köşe, kurulan ve silinen tet sayısı, neden; çevirmede kenar ve halka boyu).
- **Aynı ağ.** `ag-ozetleri.txt`'nin nokta sahneleri Sahne'nin "Kur"uyla ve yarısı tabandan yeniden kurulup kalanı ileri adımlarla kurulunca sabit satırı verir (`tests/same_mesh.rs`).
- **Düğmelerin adları.** Sıfırla ve Sona git sözcüktür: egui'nin yazı tiplerinde ⏮ ve ⏭ yoktur.
- **Ölçüm** (`--measure-frame 1600`, "build: 500 points played" evresi; 2026-11-14). 1.600 kutuluk şehre 500 sahne noktası kurulur ve tabandan oynatılır: 101 çekirdek karesi (çizim verisi ortancası 11,4 ms); çizim karesi ortanca 0,80, %99 1,55, en uzun 2,72 ms. Çizim çekirdeği beklemez.

## 2. Denetim (T0.8b)

- **Düğmeler** L1 (L1'in kuralları bütün ağda) ve L2 (bütün kurallar); kurallar çekirdeğin `audit.rs`'indedir. Denetimi çekirdek iş parçacığı koşar (`Command::Audit`, `tetra::audit::audit`); çizim beklemez.
- **Satır.** Uyarı varsa `Lk: h hata, u uyarı`, yoksa `Lk: n ihlal`; kırmızı yalnız hata varken. Kısıtlı ağda `kisitli-delaunay` uyarıdır (`audit::errors`): nesneli sahnede L2 hatasız olup uyarı verebilir.
- **Liste** sabit yükseklikli alanda (6 satır) kayar: önce hatalar, sonra sarı uyarılar (`uyarı: ` ile); satır `kural: ileti (tet t, köşe k)`dır. En çok 500 ihlal listelenir, kalanı son satırda sayılır (`stats::AUDIT_KEEP`).
- **Ağ değişince** (kurma, adım, çevirme, nesne değişikliği, yeni sahne) satır `Denetim koşulmadı.`ya döner ve liste boşalır: denetim, koşulduğu ağındır.
- **Sınama.** Örnek sahnelerde (rastgele noktalar; nesneli glb) L1 ve L2 hatasızdır (`tests/build.rs`). Elle çevrilmiş bir tette hatalar kırmızı satırla ve önce listelenir (`stats.rs`'in birim testi).
- **Listenin sınırı** 500 ihlaldir: çok bozuk büyük ağda her karede binlerce satır çizilmez.

## 3. İstatistik (T0.8c)

- **Sayılar:** köşe, kenar, yüz, tet; türüne göre köşeler (girdi, kenar, parça ve hacim ek noktası, kesişim noktası); parça ve kısıt kenarı; işaretli yüz; işlenen sahne noktaları (atlananlarla); hareket adımı; son işlem ve ağ sürümü; iç kenar derecesi ortalaması ve kenar derecesi dağılımı; ağ özeti. Çekirdeğin `inspect::stats_json`'ından okunur (`stats::MeshStats`): sayılar çekirdeğinkidir. Satır tek satırdır; uzunu kesilir, tamamı ipucundadır. Nesne başına yerleşme istatistiği Nesneler panelindedir (`glb-ve-nesneler.md` "3.").
- **Ağ durunca bir kez.** Ağın boyuyla orantılı bu geçiş 1.600 kutuda ~0,1 s'dir: çekirdek karesinin bütçesinin (50 ms) iki katı. Bu yüzden çekirdek iş parçacığı onu panel açıkken ve hiçbir şey oynamazken, ağ 0,2 s değişmeden kalınca alır (`STATS_QUIET`; yalnız bu bekleyiş zaman aşımlıdır). Adımlar, sürükleme ve oynatma onu beklemez; o sırada sayılar `Sayılar ağ durunca yenilenir.` notuyla son hâllerini gösterir. Panel kapanınca (`Command::Stats(false)`) hesaplanmaz. Ucuz sayılar (nesne, üçgen, tet, köşe, adım) her karede günceldir.
- **Ölçüm satırları** İstatistik'tedir; ayrı bir Ölçüm paneli yoktur: kare, paneller ve wgpu, çekirdeğin son işleri (adım, çizim verisi, görüş), yükleme, GPU tamponları, GPU karşılaştırması, bağdaştırıcı.
- **Kare süresi** ("Kare süresini ölç"): serbest kamera 120 karede bir tur döner (kameradan bakış kapanır); satır `t tet: kare ortalama … ms (… kare/s), en uzun … ms`dır.
- **Sınama.** Sayılar aynı çağrıların `MeshStats`'ıdır, tet sayısı ve ağ özeti ağınkidir; çevirmeden sonra ağ durunca yeniden alınır; panel kapalıyken alınmaz (`tests/build.rs`).
- **Ölçüm** (`--measure-frame 1600`; 2026-11-14). Panel açıkken sayılar oynatma ve kurma sırasında alınmadı (oynatmada 143 adım, öncekiyle aynı); ağ durunca üç kez 101–113 ms sürdü. O evrelerde en uzun çizim karesi 1,43–1,88 ms'dir: çizim sayıları beklemez. Ölçüm tablosunun "statistics" sütunu bu geçişin süresidir.
