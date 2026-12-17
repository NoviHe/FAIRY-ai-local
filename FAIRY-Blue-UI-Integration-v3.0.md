# PROJECT FAIRY — Integrasi UI/UX FAIRY Blue | V3.0

> Spesifikasi aktif ada di [docs/design](docs/design/FAIRY-Blue-UI-Integration-v3.0.md). Salinan root ini dipertahankan sebagai arsip.

**Keputusan pemilik:** sisipkan jalur UI/UX setelah lingkup implementasi V3.0 Part 4 dan sebelum finalisasi V3.0. Jangan menomori ulang fase yang ada. Status awal UI: PLANNED. Ini spesifikasi, bukan bukti implementasi atau kelulusan tes.

## 1. Instruksi pertama untuk Codex

1. Audit read-only: baca AGENTS.md yang berlaku, README, roadmap aktif, catatan progres dan daftar tes, git status, Cargo.toml/lock serta struktur UI/Core. Cari definisi Part 4 yang sebenarnya. Jangan menyamakan Part 4 dengan H4. Jika roadmap lama masih memakai H6, petakan pekerjaan UI di sini ke bagian UI H6 tanpa membuat dua pekerjaan. Pertahankan pekerjaan non-UI H6.
2. Temukan skill windows-design dan paket GPUI Kit yang benar di lingkungan pemilik. Baca petunjuk skill sebelum implementasi. Verifikasi nama crate, versi, contoh dan komponen dari repo. Jika tidak tersedia, laporkan; jangan mengarang API, mengganti framework, atau memasang dependency sendiri.
3. **Putaran pertama hanya dokumentasi:** sesuai izin pemilik, gabungkan blok bagian 2 ke AGENTS.md, perbarui roadmap aktif dan progres di lokasi yang sudah digunakan repo. Gunakan path relatif aktual ke dokumen ini. Jangan timpa aturan lain, perubahan lokal, riwayat, maupun hasil tes. Jika sudah ada blok yang sama, perbarui di tempat. Bila instruksi repo membutuhkan persetujuan tambahan, berhenti sebelum mengedit dan tampilkan rencana.
4. Buat pemetaan: fitur → modul/view aktual → event/command yang tersedia → celah → fase UI → bukti uji. Laporkan konflik dan file yang tidak ditemukan. Jangan buat roadmap duplikat. Akhiri putaran dengan ringkasan diff, daftar tes dan rekomendasi langkah pertama. Tunggu izin implementasi.

## 2. Blok yang digabung ke AGENTS.md

<!-- FAIRY-BLUE-UI:BEGIN -->
### V3.0 — FAIRY Blue UI/UX Integration
- Resume actual repository progress. Place UI-0 to UI-5 after Part 4 implementation and before V3.0 final acceptance. Part numbers do not imply H numbers. Read FAIRY-Blue-UI-Integration-v3.0.md at its actual repo path. No restart of completed phases. Preserve open tests and their evidence.
- Native Rust + GPUI, existing GPUI Kit components and installed windows-design guidance. Prototype HTML is reference only; no WebView, Electron, simulated production data or duplicated backend. Keep existing model, settings, permissions, voice, memory and resource governor.
- Local-first. Hybrid is not consent. Require explicit approval bound to the exact external job, payload, destination and scope. Disable unverified sensitive actions. No live provider calls, downloads, agent recursion or system changes from a UI task without separate authorization.
- Schedule tests by dependency: blockers before activation; view tests in the relevant UI step; cross-feature tests after integration; endurance/performance before V3.0 acceptance. Never mark an unrun test passed. No Gate C sign-off or V3.1 advancement without required evidence and owner review.
- Work in small reversible diffs. Report actual files, checks run, failures, untested items, rollback and next step. Never overwrite user changes or remove existing capabilities for visual parity.
<!-- FAIRY-BLUE-UI:END -->

## 3. Urutan roadmap yang harus ditambahkan

