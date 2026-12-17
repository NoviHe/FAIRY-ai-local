# FAIRY ai local
Revisi R1 | 14 Desember 2026 WIB | Windows x64, Ryzen 5 3600XT, RAM 16 GB DDR4 3066 MT/s, RTX 2060 6 GB.

FAIRY adalah asisten desktop Windows berbasis Rust dan GPUI. Chat lokal menggunakan llama.cpp CUDA. Repository ini memuat source, skrip pengujian, dan blueprint pengembangan.

Model GGUF, runtime lokal, kredensial, database, dan hasil pengujian privat disimpan terpisah dari source publik. Perintah build offline di bawah ini mengasumsikan toolchain dan cache dependensi lokal sudah disiapkan.

## Cara mulai
1. Cadangkan proyek Python lama di luar repo baru; jangan hapus atau menimpa database. Buat direktori/repo baru mis. Project-FAIRY-Rust dengan persetujuan. Salin seluruh isi ZIP ke root proyek baru. Jika AGENTS.md telah ada, merge instruksi yang masih relevan.
2. Buka Codex CLI baru dari root tersebut; mulai dari audit F0. Jangan install/download, menjalankan engine atau mengubah sistem tanpa persetujuan.
3. Baca AGENTS.md, dokumen arsitektur Rust dan blueprint fase aktif. Gunakan gate pada tabel ini. Tidak perlu memuat seluruh dokumen ke context setiap kali.
4. Setiap fase selesai, minta laporan aktual dan review, bukan sekadar klaim selesai.

## Jalankan chat lokal

Dari `D:\FAIRY-Rust`:

```powershell
powershell -NoProfile -File scripts/fairy-cargo.ps1 build --locked --offline --workspace
.\target\debug\fairy-desktop.exe
```

Desktop Windows memulai llama.cpp CUDA saat chat pertama dikirim. Model tetap aktif hingga lima menit setelah giliran terakhir. Gaming menahan startup. Pembatalan, tekanan resource kritis, keluar normal, atau voice/OCR yang membutuhkan slot berat melepas model. Engine memakai satu GGUF dari model/gguf dan koneksi loopback 127.0.0.1:8080. Startup cold yang terukur sekitar dua menit sampai teks pertama. Biarkan LU berhenti selama chat llama.cpp berlangsung.

Tes CLI memakai konfigurasi yang sama:

```powershell
.\target\debug\fairy-cli.exe llama-managed-smoke
```

Untuk menjalankan fungsi lokal tanpa inferensi, buka desktop dengan --essential. Untuk rollback ke LU yang sudah disiapkan dengan model FAIRY lama, jalankan desktop dengan --legacy-lu. Beralih mode setelah engine sebelumnya keluar.

## Tes migrasi SQLite dengan data sintetis

```powershell
powershell -NoProfile -File scripts/fairy-cargo.ps1 test --offline --locked -p fairy-memory
```

Tes membuat database sementara di `cache/`. Sumber dan tujuan asli memerlukan persetujuan terpisah sebelum dipakai untuk migrasi.

## Memory desktop

Buka **Memory** di jendela FAIRY. Pilih catatan untuk mengeditnya atau klik **Catatan baru**. **Tinjau perubahan** dan **Tinjau hapus** menampilkan preview sebelum **Konfirmasi perubahan** menulis ke SQLite.

Untuk memakai memory dalam satu chat, tulis pesan, pilih **Cari memory untuk pesan**, lalu periksa potongan yang tampil sebelum memilih **Kirim dengan memory**. Tombol **Kirim** biasa hanya mengirim chat. Hasil pencarian berisi maksimal empat potongan dengan batas gabungan 450 byte UTF-8.

Smoke test Windows dengan database sintetis:

```powershell
powershell -NoProfile -File scripts/fairy-smoke.ps1 -Memory
```

## Tools lokal

Ketik `/tools` di chat untuk melihat perintah. `/jam` menampilkan WIB, `/status` membaca sensor Windows, `/ui` menghitung jenis kontrol pada jendela FAIRY sendiri, dan `/file` menampilkan file yang bisa dibaca di workspace. Gunakan `/baca catatan.txt` untuk membaca file UTF-8. Disk status memakai volume proyek.

`/catat catatan.txt | isi` dan `/buka notepad` membuka preview aksi. Konfirmasi berlaku satu kali selama 120 detik. Konfirmasi aksi dan `/ui` memerlukan sesi Windows tanpa elevasi administrator. Nama file datar memakai ekstensi `.txt` atau `.md`. Folder workspace dibuat dengan `scripts/fairy-init-workspace.ps1`.

