# Zarflı bağımlılık birimi: büyük bileşenin hücrelere bölünmesi (Z4)

Tür S (K4, K10, K32, K33, K36, K38; T1.16, T1.21). Zarflı kipte bir hücrenin bütün bileşen yerine neyi tuttuğu: bağımlılığın kapanışı, üyelik kuralı, geçişler, sıra, test sürücüsündeki örnek, defterdeki uygulama ve ölçümü ("8."). Zarfın çekirdekteki yolu `rust/tetra/src/world/gap.rs`'in modül yorumundadır; bugünkü üyelik `sahne-hucreleri.md` "3."tedir.

## 1. Sorun

- Hücre, alt kutusuna değen her bileşeni bütün tutar. Defterin bileşeni bütün nesnelerin kutularından bulunur (`intersect::components`, `COMPONENT_GAP`); zarfı bilmez.
- Gömülü şehirde zemin bütün kutuları, genel sahnede büyük gövdeler küçüklerin çoğunu tek bileşene bağlar: her hücre bütün sahneyi tutar ve her pozu atar (B-10, B-13). 50 gövdenin adımı 4 hücrede tek dünyanınkinin 1,36 (şehir) ve 1,47–1,52 katıdır (genel sahne; T1.20).

## 2. Bağımlılık

Zarflı kipte bir nesnenin ağdaki karşılığı üç kurala bağlıdır (`gap.rs`):

- **Tutulma** (`gap::holds`). x, kutusu kutusuna değen önceki bir w onu keserse (`crosses`) tutulur. Kural tek düzeylidir: w'nin kendi durumu önemsizdir. Tutulan x'e onu kesen bir önceki nesne (tanık) yeter. Tutulmayan x'e hiçbir şey gerekmez: olmayan nesne onu kesemez.
- **Tutulmayan nesnenin temsili** düzenlemedendir. Bileşeni (K48), tutulmayan ve ağdaki nesnelerin `COMPONENT_GAP` içinde bağlı kümesidir; yolu ve k'sı ondandır. Tutulan komşu düzenlemenin dışındadır: hücrede olmayabilir.
- **Tutulan nesnenin kabuğu** (`walls_of`, `enveloped`). Duvarları, kutusu kutusuna değen tutulmayanlar ile ondan önceki tutulanlardır, bütün yüzeyleriyle. Zarf duvar üçgenlerinin birleşimidir: x'in hiçbir üçgenine w içinde (L∞) yaklaşmayan duvar kabuğu değiştirmez (`Gapped::cut` boştur). Duvarın temsili ve duvarın duvarları gerekmez; duvarın tutulup tutulmadığı gerekir (sıra kuralı).

**Kapanış.** Bir nesnenin sonucu (temsil ya da kabuk, yarık, ağda olma) şu kümede tek dünyanınkidir:

1. nesnenin kendisi;
2. tutuluyorsa yakın duvarları (yukarıdaki anlamda);
3. tutulmuyorsa düzenleme bileşeni;
4. kümedeki her tutulan nesnenin tanığı, eklenen kalmayana kadar. Tanığı bulunmayan tutulan nesne için bütün önceki komşuları.

Böylece kümedeki her nesnenin tutulma durumu tek dünyanınkidir.

**Örnekler.**
- Duvarların duvarları gerekmez: kabuk duvarların bütün yüzeyini okur.
- Sonradan gelen yarıklı duvar değildir. Sonradan gelen ve tutulmayan nesne duvardır.
- Yarığı biten nesne (zeminden çıkan kutu) düzenlemeye döner: bileşeni hücrede bütün olmalıdır. Sınanan dizide kutunun yarığı gidip geldi; kapanış tuttu.
- Zemin tutulmaz; bileşeni yalnız kendisidir (kutuların hepsi tutulur). Her hücre zemini kendi nesnesi olarak tutar, kutuların hepsini tutmaz.

## 3. Üyelik kuralı

