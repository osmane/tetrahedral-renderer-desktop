# Girdi parçaları: glb düğümünün tet nesnelerine ayrılması

Tür S (K102, K103, K104; T1.33–T1.36; açık nokta T1.38). CGI dosyasının "nesnesi" (glb düğümü) bir düzenleme birimidir; dönüşümü, malzemesi ve adı vardır, geometrik bir garantisi yoktur. Tet ağının nesnesi ise kenarlarından bağlı, yönlendirilebilir ve kendini kesmeyen bir yüzeydir (`docs/kurallar-tet-agi.md` "2.", "Kapsam"). Bu belge glb düğümünün tet nesnelerine nasıl ayrılacağını ve düğümün görüntüleyicide nasıl grup olarak kalacağını anlatır. Gerekçe ve ölçümler B-19'dadır.

## 1. Tanım

- **Parça.** Düğümün üçgen ilkellerinin üçgenleri, iki ucunun konumları tam eşit bir kenarı paylaşınca aynı kümededir; küme kenar paylaşarak büyür. En büyük küme bir parçadır, her parça bir tet nesnesidir.
- **Tam eşit.** Girdinin dünya konumlarının f64 değerleri eşittir; −0 ile 0 eşittir. Aynı f32 baytları aynı dönüşümle aynı f64'ü verir.
- **Kenar sayısı ve yön birleştirmeyi değiştirmez.** Üç üçgenin paylaştığı kenar da, iki üçgenin aynı yönde kullandığı kenar da kümeyi birleştirir. Böylece hatalı girdi hata olarak kalır: karışık yönlü kapalı kutu tek parçadır ve reddedilir.
- **Köşe birleştirmez.** Yalnız bir köşe paylaşan kümeler ayrı parçadır ve birbirine değen nesnelerdir. Çekirdek değen öğeyi bütün sahipleriyle tek ağ öğesi olarak tutar.
- **Konum eşitliği eşlemeden bağımsızdır.** Ayırma dosyanın konumlarıyla yapılır. Eşleme ve ızgaraya yuvarlama ardından gelir ve bugünkü gibi kalır. Yuvarlamayla birbirine değen parçalar değen nesnedir. glb'nin dikiş köşeleri (aynı konumda ayrı köşeler) parçayı bölmez: kenar konumla eşleşir.
- **Yüzeysiz üçgen.** İki köşesi aynı konumdaki üçgenin yüzeyi yoktur; ön işlem onu düşürür (`dropped_repeated`). Tek kenarıyla (varsa) birleşir; kenar sayımına ve yöne girmez, çevrilmez. Hiçbir kenarı paylaşmayan böyle bir üçgen kendi parçasıdır ve `bos-yuzey` ile reddedilir.

## 2. Yer ve arayüz

- **Çekirdekte** (K6; T1.33). `tetra::surface::split_into_parts` bir `ObjectInput`'u parçalarına ayırır. Parça başına `InputPart` verir: girdisi (`input`; adı ve yalnız kendi köşeleri, girdideki sırayla), girdi köşeleri (`input_vertices`), girdi üçgenleri (`input_triangles`, artan) ve yönü çevrilen üçgenlerinin sayısı (`turned`). Yalnız `ObjectInput::validate` gibi başarısız olur (`girdi-koordinat`, `girdi-indis`). İşlev G/Ç'siz ve saatsizdir; işi üçgen sayısıyla orantılıdır (konumların ve kenar anahtarlarının sıralanması).
- **Tek parçalı girdi değişmez.** En çok bir parçalı girdi olduğu gibi verilir: adı ve bütün konumları, hiçbir üçgenin kullanmadığı konumlar dahil (eşleme onlardan da kurulur, K14). Değişebilen yalnız açık parçanın çevrilen üçgenleridir. Çok parçalı girdide kullanılmayan konum hiçbir parçaya gitmez.
- **`World` değişmez.** Parçalar `add_objects`'e girdi olarak verilir. Doğrudan verilen tek parça olmayan girdi bugünkü gibi `bagli-degil` ile reddedilir; ayırma glb girdisinin ön işlemidir.
- **Görüntüleyicide** (T1.34a). Sahne panelinin açması ve Nesneler panelinin eklemesi okuyucunun nesnelerini `Glb::parts` ile işlevden geçirip parçaları tek çağrıda yükler (`Session::add_glb`). Kesişim yarığı nesnelerden önce verilir (K54). `--glb` betiği aynı yoldan geçer. Okuyucu dosyayı okumaya devam eder; düğüm başına bir `GlbObject` verir. Ayrıntı `glb-ve-nesneler.md` "1."–"3."tedir.

## 3. Yön

