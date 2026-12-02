# Tetrahedral Renderer Desktop

Tetrahedron ağı tabanlı 3B sahne ve görünürlük çekirdeğinin yerel masaüstü uygulaması; bağımsız bir projedir (K9). Amaç yerel derlemenin hızını, büyük belleği ve çok çekirdeği kullanmaktır (`docs/mimari/olcum-tabani.md`). Ölçüt: yerel makinenin olanaklarını iyi çalışan bir PC oyunu gibi kullanmak; görselleştirmede ve hesaplamada kaynağa giden yolda en az ara katman (K8).

Çekirdek (`rust/tetra`) bu deponun kodudur ve burada geliştirilir (K9). Kabuk Rust'ta yerel görüntüleyicidir (`rust/tetra-viewer`, K6). Sıradaki iş `GOREVLER.md`'dedir.

## Oturum başı

1. `GOREVLER.md`'yi oku: durum, görev sırası, bekleyenler, açık sorular, sıradaki numaralar.
2. Sıradaki görevi bekleten açık soru varsa önce onu kullanıcıya sor.
3. Kullanıcının verdiği görevi al; görev verilmediyse sıradakini al. Görev dosyasını (`docs/gorevler/<kimlik>.md`) ve "Okunacaklar"ını oku. Görev tet ağı izindense (Faz 0–2) `docs/tet-agi.md`'yi de oku (K61).
4. Görev seçerken, tasarlarken ve kabul ederken `docs/kurallar.md`'deki kurallar geçerlidir. Tet ağı izinin ve çekirdeğe dokunan her işte `docs/kurallar-tet-agi.md`'ninkiler de.

Başka bir belgeyi baştan sona okuma. Komutlar ve test seçimi `docs/test-ve-dogrulama.md`'dedir.

## Belge düzeni

| Yer | İçerik | Ne zaman |
|---|---|---|
| `CLAUDE.md` | Çalışma akışı, değişmez kurallar, kullanıcı tercihleri, belge ilkeleri | Her oturumda yüklü |
| `README.md` | GitHub'daki okur için İngilizce tanıtım: yöntem, arayüz, durum, lisans (K139) | Anlattığı durum değişince |
| `GOREVLER.md` | Genel durum ve Faz 3: sıra, yol haritası, bekleyenler, açık bulgular ve sorular, sıradaki numaralar | Oturum başı |
| `docs/tet-agi.md` | Tet ağı izi (Faz 0–2): durum, sıra, yol haritası, bekleyenler, açık bulgular ve sorular | O izden görev alınınca |
| `docs/gorevler/` | Görev başına dosya: neden, okunacaklar, yapılacaklar, kabul, durma, durum | Görev alınınca |
| `docs/bulgular/` | Açık bulgu başına dosya (ilk bulguyla açılır) | Görev atıf verince |
| `docs/kurallar.md` | Bugün geçerli genel kuralların ve Faz 3'ünkülerin tarihçesiz özeti | Görev seçimi, tasarım, kabul |
| `docs/kurallar-tet-agi.md` | Çekirdeğin ve tet ağı izinin kuralları, aynı bölüm numaralarıyla | O izin ve çekirdeğe dokunan işin seçimi, tasarımı, kabulü |
| `docs/kararlar/` | Karar başına dosya ve dizini | Gerekçe gerekince |
| `docs/mimari/` | Mimari ve tasarım (dizin `docs/mimari/README.md`) | Görev atıf verince |
| `docs/test-ve-dogrulama.md` | Komutlar, test seçimi, aynı ağ denetimi | Kod yazarken |
| `docs/fikirler.md` | Gelecekte ele alınabilecek konular | Yeni aday ararken |
| `arsiv/` | Biten görevler, kapanan bulgular, tartışma notları (dizin `arsiv/DIZIN.md`) | Yalnız atıf verilen kayıt |

## Çalışma akışı

1. Uygula. Turun hedef senaryoları belirlenir; yalnız onları ve değişen dosyaların etki alanını sınayan testler koşulur (`docs/test-ve-dogrulama.md` "2."). Görevin ek kapıları görev dosyasındadır.
2. Kabul ölçütlerinin hepsi sağlanmadan görev bitmiş sayılmaz. Sağlanamayan ölçüt görev dosyasının "Durum" bölümüne yazılır; eşik gevşetilmez, kullanıcıya sorulur.
3. Görev beklenenden büyük çıkarsa alt görevlere bölünür (T0.2a, T0.2b …) ve bölünme görev dosyasına yazılır.
4. Görev bitince sonucu `arsiv/gorevler/<kimlik>.md` olarak yazılır (özet, kabul, ölçülen sonuç), `arsiv/DIZIN.md`'ye bir satır eklenir, görev dosyası silinir, satırı izinin dosyasından (`GOREVLER.md` ya da `docs/tet-agi.md`) çıkarılır. Görevin uyguladığı mimari belgenin türü T'den S'ye geçer (`docs/mimari/README.md`).
5. Yeni bulgu `docs/bulgular/B-<n>.md` olarak yazılır ve izinin dosyasına (`GOREVLER.md` ya da `docs/tet-agi.md`) bir satır eklenir; numara `GOREVLER.md`'nin başındaki sayaçtan alınır, sayaç artırılır.
6. Kullanıcı kararı gerekiyorsa izinin dosyasının "Açık sorular" bölümüne S<n> eklenir ve kullanıcıya sorulur. Cevap `docs/kararlar/K<n>.md` olur (`docs/kararlar/README.md` "Yeni karar"); `docs/kurallar.md` (ya da `docs/kurallar-tet-agi.md`) yeni duruma göre düzeltilir.
7. Kalıcı teknik bilgi ilgili `docs/` dosyasına yazılır, görev dosyasına kopyalanmaz. Bir belge eklenir, bölünür ya da adı değişirse dizinler ve atıflar aynı turda güncellenir.

