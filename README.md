# Priv — Chatbot TUI Hemat Token

Chatbot berbasis terminal (TUI) dengan Rust + ratatui, backend LLM OpenAI-compatible, dan fokus utama **hemat token**.

## Fitur

- Panel chat dengan scroll, input multi-baris, streaming SSE real-time.
- Render markdown dasar dan blok kode.
- Status bar yang selalu menampilkan: token input, output, cache, jumlah panggilan, total pemakaian sesi.
- Perintah slash: `/clear`, `/compact`, `/model`, `/tools`, `/tokens`, `/save`, `/load`, `/quit`, plus `/help`, `/mode`, `/ingat`.
- Simpan/muat sesi ke SQLite (`~/.config/priv/memory.db`).

### Hemat token

1. **Prompt ramah cache**: urutan system prompt stabil → skema tool → ringkasan/riwayat lama → pesan baru. Tidak ada timestamp/datanya dinamis di awal prompt.
2. **Router tool**: hanya kelompok tool yang relevan (berdasarkan kata kunci) yang dikirim per request. Deskripsi dipadatkan.
3. **Manajemen riwayat**: N pesan terakhir utuh + rolling summary; kompaksi otomatis dan manual (`/compact`) memakai model murah.
4. **Pemangkasan hasil tool**: hasil besar disimpan ke `~/.config/priv/tool_results/`, model hanya menerima ID + ringkasan; tool lokal `result_read` untuk membaca bagian tertentu. Hasil tool lama di langkah sebelumnya dipendekkan otomatis.
5. **Memori jangka panjang**: fakta penting di SQLite, hanya top-k (`memory_top_k`) yang disisipkan per pertanyaan.
6. **Routing model**: pertanyaan sederhana ke model murah, perencanaan/code/matematika ke model utama; override lewat `/model`.
7. **Kontrol agent**: pemanggilan tool paralel, `max_steps` dan `max_retry` dari config; kegagalan tool dikirim ringkas ke model (`ERROR: ...`) agar tidak mengulang buta.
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

Lihat `config.example.json`. Field penting:

| Field | Keterangan |
|---|---|
| `base_url` | Base URL API OpenAI-compatible (tanpa `/chat/completions`) |
| `api_key` | API key (Bearer) |
| `main_model` / `cheap_model` | Model utama dan model murah |
| `max_tokens` | Batas token output per panggilan |
| `summary_max_tokens` | Batas token ringkasan kompaksi |
| `context_window` | Ukuran jendela konteks |
| `max_history` | Jumlah pesan terakhir yang disimpan utuh |
| `budget_warning` | Persentase peringatan anggaran (0-1) |
| `compact_threshold` | Porsi konteks pemicu kompaksi otomatis |
| `max_steps` / `max_retry` | Batas langkah agent dan retry panggilan |
| `tool_result_max_chars` | Batas karakter hasil tool sebelum dipotong |
| `memory_top_k` | Jumlah fakta jangka panjang yang disisipkan |
| `stream_usage` | Minta `stream_options.include_usage` untuk statistik token |
| `mode` | `balanced`, `saving`, atau `extended` |
| `mcp.command` / `mcp.args` | Perintah server MCP (default binari private-mcp) |
| `paths.*` | Lokasi data, log, dan hasil tool |

## Kontrol keyboard

- `Enter` kirim, `Shift+Enter` (atau `Ctrl+J`) baris baru
- `PgUp`/`PgDn`/`Up`/`Down` scroll chat, `End` ke bawah
- `Esc` bersihkan input
- `Ctrl+Q` keluar

## Catatan

- Statistik cache berasal dari `usage.prompt_tokens_details.cached_tokens` bila server menyediakannya.
- Estimasi token untuk tampilan/peringatan memakai heuristik ~4 karakter per token; angka aktual berasal dari `usage` server.
