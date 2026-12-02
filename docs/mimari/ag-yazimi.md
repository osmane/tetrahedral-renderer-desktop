# Ağ yazımının paralelliği (P3): kâğıt

Tür S (K4, K9, K10, K32, K33, K36, K40, K41; T1.19, T1.22). Zarflı adımın en büyük payı olan ağ yazımının (kabukların silinmesi ve yerleşmesi) bir dünyanın içinde paralel yapılması: ölçüm, tasarım, belirlenimcilik, geri alma, çalışma alanları, çakışma, beklenen kazanç ve hücrelerle karşılaştırma. Uygulaması T1.22'dir (K40): bağımsız birimler ve katman kodda, paralel yol kapalıdır (K41); "3.1" ve "3.2" uygulamanın sadeleştirdiği biçimdedir. "hesap" ve "tahmin" yazan sayılar ölçülmedi.

## 1. Dayanak

- **Yazım asıl paydır.** Zarflı adımın %44–81'i ağ yazımıdır (`zarf-compute.md` "3."). Standart sahnede 200 kutunun birlikte adımında silme %49, yerleşme %29'dur (`zarf-hizi.md` "4.").
- **Kurma paralel.** T1.17'den beri kabuklar iş parçacıklarında kurulur; yazım tek elden kalır (`zarf-compute.md` "6.1").
- **Hücreler yazımı paralel yapar** ama yalnız gövdeler farklı hücrelerdeyken. Büyük gövdelerin sahneyi bağladığı genel sahnede hücre sahnenin çoğunu tutar (B-13).
- **İşlem kabı.** Her ağ işlemi önce salt okunur bir plan, sonra yazmadır (`docs/kurallar-tet-agi.md` "2."; `rust/tetra/src/ops.rs`). Bir nesnenin işlemleri birbirine bağlıdır: her eklemenin planı öncekinin yazdığı ağı okur.

## 2. Ölçüm (T1.19)

`--measure-plans` (`docs/test-ve-dogrulama.md` "1."): standart sahne (200 kutu, w = 0,1) tek dünyada, tek iş parçacığında; yayılmış 200 kutu birlikte, 6 adım; adım başına ortalama, ms. Evreler çekirdeğin kancasıyladır (`World::set_probe`). İşlem kabının parçaları da öyle (`ops::set_op_probe`: plan, yazma; çekirdek saat okumaz, kanca ağı değiştirmez).

| Adım | Silme | Değişiklik | Kurma | Yerleşme | Kalan evreler | Ağ işlemi | Kabın planı | Kabın yazması | İşlemler arası |
|---|---|---|---|---|---|---|---|---|---|
| 333,0 | 179,6 | 0,6 | 43,9 | 107,0 | 1,9 | 20.049 | 53,3 | 73,0 | 160,8 |

- **Silme, değişiklik ve yerleşme** adımın %86'sıdır (287,2 ms).
- **Yazma** (kabın yazması: yuvalar, komşuluk, işaret, sahip, günlük notu, ipuçları) bunun %25'idir.
- **Salt okunur iş %75'tir** (214 ms): kabın planı ve işlemler arası. İşlemler arası, ağı okuyan aramalar ve kararlardır. Köşe silmenin planı (`Remover::load`, `plan_fill`: yıldız, hediye sarma, kesin yüklemler) kabın dışında yapılır, kabın planı boştur. Yürüyüşler, kurtarmanın aramaları ve günlüğün açılıp kapanması da oradadır; günlüğün payı ayrıca ölçülmedi.
- **Kancanın bedeli.** İşlem başına iki saat okuması, adımda ~1–2 ms (tahmin).

## 3. Tasarım

### 3.1 Birim ve tur