| Tahap | Pekerjaan utama | Syarat keluar |
|---|---|---|
| Part 4 aktual | Pertahankan hasil yang ada dan petakan dependensi | Lingkup dan bukti tercatat; gap tidak disamarkan |
| UI-0 — Audit UX | Inventaris view, alur, status error dan kemampuan runtime. Bandingkan prototipe terhadap aplikasi aktual | Matriks fitur dan backlog tes terpetakan |
| UI-1 — Shell | Token, title bar, navigasi, inspector, status bar, fokus keyboard | Tujuh rute terbuka, layout stabil dan state tidak hilang |
| UI-2 — Chat | Avatar, input, riwayat, streaming, batal, voice PTT, compact | Draft dan percakapan bertahan saat berpindah tampilan; tidak ada jawaban ganda |
| UI-3 — Agents | Penyedia, izin, antrean, hasil, kegagalan, fallback | Jalur izin/penolakan diuji memakai mock; aksi nyata yang belum aman tetap terkunci |
| UI-4 — Menu lain | Memory, Automation, System, AI Engine dan Settings; kerjakan per view | Tiap aksi memiliki hasil nyata atau status tidak tersedia beserta alasan |
| UI-5 — Validasi | Aksesibilitas, DPI, regresi integrasi, performa dan bukti Windows | Laporan hasil, kekurangan, rollback, tes tersisa |
| Finalisasi V3.0 | Satukan hasil UI dengan seluruh persyaratan Hybrid yang masih berlaku | Gate C ditinjau pemilik; bukan otomatis lulus saat UI selesai |

Jika implementasi Part 4 ternyata belum selesai, UI-0 boleh mengaudit sekarang. Jangan menunda pekerjaan independen hanya karena satu provider belum siap. Isolasi fitur yang membutuhkan dependensi tersebut. Jika sebagian UI sudah tersedia, verifikasi dan perbaiki selisihnya saja. V3.1 tetap fase Resilience.

## 4. Rancangan pengalaman pengguna

FAIRY adalah asisten, bukan dashboard monitoring. Saat dibuka, fokus langsung ke kolom pesan. Tampilkan satu tindakan utama per konteks. Bahasa Indonesia natural; nama produk dan istilah teknis dipertahankan. Chat adalah halaman utama, inspector opsional. Hindari banyak kartu, glow besar dan informasi yang sama di tiga tempat.

~~~text
┌ FAIRY ─────────────── Mode: Lokal ▾ ── Compact ─ Inspector ── kontrol Windows ┐
│ Chat          │ Percakapan aktif                     │ Status lokal          │
│ Agents        │ Avatar besar saat kosong             │ Engine / model aktif  │
│ Memory        │ Avatar kecil saat chat berlangsung   │ RAM / VRAM tersedia   │
│ Automation    │ Riwayat dan hasil tindakan           │ Tugas / izin tertunda │
│ System        │                                      │ Profil                │
│ AI Engine     │ [Lampiran] [Pesan…] [Mic] [Kirim]    │                       │
│ Settings      │                                      │                       │
└ Status koneksi aktual ─── tugas aktif ────────────────────────────────────────┘
~~~

- Target awal 1280×800, uji 960×600 dan DPI 100/125/150%. Gunakan ukuran logis. Sidebar 216/56, inspector 280. Saat area tengah kurang dari 560, tutup inspector dahulu lalu ciutkan sidebar; sediakan akses ulang lewat panel sementara. Jangan menyembunyikan Stop atau persetujuan. Pertahankan preferensi manual saat ukuran layar pulih.
- Compact Assistant: chat dan PTT saja, satu sesi dengan workspace, tanpa membuat engine atau worker kedua. Kembali ke ukuran semula memulihkan ukuran, fokus, draft, posisi scroll dan halaman sebelumnya. Tray dan hotkey global bukan syarat kecuali sudah ada di repo.
- Wireframe: mode evaluasi desain pada prototipe, bukan mode produksi wajib. Jika tersedia, gunakan FAIRY-prototype.html dan FAIRY-UI-Codex.md hanya sebagai referensi visual; abaikan instruksi fase lama dan semua angka simulasi. Jangan mewajibkan HTML untuk menjalankan aplikasi.

### Token dan komponen

| Token | Nilai |
|---|---|
| Latar / panel / panel terangkat | #080F24 / #101B38 / #18264A |
| Aksi utama / fokus interaktif | #313BFF / #316CFF |
| Teks utama / sekunder / garis | #E6E8F3 / #929DD9 / #344570 |
| Tipografi | Segoe UI Variable 14; judul 20–24; Cascadia Mono untuk angka teknis, fallback sistem |
| Spasi / radius | 4, 8, 12, 16, 24, 32 / 6–8 |
| Gerak | Hover 120 ms, panel 180 ms; hormati reduced motion |

GPUI Kit untuk tombol, input, pilihan, dialog, tooltip, tab dan daftar jika terbukti tersedia. Komposisi GPUI untuk shell dan inspector. Komponen khusus hanya untuk avatar, chat streaming, meter sederhana dan pratinjau izin. Jangan memakai nama di sini sebagai jaminan API. Ikon tanpa teks harus memiliki label aksesibel, tooltip, fokus terlihat. Status tidak boleh dibedakan hanya dengan warna.