- **Açık parça** (bir kenarı tek üçgende kalan). Yönü ilk yüzeyli üçgeninden komşulara yayılarak tek yöne çevrilir; çevrilen üçgenler sayılır ve uyarıdır. Çift yüzlü yaprakta zararsızdır: açık yüzeyin ön yanı yalnız sarılış yönüdür.
- **Yönlendirilemeyen açık parça** çevrilmez; çekirdek `karisik-yon` ile reddeder.
- **Kapalı parça parça parça çevrilmez.** Karışık yönlü kapalı parça `karisik-yon` ile reddedilir. İçe dönük kapalı parça bugünkü gibi bütün çevrilir ("dış yön tersti, çevrildi").
- **Kenar hataları.** Kenarı üç ya da daha çok üçgende olan parça çevrilmez, bugünkü kuralla reddedilir (`manifold-olmayan-kenar` ya da ondan önce bulunan `karisik-yon`).
- **Sıkışmış köşe** yönü değiştirmez: köşesi sıkışmış açık parça da çevrilir, sonra `sikismis-kose` ile reddedilir. Böylece ret, yönün değil köşenin kusurunu adlandırır.
- **Çevirme** üçgenin son iki köşesini değiştirir (`[a, c, b]`), ön işlemin içe dönük yüzeyi çevirmesi gibi.

## 4. Ret, ad, sıra