- **Birim nesnedir:** bir kabuğun silinmesi ya da yerleşmesi, değişikliğin bir bileşeni. İşlem düzeyinde paralellik yoktur ("1.").
- **Tur.** Turun bütün birimleri turun başındaki ağı okur. Her birim kendi yazılarını özel bir katmanda tutar: katman ağın üstünde okunur, ağa yazılmaz. Birimin çıktısı yazı listesi, okuma kümesi ve yazma kümesidir.
- **İşleme.** Birimler kimlik sırasıyla, tek elden işlenir (T1.22c).
  - Okuma kümesi, turda kendinden önce işlenen birimlerin yazma kümesiyle kesişmeyen birimin yazıları ağa yeniden oynatılır.
  - Kesişen birim (ve havuzu biten birim, "3.2") sonraki tura kalmaz: sırası gelince sıralı yoldan, ağın o anki hâlinde koşar. Böylece sonuç, aynı birimlerin kimlik sırasıyla sıralı koşusunun ağıdır; kâhin sıralı yoldur.
- **Kümeler.** Okuma kümesi, yürüyüşlerin geçtiği ve planların okuduğu tetler ve köşelerdir. Yazma kümesi, kaldırılan ve kurulan tetler, değişen köşeler ve kayıtlardır.

### 3.2 Belirlenimcilik (K4)

- **Sonuç zamanlamadan bağımsızdır.** Kümeler ve işleme sırası iş parçacığına bağlı değildir; hangi birimin sıralı yoldan yeniden koştuğunu kümeler belirler, zamanlama değil.
- **Yuvalar birimin havuzundandır** (T1.22a; `Mesh::pools`). Toplu iş (bir değişikliğin silmeleri ya da yerleşmeleri) başlarken her birime sırayla bir havuz verilir: tetler, köşeler ve yüzeyler için serbest listenin tepesinden dilim, liste bitince dizilerin sonuna eklenen boş kayıtlar; yeni kısıt kesimleri için bir kimlik aralığı. Birim kendi bıraktığı yuvaları önce kullanır (son giren ilk çıkar); havuzu biterse dizinin sonuna ekler, kimlikleri biterse toplu işin aralıklarından sonrakini alır. Artan yuvalar toplu işin sonunda birim sırasıyla serbest listeye döner; artan kimlikler kullanılmaz. Kesim kimlikleri günlüğe ve hata iletilerine de yazıldığı için işlemede yeniden numaralanamaz. Planın yuva numaraları son numaralardır: simgesel numara ve yuva numarasına bakan kararların (eşitlikte küçük kimlik, yuvaya göre sıralı kümeler) dökümü gerekmez. Havuzu biten birimin dizi sonundaki yuvası önceki birimlere bağlıdır: o birim sıralı yoldan koşar ("3.1").
- **Rastgelelik.** Her birimin yürüyüşçüleri ve çalışma alanları (`Remover`, `Inserter`, `Lifter`) dünyanın tohumuyla yeniden başlar (`reseed`).
- **Yürüyüşün başlangıcı.** Bir kabuğun ilk yürüyüşü toplu işin başındaki ağdan ve yerleşimlerden seçilen tetten başlar (`near_tet`; yoksa ağın en yeni köşesinin teti). Sırası geldiğinde etkin değilse en yeni köşenin tetinden başlar; bu okuma da okuma kümesine girer.
- **Sahip kümeleri ve günlük.** Birimde sıfıra düşen sahip kümeleri birimin sonunda boşalır, günlük birimin sonunda kısaltılır. Sayaçlar birimler arasında toplanır; sıfır denetimi işlemede yapılır (T1.22c). İşlem numaraları (`op_seq`, yeni kayıtların doğum numarası, günlük satırları) kararlara girmez: işlemede ağınkilerin ardından numaralanır.
- **Bugünkü ağ korunmaz.** Yürüyüşlerin rastgeleliği ve yuva sırası değiştiği için yarık kipinin ağı T1.22a'dan önceki sıralı ağdan farklıdır. Ağ düzeni bilerek değişti: `yarik.txt` gerekçesiyle yenilendi (K10).

### 3.3 Geri alma günlüğü