```powershell
.\target\debug\fairy-cli.exe local '/status'
powershell -NoProfile -File scripts/fairy-smoke.ps1 -Tools
```

## Tray dan autostart Windows

Jalankan `.\target\debug\fairy-desktop.exe --tray` dari root proyek. Tombol Minimize menyembunyikan jendela ke tray. Klik ikon FAIRY untuk membuka kembali, atau pilih **Keluar FAIRY** dari menu klik kanan.

```powershell
powershell -NoProfile -File scripts/fairy-autostart.ps1 -Action Status
powershell -NoProfile -File scripts/fairy-autostart.ps1 -Action Enable
powershell -NoProfile -File scripts/fairy-autostart.ps1 -Action Disable
```

Autostart bersifat opt-in dan berlaku untuk akun Windows saat ini. Build desktop harus tersedia di jalur proyek tersebut.

## Smoke voice native

```powershell
$env:LIBCLANG_PATH = 'C:\Program Files\LLVM\bin'
powershell -NoProfile -File scripts/fairy-cargo.ps1 build --offline --locked -p fairy-voice --example voice_probe
powershell -NoProfile -File scripts/fairy-voice-smoke.ps1 -Piper
```

Smoke memakai PCM sintetis di RAM dan membaca konfigurasi perangkat audio. Opsi `-Piper` memakai build native di `cache/piper-native` dan memeriksa keluaran WAV sintetis dalam RAM. Jalur ini belum menguji perekaman fisik atau memutar suara.

| Urutan | Dokumen | Hasil wajib |
|---|---|---|
| 0 | RUST_GPUI_ARCHITECTURE.md | Kontrak crate, UI, worker, DTO, migration, testing |
| 1 | PROJECT_FAIRY_Rust_Blueprint_v1.0.md | Gate A: Rust foundation berfungsi, data migrasi aman |
| 2 | PROJECT_FAIRY_Rust_Optimization_v2.0.md | Gate B: baseline dan optimasi terukur |
| 2a | PROJECT_FAIRY_Rust_LlamaCpp_Migration_v2.0.1.md | M0–M6: instalasi awal terverifikasi dan migrasi ke llama.cpp CUDA sebelum Gate B ditutup |
| 3 | PROJECT_FAIRY_Rust_Universal_v2.1.md | Gate U: penguatan kontrak Universal dan pengujian lifecycle |
| 3a | PROJECT_FAIRY_Rust_Engine_Manager_v2.1.md | E0–E5: Engine Settings GPUI, installer, pengelolaan model, deteksi hardware, saran konfigurasi, update dan rollback |
| 4 | PROJECT_FAIRY_Rust_Hybrid_v3.0.md | Gate C: Hybrid Intelligence, FAIRY Blue UI-0–UI-5 setelah lingkup Part 4, lalu finalisasi |
| 5 | PROJECT_FAIRY_Rust_Resilience_v3.1.md | Gate D: offline, quota, recovery, release |
| berkelanjutan | FAIRY_PROGRESS_TEMPLATE.md | Bukti, status, blockers, next phase |

Target provider utama adalah llama.cpp CUDA setelah aktivasi M6. Instruksi LU di atas masih berlaku untuk build yang tersedia sebelum aktivasi. Gate U menggunakan adapter dan lifecycle manager hasil migrasi; backend tambahan bersifat opsional. Satu model resident, mode Offline default, dan Hybrid opt-in.

## Prompt pertama untuk Codex
> Baca AGENTS.md, README.md, RUST_GPUI_ARCHITECTURE.md dan PROJECT_FAIRY_Rust_Blueprint_v1.0.md. Saya ingin rebuild Project FAIRY dari Python ke Rust + GPUI pada Windows dengan Ryzen 5 3600XT, RAM 16 GB dan RTX 2060 6 GB. Pertahankan data/fitur sesuai dokumen. Mulai F0: audit read-only lingkungan Windows, Rust/MSVC/SDK, ruang disk, repo lama, data/schema, LU API dan model yang tersedia tanpa cloud request. Jangan membuat repo, install dependency, download model, restart engine, mengubah file, atau migrasi DB sebelum saya menyetujui rencana. Laporkan prerequisites, gap, arsitektur dan urutan implementasi. Setelah saya menyetujui, jalankan fase kecil satu per satu; update docs/FAIRY_PROGRESS.md dengan acceptance evidence. Lanjutkan A→B→U→C→D hanya setelah gate sebelumnya lulus dan saya menyetujui.

Catatan: target platform Windows aktual dan versi GPUI/CLI/backend harus diuji saat build. Angka performa hanya sasaran engineering, tidak merupakan hasil benchmark. Tidak ada perubahan ke PC saat dokumen dibuat.
