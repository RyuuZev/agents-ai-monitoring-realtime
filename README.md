**Bahasa Indonesia** | [English](README.en.md)

# Agents AI Monitoring Real-Time

Dashboard desktop native (Rust + egui/eframe) kecil untuk melihat bagaimana
agen Hermes dan gateway 9router kamu benar-benar dipakai: pemakaian token per
model, request terakhir yang di-route, dan editor aman untuk rantai
`fallback_providers` di `config.yaml`.

Semuanya berjalan **100% lokal**. Dashboard hanya *membaca* database SQLite
dan `config.yaml` milikmu (koneksi read-only, `SQLITE_OPEN_READ_ONLY`). Satu
-satunya pengecualian adalah Fallback Editor: saat kamu menekan
**Save Changes**, ia secara atomik menulis ulang blok `fallback_providers` di
`config.yaml` dan membuat backup terlebih dahulu. Tidak ada telemetri, tidak
ada panggilan jaringan selain probe loopback ke gateway lokal.

## Fitur

- **Overview**
  - 4 kartu KPI responsif: Input tokens, Output tokens, Cache read, Cache hit %
    (dengan mini progress bar).
  - **Breakdown per Model** — token in / out / cache-read dikelompokkan per model
    dan billing provider.
  - **Riwayat Request 9router** — 50 request terakhir dari tabel `usageHistory`
    9router beserta provider, model, jumlah token dan status.
- **Fallback Editor**
  - Ubah urutan / hapus / tambah entri `fallback_providers` (dropdown dari
    daftar model gateway atau input manual).
  - Patch yang menjaga komentar: semua konten di luar blok `fallback_providers`
    dibiarkan utuh byte-per-byte.
  - Penulisan atomik + backup otomatis bertanggal (`config.yaml.bak.…`).
  - `Naik` dinonaktifkan di baris pertama dan `Turun` di baris terakhir untuk
    mencegah edit yang tidak berguna; tombol `Hapus` berstyling destruktif.
- **Live Log** — ekor log agent dengan filter All / Error / Fallback.
- **UI** — tema Light & Dark Bento (tanpa glow neon), font asli Windows
  (Segoe UI / Consolas), kontrol zoom 85 %–150 %, layout responsif yang pas di
  semua ukuran jendela.

## Jaminan lokal & read-only

| Apa | Bagaimana |
| --- | --- |
| Akses SQLite | dibuka dengan `SQLITE_OPEN_READ_ONLY` |
| Baca config | `read_to_string` biasa, hanya `fallback_providers` yang di-patch saat Save |
| Jaringan | hanya `GET http://127.0.0.1:20128/v1/models` (probe gateway lokal) |
| Rahasia | tidak pernah dibaca, tidak pernah disimpan, tidak pernah di-log |

Path diselesaikan dari environment Windows saat runtime — tidak ada yang
di-hardcode ke user tertentu:

| Target | Sumber resolusi |
| --- | --- |
| `state.db` | `%LOCALAPPDATA%\hermes\state.db` |
| `config.yaml` | `%LOCALAPPDATA%\hermes\config.yaml` |
| `agent.log` | `%LOCALAPPDATA%\hermes\logs\agent.log` |
| 9router `data.sqlite` | `%APPDATA%\9router\db\data.sqlite` |
| URL gateway | env `ROUTER_MODELS_URL`, default `http://127.0.0.1:20128/v1/models` |
| font | `%SystemRoot%\Fonts\segoeui.ttf` / `consola.ttf` |

## Kebutuhan

- Windows 10/11
- Toolchain Rust (stable, edition 2024)
- Instalasi [Hermes](https://hermes-agent.nousresearch.com/docs) lokal dan
  (opsional) gateway 9router di `127.0.0.1:20128`

## Build & jalankan (Windows)

```powershell
# dari root repo
powershell -ExecutionPolicy Bypass -File build.ps1
```

`build.ps1` memakai toolchain dari environment/PATH bila sudah ada, dan baru
fallback ke `D:\rust-toolchain` kalau folder itu ada. Lalu ia menjalankan
`cargo build --release -j 2`.

Binary berada di `target\release\agents_ai_monitoring_realtime.exe`.

Jalankan tes:

```powershell
powershell -ExecutionPolicy Bypass -File run_tests.ps1
```

## Struktur proyek

```
src/main.rs          UI, pemuatan data, tema, resolusi path
src/config_patch.rs  patch YAML yang menjaga komentar + save atomik (dengan tes)
build.ps1            pembungkus build release Windows
run_tests.ps1        pembungkus test Windows
```

## Lisensi

[MIT](LICENSE)
