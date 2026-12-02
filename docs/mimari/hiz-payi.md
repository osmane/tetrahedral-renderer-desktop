# Kusursuz etiketle hız payı

Tür S (T3.2a; K58, K59, K60, K68). Faz 3'ün çizim yolları (`noral-gorunurluk.md` "4.") T3.1'in kaydındaki kusursuz etiketlerle çizilir ve klasik yolla karşılaştırılır. Kod `rust/tetra-viewer/src/paths.rs`; kaydın biçimi `etiket-kaydi.md`'dedir.

## 1. Yöntem

- **Komut.** `tetra-viewer --measure-paths <kayıt> [--runs <n>] [--backend dx12|vulkan]` (`main.rs`'in başı). Kayıt hücreli olmalıdır (`--export-labels … --cells`). Başsız bir wgpu aygıtı kaydın her karesini ekran dışı 1920 × 1080 hedefe (Rgba8, tek örnek) dört yoldan çizer.
- **Hazır veri.** Her yolun bütün karelerdeki üçgenleri ölçümden önce GPU'dadır (`noral-gorunurluk.md` "4.": hazır parça). Ölçülen yalnız çizimdir.
- **Süre.** Bir karenin dört geçişi tek gönderimdedir; her geçiş GPU zaman damgasıyla başından sonuna ölçülür, hedefin ve varsa derinlik tamponunun temizlenmesi dahil. Kare 7 kez çizilir, ortanca alınır; ölçümden önce 30 kare ısınma.
- **Renk** yüzün kimliğidir (`oracle::id_bytes`). Kamera kaydın gözü ve bakışıdır; derinlik ters, f32'dir.
- **Yakın düzlem** 10⁻⁶'dır (görüntüleme birimi). Tet kamerasının yakın düzlemi yoktur; pencerenin 10⁻⁴'lük düzlemiyle 1.600 blokta kutuya iniş karelerinin görüntüsünün %12,5'i kırpılıyordu (B-18).

| Yol | Çizilen | Derinlik tamponu |
|---|---|---|
| Klasik | Sahnenin bütün üçgenleri, arka yüzler ayıklanır | Var |
| A | Karede görünen yüzlerin üçgenleri | Var |
| B | Parçaların hücreleri, yelpaze | Yok |
| C, alt sınır | Bütün görünen yüzlerin üçgenleri, kısmi yüzlerin hücreleri (kaydın kırpması; süresi sayılmaz) | Yok |

- **Doğruluk.** Her yolun görüntüsü öğretmeninkiyle karşılaştırılır: bütün sahne, derinlik testiyle, ayıklamasız (GPU kâhininin yüzey görüntüsü). Ölçüt kare başına doğru piksel oranıdır: öğretmenin ya da yolun yüz boyadığı pikseller arasında yüz kimliği aynı olanların payı. Çizimin sınamasıdır; modelin kabulü geometriktir (K73). Ayrıca kare başına boş (öğretmenin boyadığı, yolun boş bıraktığı), fazla ve birden çok kez boyanan (toplamalı karışımla sayılır) pikseller.
- **Sahne.** Ayrık, zeminli şehir, tohum 1, zarf w = 0,01, kayıtlı yolun 300 karesi (`etiket-kaydi.md` "1."): 100 blok ve, pay boyla nasıl değişiyor diye, 400 ve 1.600 blok (20 bin üçgenin içi; K7, K60); K68'le 6.400 ve 25.600 blok. Ölçüm makinesi (K3), RTX 3060, Vulkan.

## 2. Süre

Bütün yolda kare başına GPU süresi (ms); parantezde klasiğin ortalamasına göre kazanç.

| Blok (üçgen) | Klasik: ortalama | %95 | A | B | C, alt sınır |
|---|---|---|---|---|---|
| 100 (1.212) | 0,054 | 0,083 | 0,040 (%26) | 0,030 (%44) | 0,030 (%44) |
| 400 (4.812) | 0,068 | 0,097 | 0,048 (%30) | 0,034 (%50) | 0,034 (%50) |
| 1.600 (19.212) | 0,087 | 0,124 | 0,055 (%37) | 0,037 (%58) | 0,036 (%58) |
| 6.400 (76.812) | 0,086 | 0,122 | 0,053 (%39) | 0,037 (%57) | 0,037 (%57) |
| 25.600 (307.212) | 0,130 | 0,172 | 0,059 (%55) | 0,039 (%70) | 0,038 (%71) |

- **Üçgenler** (kare başına ortalama). A 71, 142, 194, 202, 233; B 599, 1.245, 1.652, 1.734, 2.062; C 518, 1.083, 1.434, 1.493, 1.773. Görünen geometri boyla az büyür: 25.600 blokta klasiğin üçgenlerinin %0,7'si (B).
- **Bölümler** (100 blok). Kazanç sokakta en küçüktür (A %11, B %27), kutuya inişte en büyüktür (A %45, B %57). Şehrin üstünde A %9, B %35.
- **Tekrar.** İkinci Vulkan koşusu %1 içinde. DX12'de klasik 0,050 ve 0,075 ms (100 ve 1.600 blok); kazançlar A %25 ve %30, B %46 ve %56, C %46 ve %56.
- **Mutlak kazanç** (kare başına). B: 24, 34, 51, 49, 91 µs; A: 14, 21, 32, 33, 71 µs.
- **Etiketin süresi.** Tet kamerasının görüşü 10 işçide ortanca 21 ms (6.400 blok) ve 111 ms (25.600 blok), en uzun 0,2 ve 1,6 s (`etiket-kaydi.md` raporu).

## 3. Doğruluk

| Blok | Klasik ve A: ortalama | en kötü %5 | B: ortalama | en kötü %5 | B: boş, katmanlı piksel |
|---|---|---|---|---|---|
| 100 | %99,9997 | %99,9945 | %99,9993 | %99,9926 | 2, 2 |
| 400 | %99,9999 | %99,9976 | %99,9994 | %99,9960 | 3, 4 |
| 1.600 | %99,9999 | %99,9988 | %99,9993 | %99,9965 | 4, 5 |
| 6.400 | %99,9998 | %99,9968 | %99,9992 | %99,9945 | 5, 6 |
| 25.600 | %99,9998 | %99,9954 | %99,9990 | %99,9935 | 6, 7 |

- A'nın görüntüsü klasiğinkidir; ikisinin öğretmenden farkı kenarlardaki eşit derinlikli piksellerdir (arka yüzün kazandığı). En kötü kare 100 blokta %99,93'tür ve dört yolda aynıdır: fark öğretmenin kendisindedir.
- C'nin sayıları B'ninkilere eşit ya da biraz iyidir. Fazla piksel kare başına 1'in altındadır.

## 4. Okuma

- **Pay oranda vardır.** Kusursuz etiket her boyda çizimi %20'den çok kısaltır: A %26–55, B ve C %44–71. Pay boyla büyür.
- **Payın kaynağı derinlik tamponudur.** B, A'nın 8 katı üçgen çizer ama A'dan hızlıdır; 1080p'de tamponun temizlenmesi ve sınanması üçgen sayısından pahalıdır. Klasik 250 kat üçgenle (1.212'den 307.212'ye) yalnız 0,054'ten 0,130 ms'ye çıkar.
- **Mutlak pay küçüktür.** Kazanç kare başına 14–91 µs'dir; 307 bin üçgende bile 0,1 ms'nin altındadır. Etiketi veren tet kamerası görüşü aynı yolda 10 işçide ortanca 2,2 ms'dir (`etiket-kaydi.md` "5."), kazancın 40–150 katı. Hız kapısı ("5.") modelli yolun kusursuz kazancın en az yarısını korumasını ister: model, kırpma ve çizim verisi birlikte 100 blokta 7–12 µs, 1.600 blokta 16–25 µs'de kalmalıdır (hesap). 25.600 blokta bütçe 35–45 µs'dir; etiketi veren görüş 111 ms'dir.
- **Büyüme** (hesap). 1.600'den 25.600 bloğa klasik üçgen başına ~0,15 ns ekler. Doğrusal giderse 1,2 milyon üçgende (102.400 blok) ~0,3 ms, 25 milyonda ~4 ms'dir; kazanç milisaniyeye ancak milyonlarca üçgende çıkar.
- **Pencerenin karesi.** Gezinirken pencerenin karesi (standart sahne, 200 kutu) ortanca 0,66 ms'dir (`gezer-kamera.md` "6."); 24 µs onun ~%4'üdür (hesap). Kapının "toplam kare"si çizim geçişi mi, pencerenin bütün karesi mi, açıktır ("5.").

## 5. Açık noktalar

- **Daha büyük şehir.** 102.400 blok (1,2 milyon üçgen) sıradaki boydur; yükleme ~1,5 dakika, 300 görüş birkaç dakika tutar (tahmin), önce sorulur (K68).
- **Kapının okunuşu.** "Toplam kare" çizim geçişi midir, bütün kare mi? K68 belirlemedi; sonuç kullanıcıya sunulur.
- **C'nin çalışan kırpması** (T3.2b). C'nin alt sınırı oranda kapıyı geçer; kırpmanın süresi kazancın yarısını (12–45 µs) geçerse C durur.
- **Klasik yol** yalnız standart derinlik testidir; Hi-Z bu depoda yoktur.
- **Hedef** (K69). Faz 3'ün hedefi asset akışı ve pop-in'dir (`akis-ve-pop-in.md`); bu belgenin ölçtüğü çizim geçişidir. Daha büyük şehir ve T3.2b T3.6'dan sonradır ve çizim yolu ürün olacaksa yapılır (K70); T3.6'nın payı akıştadır.