### Perilaku tujuh menu

1. **Chat:** kosong → avatar 144 dan sapaan; setelah pesan pertama kecilkan ke 40–56. Enter kirim, Shift+Enter baris baru, Esc menutup dialog teratas dahulu. Kirim berubah menjadi Stop saat generating. Scroll otomatis hanya jika pengguna dekat akhir. Pisahkan pesan final dari reasoning. Jangan hilangkan draft ketika engine gagal. PTT menunjukkan kapan mikrofon aktif dan berhenti saat fokus hilang; jangan menyalakan mic tanpa tindakan pengguna.
2. **Agents:** Qwen lokal utama; Codex CLI dan AGY sebagai spesialis, 9Router sebagai gateway. Tampilkan masing-masing terpisah, status aktual, kemampuan dan kuota bila diketahui. Bedakan belum dikonfigurasi, siap, sibuk, offline, kuota habis dan belum diverifikasi. Sebelum delegasi tampilkan tujuan, data yang akan dikirim, cakupan, efek dan biaya bila diketahui; tombol Batal sebagai pilihan aman. Persetujuan sekali pakai, batal jika payload berubah. Tidak ada pengiriman ulang otomatis jika dampak tugas belum jelas.
3. **Memory:** cari, tinjau asal fakta, tambah/edit eksplisit, konfirmasi hapus. Pencarian tanpa hasil berbeda dari database gagal. Jangan simpan rahasia atau percakapan mentah secara otomatis.
4. **Automation:** daftar rutinitas dengan pemicu, aksi, status dan riwayat. Pisahkan pratinjau dari eksekusi. Mengaktifkan jadwal tidak otomatis memberi izin untuk operasi sensitif. Gunakan tool yang sudah diizinkan Core.
5. **System:** tampilkan CPU, RAM, GPU, VRAM dan storage dari sensor yang tersedia, waktu pembaruan dan profil. Sensor gagal = N/A, bukan 0. Profil performa terpisah dari pilihan Lokal/Hybrid. Jelaskan alasan pembatasan resource dan apa yang masih tersedia.
6. **AI Engine:** llama.cpp CUDA, model GGUF dan versi aktual. Pisahkan nilai rancangan dari konfigurasi aktif. Tampilkan perubahan sebelum restart, tunggu idle, hanya kendalikan proses milik FAIRY. Instal, update, tes dan rollback hanya jika telah didukung. Jangan mengubah quant, KV cache, context atau idle timeout demi menyamai mockup. Tampilkan benchmark hanya dari pengukuran nyata.
7. **Settings:** Umum, Tampilan, Persona, Suara, Privasi, Performa. Avatar biru-indigo-putih dari aset yang disediakan pemilik atau fallback lokal; preview, ganti, reset. Validasi tipe, ukuran dan hasil decode; jangan memuat URL eksternal. Uji suara atas permintaan, tampilkan perangkat tidak tersedia. Simpan preferensi dengan mekanisme aplikasi yang ada.

## 5. Kontrak teknis dan kondisi gagal

- Core adalah sumber kebenaran untuk engine, job, otorisasi, provider dan perangkat. UI memiliki draft, fokus, pemilihan, posisi scroll, serta preferensi tampilan. Gunakan command/event bertipe yang sudah ada; jangan membuat registry paralel. Kaitkan event dengan job dan sesi, abaikan event terlambat dari job lama.
- Urutan tampilan: Idle → Listening/Transcribing atau input teks → Routing → Thinking atau AwaitingApproval → Executing → Speaking/Idle. Error menampilkan sebab dan tindakan pemulihan. Hanya tampilkan sukses setelah konfirmasi Core. Cancel HTTP bukan bukti proses selesai. Bila provider gagal, tawarkan jalur lokal yang aman; jika engine tak tersedia, pertahankan perintah deterministik. Tanpa pengalihan otomatis ke cloud.
- Target Ryzen 5 3600XT, RAM 16 GB, RTX 2060 6 GB: satu model lokal dan satu pekerjaan berat pada satu waktu. I/O, hashing, audio dan inferensi di worker, bukan thread UI. Gabung pembaruan teks 30–100 ms, jangan kehilangan hasil akhir/error/izin. Gunakan daftar virtual bila tersedia. Avatar 2D maksimal 30 FPS aktif, idle statis atau 15 FPS; stop saat tersembunyi, Gaming atau reduced motion. Ukur dampak UI, jangan mengklaim angka tanpa data.
- Jangan mengubah skema DB, backend, model, kredensial, konfigurasi OS atau kebijakan izin untuk pekerjaan tampilan. Bila perlu kontrak baru, pisahkan usulannya. Gunakan fixture hanya dalam pengujian atau mode demo eksplisit.