- **Hücrenin nesneleri.** Kendi nesneleri (kutusu giriş uzaklığıyla büyütülünce alt kutusuna değenler) ve onların kapanışı ("2.").
- **Doğruluk kendi nesnelerindedir.** Kendi nesnesinin sonucu tek dünyanınkidir. Kapanıştan gelenlerinki olmayabilir: onlar alt kutunun dışındadır (temsil kutusunun 2⁷ içindedir) ve hücreden çizilmez, raporlanmaz.
- **Ev nesne başınadır.** Ev, nesnenin kendi nesnesi olduğu en küçük hücredir; çizim (`draw.rs` `Source`) ve rapor evdendir. Düzenleme bileşeninin evi en küçük kimlikli üyesinin evidir: temaslar ondandır.
- **Durumlar defterde bulunur** (`Ledger::look`, `relook`). Defter pozlanan nesneleri zaten hazırlar (`prepare_posed`) ve yüzeylerini tutar. Tutulma ve tanık dünyanın kesin işlevleriyle bulunur (`crosses`, `meets`). Yakın duvar bir kutu sınamasıdır: duvarın bir üçgeninin kutusu, nesnenin bir üçgeninin genişlikle büyütülmüş kutusuna değer (`near`). Bu, "2."deki kesin kümenin üst kümesidir ve kapanışı yalnız büyütebilir. Yalnız yüzeyi ya da genişliği değişen nesnelere, kutuları onlarınkine değenlere ve onları tanık ya da duvar sayanlara yeniden bakılır.
- **Zarf kapalıyken** bileşen kuralı kalır. Kip değişince (`Ledger::set_gap`) her hücre önce kipi alır, sonra üyeliği yeni kurala göre değişir.

## 4. Geçişler

- **Hücreye giriş ve çıkış** kendi bölgesiyle olur (giriş ve çıkış uzaklığı, bugünkü gibi).
- **Yarığa girme ve çıkma.** Durumu değişen nesneye ve kutusu ona değenlere yeniden bakılır. Yarığı biten nesnenin bileşeni hücreye girer; yarık alanın tanığı ve yakın duvarları girer.
- **Büyük gövdeye değme.** Değmeye başlayan ya da bırakan nesne yakın duvarları değiştirir. Büyük gövde tutuluyorsa kabuğunun bağımlıları değişir ("6." 1).
- **Bir adımda değişen hücre.** Poz alan nesnenin kendi hücreleri ve onu kapanışında tutanlar (tahmin: 1–4).
- **Sıra.** Yerel kimlikler genel sırayı izler; küçük kimlikli nesne giren hücrede sonrakiler yeniden eklenir (B-13: genel sahnede 213–559 nesne). Kapanışla hücreye giriş sıklaşır. K38: hücre dünyasında yerel kimlik genel kimliktir, olmayan nesneler boş yuvadır (`World::add_objects_at`; T1.21d). Tek dünyanın davranışı değişmedi; yeniden ekleme kalktı.
- **Denge** (T1.8, T1.20). Poz yeni üyelikle sayılır: gömülü şehirde kutu yalnız kendi hücrelerinde sayılır, bölme yeniden kazandırır.

## 5. Örnek uygulama ve ölçüm (T1.16)

- **Sürücü** (`rust/tetra/tests/units.rs`). Durumlar (pozdaki kutular, tutulanlar, tanıklar, yakın duvarlar) tek dünyadan okunur: defterin adımdan önce hesaplayacakları. Hücreler koşunun bütün durumlarının kapanışıyla bir kez yüklenir, nesneler genel sırayla. Hücreler kendi iş parçacıklarında adım atar.
- **Kâhin.** Her adımda her hücrenin kendi nesnesi tek dünyanınkidir: temsil, yarık, ağda olma. Sınanan diziler:
  - gömülü 49 kutu 2×2 ve 3×2'de (kutu satırı boyunca kayar ve zarları geçer, iki kutu birbirinin içinden geçer, kutu zeminden çıkar ve döner, dokuz kutu birlikte döner);
  - küçük genel sahne 2×2'de (24 + 2 gövde, 4 gövde yürür);
  - ölçümün iki sahnesi.

  Hepsi tuttu.
- **Ölçüm** (`the_closure_measured`; release, bir koşu; 2×2, z yukarı, w = 0,1; 50 gövde, 6 adım, ortanca):

| Sahne | Hücre başına nesne | Hücre başına tet | 50 gövdenin adımı: hücreler / tek dünya | Bugünkü üyelik (T1.20) |
|---|---|---|---|---|
| Gömülü 200 kutu | 48–57 / 201 | 5.200–5.940 | 31,5 / 100,1 ms (3,2 kat hızlı) | 139,9 / 102,5 ms; 21.805 tet |
| Genel sahne | 108–159 / 204 | 59.496–73.630 | 1.955 / 1.614 ms (1,21 kat) | 2.175 / 1.431 ms; ~84.000 tet |

- **Gömülü şehirde** kapanış kendi nesnelerinden ibarettir (zemin ve çeyreğin kutuları); hücre 50 kutunun 12–14'ünü adımlar.
- **Genel sahnede** hücre 50 gövdenin 29–43'ünü tutar. Dört büyük gövdenin ikisi öncekileri keser ve tutulur. Kabukları boylarınca yakın duvarlara bağlıdır: dinlenmede 34 ve 11 gövde. Yürüyen gövdeler bu yüzden çok hücreye girer.
- **Önce yanlış giden iki aday** (sürücüde düzeltildi):
  - tutulmayan nesnenin bütün komşularını almak: zemin bütün şehri çekiyordu;
  - tutulan nesnenin bütün önceki komşularını almak: genel sahnede 180–194 nesne.

