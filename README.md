**Bahasa Indonesia** | [English](README.en.md)

# Agents AI Monitoring Real-Time

Dashboard desktop untuk memantau penggunaan agen Hermes dan gateway 9router dalam satu tempat. Lihat pemakaian token, request terbaru, dan log agen tanpa perlu membuka database secara manual.

Aplikasi ini berjalan secara lokal di Windows. Database dibuka dalam mode baca-saja, dan `config.yaml` hanya diubah jika kamu menyimpan perubahan melalui Fallback Editor.

## Fitur

- **Ringkasan penggunaan** — total token input dan output, cache, serta penggunaan berdasarkan model dan provider.
- **Riwayat request** — hingga 50 request terbaru dari 9router, termasuk model, provider, jumlah token, dan status.
- **Live Log** — pantau log agen dengan filter untuk semua pesan, error, atau fallback.
- **Fallback Editor** — tambah, hapus, dan atur urutan `fallback_providers` di `config.yaml`. Perubahan lain dan komentar di file tetap dipertahankan, serta backup dibuat sebelum file disimpan.
- **Tampilan fleksibel** — tema terang dan gelap, pengaturan zoom, serta layout yang menyesuaikan ukuran jendela.

## Privasi dan akses data

Data tetap berada di komputer lokal. Aplikasi tidak mengirim telemetri dan tidak membaca atau menyimpan secret. Koneksi jaringan hanya digunakan untuk mengambil daftar model dari gateway lokal.

| Data | Lokasi |
| --- | --- |
| Database Hermes (`state.db`) | `%LOCALAPPDATA%\hermes\state.db` |
| Konfigurasi Hermes (`config.yaml`) | `%LOCALAPPDATA%\hermes\config.yaml` |
| Log agen (`agent.log`) | `%LOCALAPPDATA%\hermes\logs\agent.log` |
| Database 9router (`data.sqlite`) | `%APPDATA%\9router\db\data.sqlite` |
| Daftar model gateway | `ROUTER_MODELS_URL`, default `http://127.0.0.1:20128/v1/models` |

Database SQLite dibuka dalam mode baca-saja. Saat kamu menyimpan perubahan di Fallback Editor, aplikasi memperbarui bagian `fallback_providers` secara atomik dan membuat backup bertanggal di samping `config.yaml`.

## Persyaratan

- Windows 10 atau 11
- Rust stable dengan edition 2024
- Instalasi [Hermes](https://hermes-agent.nousresearch.com/docs) lokal
- Gateway 9router lokal bersifat opsional; diperlukan untuk melihat data request 9router dan mengambil daftar model

## Build dan jalankan

Dari direktori utama repository, jalankan PowerShell:

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

Setelah build berhasil, jalankan aplikasi dari:

```text
target\release\agents_ai_monitoring_realtime.exe
```

## Menjalankan tes

```powershell
powershell -ExecutionPolicy Bypass -File run_tests.ps1
```

## Struktur proyek

```text
src/main.rs          UI, pemuatan data, tema, dan resolusi path
src/config_patch.rs  patch YAML yang mempertahankan komentar dan penyimpanan atomik
build.ps1            skrip build untuk Windows
run_tests.ps1        skrip tes untuk Windows
```

## Lisensi

[MIT](LICENSE)
