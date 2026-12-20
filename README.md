# Priv — Chatbot TUI Hemat Token

Chatbot berbasis terminal (TUI) dengan Rust + ratatui, backend LLM OpenAI-compatible, dan fokus utama **hemat token**.

Versi saat ini: **v0.2.0**

## Fitur

- Panel chat dengan scroll, input multi-baris, streaming SSE real-time.
- Render markdown dasar dan blok kode (border rounded, label bahasa, nomor baris, word-wrap); word-wrap teks memakai hanging indent agar baris lanjutan tetap sejajar.
- Blok berpikir (`Berpikir`) live dan kartu tool gaya opencode yang ringkas: ikon tool, ringkasan argumen, status sukses/gagal, spinner + durasi. Klik baris tool/berpikir untuk buka/tutup detail (`Ctrl+T`, `Alt+1..9`).
- Tempel gambar dari clipboard dengan `Ctrl+V` (Wayland `wl-paste` / X11 `xclip`), dikirim multimodal `image_url` dan disimpan di sesi.
- Sidebar token & konteks update live per chunk saat streaming (estimasi sementara, dikoreksi dengan `usage` aktual tiap panggilan).
- Breakdown konteks di sidebar langsung disegarkan setelah `/compact`.
- Status bar menampilkan token input, output, cache, jumlah panggilan, dan mode routing.
- Perintah slash: `/clear`, `/compact`, `/model`, `/tools`, `/skills`, `/tokens`, `/save`, `/load`, `/sessions`, `/mode`, `/permissions`, `/ingat`, `/help`, `/quit`.
- Sesi auto-save saat giliran selesai/keluar, sesi baru setiap peluncuran, dan simpan/muat manual ke SQLite (`~/.config/priv/memory.db`).
- Paste teks panjang/multi-baris menjadi token `[pasted N chars]`; teks lengkap disimpan terpisah.
- Skill dari `~/Skills` (file `SKILL.md`): top-3 skill relevan per pesan disisipkan ke system prompt.

### Hemat token

1. **Prompt ramah cache**: urutan system prompt stabil → skema tool → ringkasan/riwayat lama → pesan baru. Tidak ada timestamp/data dinamis di awal prompt.
2. **Router tool**: hanya kelompok tool yang relevan (berdasarkan kata kunci) yang dikirim per request. Deskripsi dipadatkan.
3. **Manajemen riwayat**: N pesan terakhir utuh + rolling summary; kompaksi otomatis dan manual (`/compact`) memakai model murah.
4. **Pemangkasan hasil tool**: hasil besar disimpan ke `~/.config/priv/tool_results/`, model hanya menerima ID + ringkasan; tool lokal `result_read` untuk membaca bagian tertentu. Hasil tool lama di langkah sebelumnya dipendekkan otomatis.
5. **Memori jangka panjang**: fakta penting di SQLite, hanya top-k (`memory_top_k`) yang disisipkan per pertanyaan.
6. **Routing model**: pertanyaan sederhana ke model murah, perencanaan/code/matematika ke model utama; override lewat `/model`.
7. **Kontrol agent**: pemanggilan tool paralel, `max_steps` dan `max_retry` dari config; kegagalan tool dikirim ringkas ke model (`ERROR: ...`) agar tidak mengulang buta. Jika batas langkah habis saat masih ada tool call, satu panggilan terakhir tanpa tool dipaksa untuk merangkum hasil.
8. **Kontrol output**: `max_tokens` per panggilan, `summary_max_tokens` untuk ringkasan, instruksi jawaban ringkas di system prompt, format tool-call OpenAI.
9. **Anggaran token**: peringatan ketika prompt melewati `budget_warning` atau batas konteks; mode `saving` memperketat semua batas.
10. **Logging**: rincian token per komponen dicatat ke `~/.config/priv/logs/token_usage.log` dan dapat dilihat dengan `/tokens`.

## Tool bawaan

Tool diambil dari server MCP `private-mcp` (stdio JSON-RPC). Jika biner MCP tidak ditemukan, aplikasi tetap jalan tanpa tool dan statusnya ditampilkan di chat.

## Build & Run

```bash
cd ~/Desktop/projects/priv
cargo build --release
./target/release/priv
```

Atau pasang ke `PATH` dan siapkan config awal:

```bash
./install.sh
```

Konfigurasi dicari di `~/.config/priv/config.json` (bisa diubah lewat env `PRIV_CONFIG`). Salin dari `config.example.json` jika belum ada.

### Instalasi via script

```bash
./install.sh                    # build dari source lalu pasang ke PATH
./install.sh --release          # unduh binary siap pakai dari GitHub Release (deteksi OS/arsitektur)
./install.sh --no-mcp           # tanpa memasang binary private-mcp
```