## 6. Açık noktalar

1. **Tutulan büyük gövde** kabuğu boyunca kesenlere bağlıdır. Kabuğun hücre başına kısmi kurulması büyük üçgende yetmez: üçgenin kesimi bütün üçgene bağlıdır. Adaylar (tahmin): girdinin bölünmesi ya da büyük gövdelerin birbirini kesmemesi.
2. **Yerleşemeyen kabuk** ağa bağlıdır: hücrede başka nesneler varken sonuç ayrılabilir. Sınanan dizilerde olmadı.
3. **Görüş** zarlardan geçerken hücrenin alt kutusundaki ağı okur (`sahne-hucreleri.md` "6."). Zarflı hücrede görüş T1.24'ten beri alınır: kabuklar açık duvardır (`zarda-acik-duvar.md`). Kapanıştan gelen nesnelerin alt kutu dışındaki temsili okunmaz (`zarda-acik-duvar.md` "4."); doğrudan sınaması yoktur, görüşlerin tek dünyanınkiyle eşitliği dolaylı kanıttır.

## 7. Uygulama (T1.21)

- **Defter** (`tetra::sectors`). Pozdaki yüzeyleri ve açıklığı tutar; zarflı kipte nesne başına durumu (`Held`), hücre başına kendi nesnelerini (`Ledger::owns`) tutar. Planda hücrenin hedefi kendi nesnelerinin kapanışıdır; bugünkü nesnelerle farkı çıkarma ve eklemedir. Bölmenin kurduğu hücre yeni bölmenin kapanışını alır. Ev nesne başınadır (`Ledger::home`).
- **Dünya.** `World::add_objects_at` nesneleri kimliklerine alır; `add_objects` aynı yoldur.
- **Görüntüleyici** değişmedi: çizim ve paneller evden, T1.15'in saklanan parçaları üyelik değişince yeniden dolar.
- **Sınanan.** Çekirdeğin zarflı hücre kâhinleri defterle sürülür ve her adımda kendi nesnelerini tek dünyayla karşılaştırır: gömülü 49 kutu 1×1, 2×2, 3×2 ve dengeyle 2×2'de (kalabalık 4 → 8 → 6 → 4 bölünür), küçük genel sahne 2×2, 3×2 ve dengeyle. Hücre şehrin bir kısmını tutar. Görüntüleyicinin hücre testleri yeşildir.

## 8. Ölçüm (T1.21)

`--measure-envelope --no-cities --widths 0.1` (bir koşu, release, y yukarı; ms):

| Sahne | Hücre | Tek gövde | 10 / 50 / 200 gövde | Tet |
|---|---|---|---|---|
| 200 kutu | 1 | 1,84 | 22,3 / 109,1 / 386 | 21.805 |
| 200 kutu | 4 (2×2) | 2,00 | 8,5 / 39,3 / 67,8 | 22.275 |
| 200 kutu | 12 (4×3) | 1,77 | 5,3 / 21,1 / 73,9 | 27.576 |
| Genel sahne | 1 | 9,44 | 182 / 1.590 / 2.658 | 87.315 |
| Genel sahne | 4 (2×2) | 9,08 | 233 / 2.053 / 12.411 (2 adım) | 310.450 |
| Genel sahne | 12 (4×3) | 13,9 | 464 / 4.195 / 16.664 (2 adım) | 889.975 |

- **Standart sahnede** 50 kutunun adımı 4 hücrede tek dünyanınkinden 2,8, 12 hücrede 5,2 kat hızlıdır (T1.20'de 1,36 kat yavaş). Tek kutu 4 hücrede tek dünyanın 1,09 katıdır. Hücrelerin toplam teti 87.220'den 22.275'e indi.
- **Pencerede** (`--measure-frame 200 --cells 12`): tek kutunun oynatması 3 s'de 194 adım (tek dünya 194), bir çeyrekteki ve yayılmış 200 kutunun adımı 76–78 ms; dikey eşlemesiz evrelerin en uzun karesi 7,1 ms.
- **Genel sahnede** 50 gövde bugünkü kadardır (2.175'ten 2.053 ms'ye); 200 gövde tek dünyadan yavaştır. Hücre sahnenin çoğunu tutar: tutulan büyük gövdeler ("6." 1; B-13).