## 6. Penempatan tes yang masih tersisa

Tabel ini aturan penjadwalan, BUKAN daftar hasil tes aktual. Ambil setiap ID tes dari repository. Pertahankan kegagalan lama sebagai gagal sampai ada bukti pengujian ulang. Jangan memindahkan semua tes ke akhir atau menghapus bukti yang sudah sah.

| Jenis tes | Kapan | Dampak jika belum terbukti |
|---|---|---|
| Kompilasi dasar, kontrak event, migrasi konfigurasi bila terdampak | Sebelum perubahan yang bergantung padanya | Pisahkan masalah lama dari regresi UI |
| Izin, kebocoran data, sandbox, eksekusi ganda, batas file | Sebelum aksi terkait diaktifkan; uji ulang di UI-3/4 | Kunci aksi, bukan seluruh tampilan |
| Navigasi, resize, draft, keyboard, validasi form | Di akhir langkah UI terkait | Perbaiki sebelum menutup langkah tersebut |
| Streaming, cancel, voice, state lintas mode | UI-2 lalu regresi UI-5 | Jangan klaim fitur berfungsi tanpa bukti |
| Provider langsung, autentikasi, kuota, internet putus | Mock di UI-3, verifikasi nyata berizin sebelum menyatakan provider siap | Jangan login atau memakai kuota tanpa persetujuan; catat keterbatasan |
| Beban 20 turn, 60 menit, idle/Gaming, RAM/VRAM, TTFT | UI-5 atau finalisasi V3.0 bila build sudah stabil | Gunakan bukti lama jika masih relevan, ulangi yang terdampak |
| Polish visual minor tanpa dampak fungsi/aksesibilitas | Backlog sesudah review dengan persetujuan | Tulis dampak dan target; bukan alasan mengabaikan kegagalan kritis |

Format catatan di tracker aktual: ID asli | status asli | dependensi | jadwal | memblokir apa | perintah/lingkungan | bukti terakhir | aksi berikut. Bedakan NOT_RUN, FAILED, BLOCKED dan VERIFIED_PASS mengikuti istilah repo. Jika tidak ada daftar, tulis “inventaris belum ditemukan”, bukan “tidak ada tes”. 

## 7. Selesai dan rollback

Setelah setiap perubahan kode yang diizinkan: jalankan pemeriksaan repo yang relevan (format, check, unit, clippy sesuai kebijakan), smoke Windows dan tinjau diff. Laporkan yang tidak dapat dijalankan. Uji 7 rute, 2 ukuran, 3 skala DPI, mode compact, kehilangan koneksi, penolakan izin, engine mati dan status tidak diketahui. Catat bukti tanpa rahasia. Pertahankan tampilan lama sampai pengganti setara bila praktis; rollback per diff UI atau mekanisme flag yang sudah ada, tanpa reset Git atau menghapus data pengguna. 

Hasil putaran dokumentasi yang diminta: nama file berubah, posisi fase di roadmap, ringkasan blok AGENTS, tabel tes yang dipetakan, gap, dan satu langkah implementasi berikutnya. Hasil implementasi berikutnya: bukti visual, pengujian, risiko, rollback dan rekomendasi review. Jangan menyatakan Gate C lulus hanya karena UI selesai.

## 8. Pemetaan checkout dan rencana file

Roadmap yang berlaku ada di [blueprint Hybrid V3.0](PROJECT_FAIRY_Rust_Hybrid_v3.0.md). Checkout ini berisi dua aplikasi dan lima crate. Desktop memakai GPUI dan gpui_platform **0.3.0**, serta **gpui-kit 1.0.0** dengan fitur `gpui-pre` dan `component`. Ekspor di bawah diperiksa dari source crate dalam cache lokal. Pemakaian baru masih perlu dikompilasi pada fase terkait. `docs/design/FAIRY-prototype.html` dan `docs/design/FAIRY-UI-Codex.md` belum ditemukan di checkout. Referensi warna, layout dan interaksi sementara berasal dari dokumen ini.