## Değişmez kurallar

- **Proje bağımsızdır.** Alt modül ve kardeş klasöre bağımlılık yoktur; belgeler başka bir projeye atıf vermez (tek istisna README'nin tarihçesidir, K141). Çekirdek bu deponun kodudur; değişikliği burada, görev akışıyla yapılır (K9, K62).
- **Çekirdeğin kuralları bağlar.** Çekirdeğe dokunan her işte `docs/kurallar-tet-agi.md` "2."deki çekirdek kuralları geçerlidir: kesin yüklemler, işlem kabı, artımlı sahne, korunan işaretler, G/Ç'siz ve saatsiz çekirdek (K62).
- **Aynı girdi, aynı ağ.** Aynı girdi ve tohum bit düzeyinde aynı ağı verir; iş parçacığı sayısı sonucu değiştirmez (K4). Kâhin bu deponun sabit dosyalarıdır (`tools/test/fixtures/`). Tutmayan satırda sabit yenilenmez, durulur; yalnız ağ düzenini bilerek değiştiren iş onu gerekçesiyle yeniler ve kullanıcıya bildirir (K10).
- **Geometri çekirdektedir.** Aynı geometrik hesap iki yerde yazılmaz; görüntüleyici ve GPU yalnız görüntüleme dönüşümü yapar (K6). Kural tet ağı ve tet kamerası içindir; nöral görünürlüğün modeli GPU'da koşar (K72).
- **Yerel ve doğrudan.** Uygulama Rust'tır; web teknolojisi ve JS yoktur. Çekirdek doğrudan bağlanır. Yeni dış bağımlılık eklenmeden önce adı, sürümü ve getirdiği ara katman kullanıcıya söylenir (K6, K8).
- **Küçük sahne.** İlk evrelerde (Faz 0, Faz 1) ve Faz 3'te sahneler 10–20 bin üçgendir. Hız karşılaştırması gürültüde kayboluyorsa sahne karşılaştırmayı yapacak boya çıkarılır ve nedeni yazılır (K7, K60).
- **Adlar.** Kodda adlar ve yorumlar İngilizce, belgeler Türkçedir (K2); kökteki `README.md` İngilizcedir (K139). Arayüz varsayılan olarak İngilizcedir, Türkçe seçilir; yeni metin iki dilde yazılır (K136).
- **Kural değişikliği sorulur.** Bir kuralın değişmesi, ilgili oturumda kullanıcının kararıyla olur. Kullanıcının bir soruya verdiği geniş cevap yalnız o soruyu çözer; genel kural yapılmaz.
- **Commit.** Her geliştirme turu, seçilen testler yeşilse tek commit'tir; başlık İngilizce, gövde doğrulamayı yazar. Uzak depo GitHub'dadır (`origin`); oraya yalnız `main` gönderilir, eski geçmişin dalı `private-history` yerelde kalır (K140).

## Kullanıcının çalışma tercihleri

- Kullanıcı Türkçe yazar; cevaplar Türkçedir.
- Hedefli test yeter: etki alanı belli bir değişiklikte tam test kümesi yeniden koşulmaz.
- Ölçüm kısa tutulur: önce örnek durumlar ölçülür; koşu birkaç dakikayı aşacaksa önce sorulur.
- Görüntüleyicide liste ve durum satırı sabit yükseklikli alanda kayar, paneli uzatmaz.
- Görüntüleyicide bir işlem, kullanıcının panellerde seçtiği seçenekleri kendiliğinden değiştirmez.
- `cargo fmt` kullanılmaz: depoda rustfmt yapılandırması yoktur, komut ilgisiz dosyaları biçimler.

Windows'ta betik tuzakları: kesme işareti ya da ters tırnak içeren heredoc ve `node -e` kesilir, heredoc çift ters bölüyü teke indirir; betik dosyaya yazılıp koşulur. Python dosyayı `newline=''` ile yazar (yoksa CRLF). Git Bash "/" ile başlayan argümanı yola çevirir. Uzun koşu `&` ile değil aracın arka plan seçeneğiyle başlatılır. Yorumlayıcı `python`'dur, `python3` yoktur.

## Belge ilkeleri

1. **Bir bilgi tek yerde durur.** Başka yerler kimlikle (K1, T0.2) ya da dosya yoluyla atıf verir.
2. **Bugünkü hâl yazılır.** Tarihçe karar dosyalarında ve arşivde kalır.
3. **İş özetlenerek kapanır.** Biten görev 5–15 satırlık bir sonuçla arşive gider.
4. **Madde güncellenir, dosya baştan yazdırılmaz.**
5. **Arşiv değişmez.** Karar dosyalarında yalnız `Durum:` satırı güncellenir.
6. **Kısa paragraf, kimlikli başlık.** Tablo hücresine paragraf yazılmaz.
7. **Boyut bütçesi:** `CLAUDE.md` ≤ 150 satır; `GOREVLER.md` ≤ 16 KB; görev ve bulgu dosyası ≤ 24 KB; `docs/` altındaki öbür dosyalar ≤ 40 KB. Belge testi denetler (`tools/test/belgeler.test.mjs`); bütçe gevşetilmez.
8. **Belleğe** (Claude auto memory) oturum sonucu yazılmaz. Yalnız koddan ve belgeden çıkarılamayan tuzaklar ile kullanıcı tercihleri yazılır.
9. **Kökte yeni `.md` belgesi açılmaz.** Yeni belge `docs/` altına konur ve `docs/README.md` haritasına eklenir. Tek istisna GitHub için İngilizce `README.md`'dir; görüntüleri `.github/readme/`'dedir (K139).
