# Nöral görünürlük tartışması: ilk tur

Astra ile Opus'un tet kamerasından öğrenilen görünürlük üzerine ilk tur notları ve sentezleri (2026-11-26). Kayıttır, değişmez. Uzlaşının bu depoya göre yazılmış hâli `docs/mimari/noral-gorunurluk.md`'dir; Faz 3 orayı okur.

## 1. Nereden geldi

- Tartışma yanlışlıkla `gpu-shape-overlap-lines` deposunda yürüdü ve orada kaydedildi: `docs/discussions/neural-detection/part1/`, commit'ler `722badf`–`fe7728c`. Kullanıcı aynı gün işin bu depoya ait olduğunu söyledi (K58).
- Dört not buraya değiştirilmeden kopyalandı. Yalnız o deponun karar ve görev dosyalarına giden bağlantılar düz metne çevrildi ve her notun başına okuma notu eklendi.
- O deponun uzlaşı metni (`uzlasi.md`) kopyalanmadı; içeriği bu deponun bakışıyla `docs/mimari/noral-gorunurluk.md`'ye yazıldı.

## 2. Okurken

- Notlardaki "bu depo" `gpu-shape-overlap-lines`'tır: WebGPU sayfası ve kalıcı tet ağı (oranın Faz 4'ü). "Başvuru" ya da "başvuru deposu" bu depodur; "başvuruda T1.30, T1.32" bu deponun görevleridir.
- "Faz 5" o deponun fazıdır; burada karşılığı Faz 3'tür (K58).
- K ve S numaraları o deponundur. Bu depodaki karşılıkları:

| O depoda | Burada |
|---|---|
| K147 (Faz 5 nöral görünürlüktür) | K58 |
| K148 (kabul) | K59 |
| K149 (sahneler) | K60 |
| S130, S131, S132 | K58, K59, K60'ın kaynağı |
| K1 (gerçek geometri) | Çekirdeğin kesin yüklemleri (`CLAUDE.md` "Değişmez kurallar") |
| K2 (hesap GPU'dadır) | Yok; burada geometri çekirdektedir (K6), S47 |
| K3 (çalışma düzeni; başvuruya yazılmaz, yeni bağımlılık önce söylenir) | Bağımlılık için K6, K8 |
| K4 (ölçüm makinesi, RTX 3060) | K3 |
| K5 (CPU kâhini, eşitlikle kabul) | K4, K10 (aynı ağ ve görüşün kâhini) |
| K23 (görünürlük tet ağında kurulur) | Yok |
| K132, K133 (küçük sahne) | K7 |

## 3. Taşınırken değişenler

- **Devir yok.** Orada dışa aktarma ve ilk hız deneyi "başvuru deposunda ayrı bir oturumda" yürüyecekti (oradaki K151, T0.9c). Burada bu deponun görevleridir (T3.1, T3.2).
- **Faz 4'ün askısı** (oradaki K150) ve belgelerin iki ize bölünmesi (oradaki T0.9) o deponundur; alınmadı.
- **Sahne boyu.** Orada sahneler sistemin kaldırdığı boya kadar büyüyebiliyordu. Burada K7'nin 20 bin üçgen sınırı sürer, büyütme sorulur (K60).
- **Çalışma ortamı.** Uzlaşının açık kalanlarındaki "WebGPU sayfası" seçeneği burada yoktur: uygulamada web teknolojisi yoktur (K6).
- **GPU'da görünürlük.** Bu deponun kuralına göre GPU yalnız görüntüleme dönüşümü yapar (K6). Modelin GPU'da koşması model görevinde sorulur (S47).