| Fase dan fitur | Implementasi atau UI yang sudah ada | Komponen Kit yang tersedia dan rencana integrasi | File kandidat ketika disetujui |
|---|---|---|---|
| UI-1 shell, sidebar, inspector | `Desktop` dan navigasi Kit di `main.rs`, title bar Windows, tray | `Theme`, `Sidebar`, `SidebarMenu`, `SidebarMenuItem`, `SidebarToggleButton`, `Button`, `Tooltip`. Komposisi GPUI untuk layout adaptif, `Sheet` untuk inspector sementara. Pertahankan title bar native dan prioritas fokus. | `apps/fairy-desktop/src/main.rs`, kandidat modul `shell.rs` dan `theme.rs`, regresi `tray.rs` bila tersentuh |
| UI-2 Chat, FAIRY Core, Compact, suara | Chat history, Fokus baca, warm session, pending/cancel, durasi, microphone/PTT dan playback | `Input` yang sudah dipakai, kandidat `Textarea` bila Shift+Enter lolos verifikasi. `Button` untuk Kirim/Stop. Komposisi GPUI untuk avatar, transcript dan Compact memakai entitas Desktop yang sama. Sinkronkan state dengan completion yang ada. Delta live perlu kontrak terpisah karena adapter saat ini merakit SSE sebelum mengembalikan jawaban akhir. | `main.rs`, `voice_panel.rs`, aset avatar di bawah proyek, kandidat `chat_view.rs`. Perubahan kontrak di `fairy-inference` hanya dengan persetujuan terpisah |
| UI-3 Agents dan Hybrid | Essential, local worker, izin tool lokal. Crate Hybrid dan adapter eksternal belum terlihat di checkout ini | `List`/`ListState`, `Button`, `Dialog`/`AlertDialog` untuk preview, `TabBar` bila perlu. Bind ke DTO dan consent H1/H2 setelah tersedia. Tampilkan status tidak tersedia sesuai bukti, tanpa aksi provider aktif sebelum verifikasi. | Kandidat `agents_view.rs` dan `main.rs`. Kontrak Hybrid pada checkout Part 4 atau crate yang disetujui kemudian |
| UI-4 Memory | CRUD, FTS5, preview dan konfirmasi yang sudah berfungsi | `Textarea`, `Input`, `List`/`ListItem`, `AlertDialog` untuk aksi hapus, menggunakan command panel yang ada. | `memory_panel.rs` |
| UI-4 Automation dan System | Scheduler reminder, OCR, tool lokal, sensor dan governor | `List`, `Button`, `Input`, `Dialog`, `TabBar`/`Tab` jika perlu. Komposisi meter kecil dari telemetry dengan N/A untuk sensor gagal. Rutinitas belum terimplementasi ditampilkan sesuai capability. | `reminder_panel.rs`, `local_tools.rs`, kandidat view System |
| UI-4 AI Engine dan Settings | Registry, staging, profil, GGUF, restore profil dan kontrol lama | `Select`/`SelectState` untuk pilihan bertipe, `Dialog` untuk apply, `Sheet` atau inspector untuk detail. Gunakan semantik lifecycle dan izin yang sama. Settings memakai Kit dengan preferensi tampilan terpisah dari pengaturan inference. | `reminder_panel.rs`, `voice_panel.rs`, kandidat `engine_view.rs` dan `settings_view.rs` |
| UI-5 verifikasi | Harness PowerShell, tes crate, benchmark M4 dan bukti smoke Windows | Cek window normal dan Compact, 7 rute, keyboard/UIA, aksesibilitas, DPI, resize, status tanpa sensor, reduced motion, Gaming, serta metrik sebelum/sesudah. | `scripts/fairy-smoke.ps1` dan tracker. Gunakan harness offline, voice, dan benchmark yang ada |

**Risiko dan rollback.** Pertahankan satu entitas sesi saat mengganti shell, route dan ukuran window agar draft, pekerjaan aktif, izin dan fokus bertahan. Hentikan rollout jika Stop atau dialog izin tidak bisa dijangkau di viewport kecil. Ikat hasil ke job/sesi dan pertahankan teks final saat event datang terlambat. Gunakan token warna setelah cek kontras dan batasi aset serta animasi sesuai budget renderer. Bandingkan build pada konfigurasi GGUF, engine dan profil yang sama agar regresi UI terpisah dari biaya cold startup. Rollback per fase melalui patch UI yang terisolasi atau shell lama bila praktis. Pakai binary baseline yang sesuai setelah proses milik FAIRY berhenti. Pertahankan DB, catatan persetujuan, konfigurasi dan paket engine. Tidak ada kebutuhan migrasi data untuk shell.