- **Ret parça başınadır.** Bir parçanın reddi düğümün öbür parçalarını düşürmez.
- **Adlar.** Tek parçalı düğüm adını korur. Çok parçalı düğümün parçaları `<düğüm>/<k>` olur; k 0'dan sayılır.
- **Sıra.** Parçalar ilk üçgenlerinin düğümdeki sırasıyla gelir; nesneler düğüm sırasıyla, düğüm içinde parça sırasıyla. Aynı dosya aynı nesneleri, aynı tohumla aynı ağı verir (K4).
- **Kaynak.** Her parça düğümünü, ilkelini ve girdi üçgenlerini bilir (`glb::Source`'un genişlemesi).

## 5. Grup (T1.34)

- **Düğüm gruptur.** Ad, temel renk (parçalar düğümün rengini alır) ve Nesneler listesinde bir grup satırı: parça, kabul, ret ve yönü çevrilen sayısı.
- **Liste ve seçiciler** (T1.34b; kullanıcının seçtiği düzen). Bir düğüm binlerce parça verebilir (ağaçta 48.000'e kadar). Liste ve seçiciler parçaları tek tek sıralamaz. Nesneler'de "Grup" açılır listesi grupları, oklu "Parça" alanı grubun içindeki parçayı seçer. Listede her düğümün açılıp kapanan bir grup satırı vardır; altında listelenen parçalarının ve seçili parçanın raporu (`glb-ve-nesneler.md` "3.").
- **Satır ve kayıt** (T1.34a). Satır düğümleri ve nesneleri sayar (`dosya: d düğüm, n nesne, k kabul, r ret[; yönü çevrilen c][; ağ dışı a]; …`). Kayda ve listeye retlerin ve ağ dışı nesnelerin ilk 5'i yazılır, fazlası bir satırda kurala göre sayılır; yönü çevrilen parçası olan düğüm başına bir uyarı (`glb-ve-nesneler.md` "2.").
- **Oturumda grup** (T1.34a). `session::NodeGroup`: düğümün adı, parça başına nesne kimliği ya da ret, çevrilen parça sayısı.
- **Grubun birlikte hareketi ertelendi.** Ortak bir dönme merkezi ister: bugün her nesne kendi merkezinin çevresinde döner.

## 6. Etki

- **Sabit girdiler.** 23 glb'den yalnız `corner-sharing-boxes` ayrılır. Beklentisi `sikismis-kose`'den köşeden değen iki kabul edilmiş kutuya döner (T1.34 gerekçesiyle yeniler; K10). `edge-sharing-boxes` (`manifold-olmayan-kenar`) ve `mixed-box` (`karisik-yon`) tek parça kalır, değişmez.
- **Aynı ağ.** Tek parçalı düğümlerin ağı değişmez. Aynı ağ denetimi glb yolunda doğrudan çağrılara da ayırmayı uygular.
- **Odun.** Ağacın 95 odunsu düğümü birer kapalı parçadır; yüklemeleri değişmez.

## 7. Önden ölçülenler

Ölçüm Python'da yazılmış bir ön deneme ile yapıldı: aynı kural, yön düzeltmesi dahil. Çıkan parçalar bugünkü çekirdeğe yüklendi; tohum 1, baştan kurma.

| Girdi | Parça | Yönü çevrilen | Sonuç |
|---|---:|---:|---|
| B-19'un ağacı (105 düğüm) | 245.759 (95 kapalı) | 10.368 parça | yüklenmedi (ölçek, "8.") |
| `tools/test/fixtures/parcalar/yapraklar.glb` (100 dörtgen, tek düğüm) | 96 | 4 parça, 8 üçgen | 96 kabul; yarık kapalı ve w = 0,01'de ağ dışı yok, w = 0,1'de 42 `yarik-bos` |

Ayırmasız yolda aynı örnek bütünüyle `karisik-yon` ile reddedilirdi. 100 dörtgenin 53 çifti birbirini keser; ayrı nesne oldukları için bu sorun değildir. Çekirdeğin ayırması (T1.33) aynı sayıları verir: 96 parça, 4'ünde 8 üçgen; görüntüleyicide w = 0,1'de 42 ağ dışı (T1.34a, `tests/glb.rs`, `tests/objects.rs`).

**Ölçek ve zarf** (T1.35, 2026-11-29). Ağacın 10 yaprak ve çiçek düğümünün parçaları görüntüleyicinin ayırmasıyla (`Glb::parts`) alındı, düğüm ve parça sırasıyla ilk n'i. Bütün ağacın ayrılması 193 ms'dir. Yükleme pencereninki gibidir: tohum 1, yarık nesnelerden önce, baştan kurma kipi, tek `add_objects`. Eşleme bütün ağacın kutusudur (`World::set_frame`); yaprak örneği kendi kutusuyla. Bellek sayan ayırıcıyla ölçüldü: yüklemedeki tepe, yüklemeden öncekinin üstü. Release, masaüstü (K3).

| Parça (üçgen) | Yarık | Yükleme | Tepe bellek | Tet | Ağ dışı |
|---|---|---:|---:|---:|---:|
| 96 (200; yaprak örneği) | kapalı | 0,05 s | 2,8 MB | 7.233 | 0 |
| 96 | w = 0,01 | 0,04 s | 2,3 MB | 4.745 | 0 |
| 96 | w = 0,03 | 0,03 s | 1,5 MB | 2.160 | 37 |
| 96 | w = 0,1 | 0,02 s | 1,4 MB | 1.804 | 42 |
| 4.000 (8.360) | kapalı | 5,0 s | 107 MB | 344.585 | 0 |
| 4.000 | w = 0,01 | 3,1 s | 88 MB | 181.910 | 26 |
| 4.000 | w = 0,03 | 2,4 s | 55 MB | 95.698 | 1.779 |
| 4.000 | w = 0,1 | 2,5 s | 54 MB | 96.549 | 1.851 |
| 16.000 | kapalı | 39,1 s | 425 MB | 1.354.486 | 0 |
| 16.000 | w = 0,01 | 32,0 s | 350 MB | 733.565 | 144 |

- **Ölçek.** Parça 4 kat artınca süre 6,3–10 kat, bellek ~4 kat artar. 64.000 parça kullanıcının kararıyla koşulmadı (K103); tahmini kip başına ~5 dakika ve ~1,7 GB'tır. Ağacın bütünü (245.664 yaprak parçası) sahne boyunun (K7) çok üstündedir.
- **Ret yok.** Bütün parçalar ön işlemden geçer; kayıp yalnız ağ dışıdır, hepsi `yarik-bos`.
- **`yarik-bos` neden** (`world/gap.rs`, `intersect/envelope.rs`). Açık parça yarık kapalıyken de yarıklıdır (K66): yarık kapalıyken hücre düzeyinde, hiçbiri kaybolmaz. Zarfla kabuk, duvarların zarfının dışında kalan kısımdır. Duvarlar kutusu kutusuna değen önceki nesnelerdir. Zarf E = ∪ (T ⊕ C_w)'dir; C_w yarım kenarı w olan eksen hizalı küptür. Kesilen üçgen boyu w'yi aşmayan örgü hücrelerine bölünür, yalnız E'ye değmeyen hücreler kalır. Denemeler sırayla zarf ve kesilen üçgenleri bütün çıkarmadır (`ShellUnit::build_from`); hiçbiri bir şey bırakmazsa nesne ağ dışıdır (`place_unit`).
- **Beklenen davranış, bulgu değil.** w = 0,01'de ağ dışı 26 yaprağın en uzak noktası önceki yapraklardan en çok 2,06 w (Öklid) uzaktadır; w = 0,1'de 1.851'in 23'ü w'yi aşar, en çok 1,53 w. Küp zarf ve hücre payıyla bir nokta ~2√3 w'ye kadar kesilebilir. Yaprakçık 2–8 cm'dir: w = 0,1'de değen yaprak bütünüyle zarfın içindedir.

## 8. Açık noktalar

- **Ölçek ve küçük açık parçalar** (T1.35 ölçtü, "7."; K103, K104). Pencerede glb ağsız açılır, ağı "Tet ağını kur" düğmesi kurar. Düğmenin yanında kurmadan önce sayılar görünür; zarflı kipte parçaların çoğu zarftan küçükse uyarı ve w önerisi de, kuralı bu bölümün ölçümlerindendir. Onay sorulmaz; Kesişim yarığı seçimi değişmez (T1.38 uyguladı; `agsiz-sahne.md` "8."). Küçük parçanın zarfı boyuna göre seçilmez.
- **Kendini kesen parça** (T1.36). Ön işlem yüzeyin üçgen çiftlerini kesin sınar (`surface::check_self_crossing`, `intersect::meet_properly`): ortak köşe ve kenarından başka bir noktada buluşan iki üçgen yüzeyi `kendini-kesen` ile reddeder, iki girdi üçgenini adlandırır. Adaylar kutuları kesişen çiftlerdir: 32 üçgene kadar hepsi, daha büyükte denetim boyunca yaşayan bir kutu ağacından. Eskiden böyle bir parça yerleşmede `kisit-cakismasi` ile ağ dışı kalırdı.
- **Grubun hareketi** ertelendi ("5.").