Installer mendeteksi platform (Linux, macOS, Android/Termux aarch64), memverifikasi SHA256, memasang `priv` ke `~/.local/bin` (atau `/usr/local/bin`), dan menyiapkan config awal. Untuk repo privat, rilis diunduh memakai `gh auth` atau env `GITHUB_TOKEN`.

### Termux (Android)

Di Termux (aarch64), unduh rilis `priv-<tag>-aarch64-linux-android.tar.gz` dari halaman Releases — atau jalankan `./install.sh --release` di dalam repo — lalu jalankan `priv`. Untuk build sendiri:

```bash
pkg install rust clang make git
cargo build --release   # siapkan puluhan menit di HP
./target/release/priv
```

## Konfigurasi

Lihat `config.example.json`. Provider didefinisikan di `providers`, dan model dirujuk dengan format `<provider>/<model-id>`.

```json
{
  "providers": {
    "openrouter": {
      "name": "OpenRouter",
      "options": {
        "baseURL": "https://openrouter.ai/api/v1",
        "apiKey": "isi-api-key"
      },
      "models": {
        "model-id": { "name": "Nama Model" }
      }
    }
  },
  "main_model": "openrouter/model-id",
  "cheap_model": "openrouter/model-id"
}
```

Field penting:

| Field | Keterangan |
|---|---|
| `providers.<id>` | Definisi provider: `name`, `options.baseURL`, `options.apiKey`, `models` |
| `main_model` / `cheap_model` | Model utama dan model murah (`provider/model-id`) |
| `max_tokens` | Batas token output per panggilan |
| `summary_max_tokens` | Batas token ringkasan kompaksi |
| `context_window` | Ukuran jendela konteks (default contoh 128000) |
| `max_history` | Jumlah pesan terakhir yang disimpan utuh |
| `budget_warning` | Persentase peringatan anggaran (0-1) |
| `compact_threshold` | Porsi konteks pemicu kompaksi otomatis |
| `max_steps` / `max_retry` | Batas langkah agent (default 24) dan retry panggilan |
| `tool_result_max_chars` | Batas karakter hasil tool sebelum dipotong |
| `memory_top_k` | Jumlah fakta jangka panjang yang disisipkan |
| `stream_usage` | Minta `stream_options.include_usage` untuk statistik token |
| `mode` | `balanced`, `saving`, atau `extended` |
| `permissions` | `low`, `medium`/`med`, atau `high` (default `medium`) |
| `workspace` | Direktori kerja sesi; kosong berarti cwd |
| `skills_dir` | Direktori kumpulan skill berisi `SKILL.md` (default `~/Skills`) |
| `mcp.command` / `mcp.args` | Perintah server MCP (default binari private-mcp) |
| `paths.*` | Lokasi data, log, dan hasil tool |

## Kontrol keyboard

- `Enter` kirim, `Shift+Enter` (atau `Ctrl+J`) baris baru
- `PgUp`/`PgDn`/`Up`/`Down` scroll chat, `End` ke bawah
- `Esc` bersihkan input
- `Ctrl+K` buka daftar perintah slash
- `Ctrl+V` tempel gambar dari clipboard (PNG/JPEG/GIF/WebP, maks 8 MB)
- `Ctrl+T` buka/tutup kartu tool terakhir, `Alt+1..9` kartu tool ke-N
- Klik baris tool atau `Berpikir` untuk buka/tutup detailnya; drag mouse untuk seleksi & salin teks
- `Ctrl+Q` keluar

## Catatan

- Statistik cache berasal dari `usage.prompt_tokens_details.cached_tokens` bila server menyediakannya.
- Estimasi token untuk tampilan/peringatan memakai heuristik ~4 karakter per token; angka aktual berasal dari `usage` server.
- Gambar dihitung sebagai estimasi ~1000 token per gambar di panel konteks; angka aktual tetap mengikuti `usage` provider.
- Dukungan gambar tergantung model/provider yang dipilih (harus multimodal).

## Changelog

### v0.2.0

- Sidebar `Sesi · live` dan `Konteks · live` update per chunk saat streaming, dengan estimasi sementara lalu dikoreksi `usage` aktual.
- Word-wrap teks jawaban memakai hanging indent; perbaikan alignment teks dan blok kode.
- Kartu tool dan blok berpikir didesain ulang gaya opencode, ringkas, bisa diklik untuk buka/tutup; riwayat berpikir diarsipkan sebagai kartu lipat.
- Dukungan paste gambar clipboard (`Ctrl+V`) dan pengiriman multimodal `image_url` base64; gambar tersimpan di sesi.
- Breakdown konteks di sidebar langsung diperbarui setelah `/compact`.
- Dokumentasi konfigurasi provider dan kontrol keyboard diperbarui.

### v0.1.0

- Rilis awal: TUI chat, streaming SSE, tool MCP, memori/sesi SQLite, kompaksi, routing model, skill, dan manajemen izin.