- **Planın günlüğe girmesi gerekmez.** Plan ağa yazmaz; katman birimin geri alma günlüğüdür, atılırsa iz kalmaz.
- **İşleme** bugünkü günlüğe yazar; değişikliğin günlüğü, bileşen işaretleri ve katlama sürer.
- **Hata basamakları sıralıdır.** Yerleşemeyen kabuğun sonraki denemeleri ve bileşenin basamakları sırası gelince bugünkü sıralı yoldan geçer (T1.17'nin tek bağı gibi; `zarf-compute.md` "6.1").

### 3.4 Çalışma alanları

- `Walker`, `Inserter`, `Remover`, `Lifter` ve damgalı işaretler (`mesh::Marks`) iş parçacığı başınadır, görüşün `WedgeFlood`'u gibi.
- Damgalı işaretler yuva numarasıyla dizinlenir; havuzun yuvaları dizilerin içindedir.
- Okuma kümesi birim başına damgalı işaretlerle tutulur.

### 3.5 Okuma arayüzü ve katman (T1.22b)

- **Arayüz.** Birimin yolundaki kod (yürüyüşler, ekleme, silme, döndürmeler, kısıt ve yüzey kurtarma, kabuğun çıkarılması, sahiplik, işlem kabı) ağı `MeshRead` ile okur, `MeshWrite` ile yazar (`rust/tetra/src/mesh/store.rs`). Kod bu ikisi üzerinde geneldir: ağın kendisi için derlenen yol eskisidir. Her işlemin ortak yazıları (yeni tet, bırakılan tet, yeni tetlerin bağlanması, ipuçları, tetin sahip kümesi) bir kez, bu ilkellerin üstünde yazılıdır.
- **Katman** (`mesh::Layer`, `rust/tetra/src/mesh/layer.rs`). Birimin yazıları katmanda kalır; ağdan okuduğu tetler, köşeler, yüzeyler, kesimler, yan tablo, derin noktalar, açık nesneler ve sahip kümeleri not edilir. Tet ve köşe yuvalarının girdileri iş parçacığının alanında damgalıdır (`LayerSpace`): yeni birim O(1)'de başlar. Kopyalanarak yazılan kayıt okunmuş sayılır.
- **İşleme** (`Mesh::commit_layer`). Katman ağa birimin orada yazacağı gibi yazılır ve birim `unit_end` gibi kapanır: sıfıra düşen sahip kümeleri boşalır, günlük kısaltılır. İşlem numaraları ağınkilerin ardından gelir. Denetim açıksa (`check_level`) birimin yazdığı tetler L1'den geçer.
- **Not edilmeyen okumalar** geçerli bir ağda hiçbir karara girmez: dizilerin boyları ve etkin tet sayısı yalnız yürüyüşlerin sınırıdır (`walk::locate`), ağın kesimi olup olmadığı yalnız kısayoldur.
- **Geç birim.** Havuzunun ötesinde yuva, aralığının ötesinde kimlik ya da yeni sahip kümesi alan birim öncekilerin bıraktığını alır (`LayerOut::late`): işlenmez, ağda yeniden koşar ("3.1").
- **Sıralı katman yolu** (`World::set_unit_path(UnitPath::Layered)`): her birim öncekilerin bıraktığı ağın üstündeki katmanda koşar ve işlenir. Kesişme dizilerinde, standart sahnenin küçük boyunda ve küçük genel sahnede ağ özetleri doğrudan yolunkidir (`rust/tetra/tests/layers.rs`).
- Okuma başına ek iş: katmanda arama ve işaret. Salt okunur iş %30–60 uzar (tahmin; T1.22c ölçer).

### 3.6 Çakışma oranı (ölçüldü, T1.22c)

Kâğıdın tahmini seyrek yerleşimde %5–20'ydi (komşu kutuların bölgeleri ayrık sayıldı). Ölçüm bunu tutmadı.

- **Paralel yol** (`--measure-writes`; standart sahne, yayılmış 200 kutu, tek dünya, 6 adım, ortanca): adım başına 400 birimin (200 silme, 200 yerleşme) 398'i yeniden koşar, hiçbiri havuzunu aşmaz. Adım 1 iş parçacığında doğrudan 343,7 ms, 10 iş parçacığında doğrudan 313,9 ms, katmanlarla 486,5 ms.
- **Çakışma çizgesi** (`the_conflicts_of_the_standard_scene`, `--ignored`): toplu işin birimleri aynı ağda koşar; k birimi j'nin yazdığı bir teti okuduysa j'ye değer. Her birim bütün öbürleriyle karşılaştırılır.

| Hareket eden | Toplu iş | Okunan / yazılan tet (birim başına) | Değdiği birim (ortalama, en çok) | Parsel uzaklığı | Renk | Tur |
|---|---|---|---|---|---|---|
| 200 | Silme | 387 / 387 | 27,5 / 57 | 1–10 (çoğu 1–3) | 16 | 16 |
| 200 | Yerleşme | 110 / 103 | 199 / 199 | 1–14 | 200 | 200 |
| 100 | Silme | 376 / 376 | 12,8 / 30 | 1–9 | 10 | 10 |
| 100 | Yerleşme | 655 / 355 | 39,8 / 62 | 1–14 | 34 | 30 |
| 50 | Silme | 373 / 373 | 5,3 / 12 | 1–8 | 6 | 6 |
| 50 | Yerleşme | 738 / 370 | 17,5 / 26 | 1–14 | 17 | 15 |
| 25 | Silme | 371 / 371 | 2,9 / 6 | 1–7 | 4 | 4 |
| 25 | Yerleşme | 744 / 369 | 8,2 / 14 | 1–13 | 9 | 9 |

- **Bütün kutular hareket edince** yerleşmeler tamamen sıralıdır. Bütün kabuklar çıkınca şehrin üstü birkaç büyük tetle dolar. Her kabuğun ilk eklemelerinin oyuğu bu tetleri alır: aynı tetleri 200 birimin hepsi yazar.
- **Silmeler** komşu kabukları bağlayan tetlerden çakışır. Şehrin üstündeki uzun tetler 10 parsel uzaktaki kabuğu da bağlar.
- **Yerleşmelerin okuması yazmasının iki katıdır.** İlk yürüyüş, toplu işin başında en yakın yerleşimli nesneden (çoğu zaman zemin) başlar ve öbür kutuların bölgelerinden geçer. Uzak çakışmaların çoğu buradandır.
- **Kimlik sırasıyla işleme** ("3.1") bir birimi, kendinden önceki birimlerden hiçbiri ona değmiyorsa işler. Komşular kimlikte de yakın olduğu için (parseller satır satır) değen birimin hemen hep önünde bir komşusu vardır; 25 kutuda bile birimlerin çoğu yeniden koşar (hesap: ortalama 2,9 komşunun yarısı önde).
- **Turlar** (kâğıdın ilk biçimi: değen birim sonraki tura kalır) silmelerde 4–16 tur verir; ama sonuç sıralı yolunkinden ayrılır ve tek iş parçacığı da turları koşmak zorunda kalır (K4).

### 3.7 Beklenen kazanç (hesap, tahminlere dayanır; ölçüm tutmadı)

Aşağıdaki hesap "3.6"nın %10'luk tahminine dayanır; ölçülen çakışmayla standart sahnede kazanç yoktur, adım uzar ("3.6"). Yazma sıralı kalır (Amdahl). Salt okunur iş katman bedeliyle (×1,3–1,6) 10 işçide ~6 kat hızlanır; bu, görüşün kamalarının ölçeğidir (`olcum-tabani.md` "4."). Çakışan birimler sonraki turda yeniden planlanır.

| Sahne | Bugün silme + yerleşme | P3 ile | Kare |
|---|---|---|---|
| Standart, yayılmış 200 (çakışma %10) | 287 ms | 73–95 yazma + 46–57 plan + ~5 tur = 125–160 ms | ~1,8–2,2 kat kısa |
| Genel, 50 gövde (çakışma %30–60) | Ölçülmedi; adım 1.366 ms (10 işçi) | — | ~1,2–1,4 kat kısa (tahmin) |

- **Tek gövdenin adımı** hızlanmaz: tek birimdir.
- **Hücrelerin içinde** P3, hücre başına kalan iş parçacıklarını kullanır (4 hücre 10 iş parçacığında): ~1,2–1,5 kat daha (tahmin).

## 4. Karşılaştırma: hücreler, ince bölme, zarflı üyelik

Ölçülen (T1.17, 10 iş parçacığı; ms):

| Sahne | Hareket | Tek dünya | 4 hücre | Kaynak |
|---|---|---|---|---|
| Standart, 200 kutu | Yayılmış 200 kutu | 281,6 | 52,5 | `zarf-compute.md` "6.1" |
| Standart, 200 kutu | Bir çeyrekte toplanan 200 kutu (pencere) | 301,8 | 60,0 | `--measure-frame 200` |
| Genel sahne | 50 gövdenin yürüyüşü | 1.366 | 1.473 | `zarf-compute.md` "6.1" |

- **Bölünebilen sahne** (seyrek ya da bir bölgede toplanan ama zarla ayrılabilen gövdeler): hücreler 5 kat verir. T1.16'nın üyeliği (K38) hücreye yalnız kendi nesnelerini ve kapanışlarını verir; denge kalabalık hücreyi böler (T1.8, K35). P3 tek dünyada ~2 kattır (hesap); hücrelerde ek kazancı küçüktür.
- **İnce bölme.** Eşikler (T1.8: bölme 32 poz) küçülünce kalabalık daha çok bölünür. Denge yalnız sıcak hücreyi rahatlatan zarı ekler (K35); zar gövdeleri ayıramıyorsa bölme durur. Bölünebilen sahnede ince bölme hücre sayısıyla kazandırır; bölünemeyende kazandırmaz.
- **Bölünemeyen yoğun örtüşme** (genel sahne: büyük gövdeler sahneyi bağlar, her hücre sahnenin çoğunu tutar): hücreler kazandırmaz (B-13). Orada tek yol P3'tür; çakışma yüksek olduğundan kazancı da düşüktür (~1,2–1,4 kat, tahmin).
- **Yoğunluk eşiği.** Gövdeleri zarla ayrılabiliyorsa hücreler; ayrılamıyorsa P3. Ayrılamayan durumun asıl nedeni büyük gövdenin kapanışıdır (B-13). Onu daraltan bir üyelik, P3'ten önce denenecek daha ucuz yoldur (tahmin).

## 5. Açık noktalar

1. **Çakışma oranı** ölçüldü ("3.6"): standart sahnede birimlerin hemen hepsi değer. Paralel yol kapalı kaldı (K41). Yeniden tasarım (nesne başına tek birim, yerel ilk yürüyüş, renkli sıra; ağ düzeni yine değişir) açılmadı.
2. **Bugünkü sıralı ağı koruyan bir düzen bulunamadı**: P3 sabit dosyaları yeniletir (K10).
3. **Okuma arayüzünün bedeli** ayrıca ölçülmedi: yeniden koşmalar onu örter ("3.6"). Yuva numarasına bağlı kararların dökümü havuzlarla gereksiz oldu ("3.2").
4. **Değişikliğin bileşenleri** (yarıksız nesnelerin yerel güncellemesi) aynı tasarıma girer; genel sahnede adımın %17'sidir (`zarf-hizi.md` "4."). Bileşen sırası ve basamaklar ayrıca düşünülmelidir.

## 6. Öneri

Soru S31'di. Seçenekler aşağıdadır; kullanıcı 3'ü seçti (K40, T1.22). Ölçülen çakışmadan sonra S32'de T1.22 (a) ve (b) ile kapandı, paralel yol kapalı kaldı (K41).

1. **Uygulanmaz; kâğıt kalır.** Bölünebilen sahnede hücreler P3'ten çok verir. Bölünemeyen yoğun örtüşmede önce büyük gövdenin kapanışı (B-13) ele alınır.
2. **Önce çakışma ölçülür** (sayaç, "3.6"), sonra karar verilir.
3. **Uygulanır:** okuma arayüzü ve katman, tur ve işleme, sabit dosyaların yenilenmesi; görev aşamalarıyla yazılır.
