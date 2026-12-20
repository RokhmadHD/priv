use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

use crate::agent::{self, AppEvent};
use crate::config::{estimate_tokens, Config};
use crate::database::Database;
use crate::logger::{TokenBreakdown, TokenLogger};
use crate::mcp::McpClient;
use crate::memory::Memory;
use crate::model_router::ModelRouter;
use crate::tools::{self, ToolRouter};

#[derive(Debug, Clone, Default)]
pub struct Stats {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_tokens: u64,
    pub call_count: u64,
}

impl Stats {
    pub fn total(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }
}

pub struct CommandDef {
    pub name: &'static str,
    pub desc: &'static str,
    pub has_args: bool,
}

pub const COMMANDS: &[CommandDef] = &[
    CommandDef { name: "/clear", desc: "Bersihkan riwayat percakapan", has_args: false },
    CommandDef { name: "/compact", desc: "Ringkas riwayat lama jadi rolling summary", has_args: false },
    CommandDef { name: "/model", desc: "Lihat/atur model: auto | main | cheap | <nama>", has_args: true },
    CommandDef { name: "/tools", desc: "Daftar tool MCP yang dimuat", has_args: false },
    CommandDef { name: "/skills", desc: "Daftar skill dari ~/Skills", has_args: false },
    CommandDef { name: "/tokens", desc: "Statistik token dan breakdown komponen", has_args: false },
    CommandDef { name: "/save", desc: "Simpan sesi ke database: /save [nama]", has_args: true },
    CommandDef { name: "/load", desc: "Muat sesi dari database: /load [nama]", has_args: true },
    CommandDef { name: "/sessions", desc: "Daftar sesi tersimpan", has_args: false },
    CommandDef { name: "/mode", desc: "Ubah mode hemat: saving | balanced | extended", has_args: true },
    CommandDef { name: "/permissions", desc: "Atur izin tool: low | med | high", has_args: true },
    CommandDef { name: "/ingat", desc: "Simpan fakta ke memori jangka panjang", has_args: true },
    CommandDef { name: "/help", desc: "Tampilkan bantuan perintah", has_args: false },
    CommandDef { name: "/quit", desc: "Keluar dari aplikasi", has_args: false },
];

pub struct ToolRun {
    pub name: String,
    pub duration_ms: u64,
}

pub struct RunningTool {
    pub name: String,
    pub started: std::time::Instant,
}

#[derive(Debug, Clone, Copy)]
pub struct TextSelection {
    pub start_line: usize,
    pub start_col: usize,
    pub end_line: usize,
    pub end_col: usize,
    pub active: bool,
}

pub struct App {
    pub config: Config,
    pub database: Database,
    pub memory: Memory,
    pub input: String,
    pub input_cursor: usize,
    pub pastes: HashMap<String, String>,
    /// Token input -> data URL gambar yang menunggu dikirim.
    pub pending_images: HashMap<String, String>,
    pub palette_index: usize,
    pub follow_bottom: bool,
    pub scroll_offset: u16,
    pub last_max_scroll: u16,
    pub quit: bool,
    pub streaming: bool,
    pub compacting: bool,
    pub stream_buf: String,
    pub reasoning_buf: String,
    pub status: String,
    pub stats: Stats,
    pub tool_history: Vec<(String, u64)>,
    pub tool_runs: Vec<ToolRun>,
    pub running_tools: Vec<RunningTool>,
    pub turn_started: std::time::Instant,
    pub pending_approval: Option<(String, String)>,
    pub session_name: String,
    pub session_dirty: bool,
    pub model_override: Option<String>,
    pub mcp: Arc<Mutex<Option<McpClient>>>,
    /// Cache jumlah tool MCP agar render UI tidak pernah mengunci mutex MCP
    /// (mutex dipegang selama tool berjalan, sehingga UI akan freeze).
    pub mcp_tool_count: Option<usize>,
    pub router: ToolRouter,
    tx: Sender<AppEvent>,
    rx: Receiver<AppEvent>,
    approval_tx: Sender<bool>,
    approval_rx: Arc<Mutex<Receiver<bool>>>,
    pub logger: TokenLogger,
    pub last_breakdown: Option<TokenBreakdown>,
    /// Breakdown konteks live untuk panggilan LLM yang sedang berlangsung.
    pub live_breakdown: Option<TokenBreakdown>,
    pub turn_prompt: u64,
    pub turn_completion: u64,
    pub turn_cached: u64,
    pub turn_calls: u64,
    pub call_usage_known: bool,
    pub live_output_est: u64,
    live_stream_chars: usize,
    pub live_thinking_open: bool,
    pub reasoning_started: Option<std::time::Instant>,
    pub expanded_tools: HashSet<String>,
    pub tool_hit_rows: Vec<(usize, String)>,
    pub tool_card_ids: Vec<String>,
    pub chat_inner: Rect,
    pub chat_plain: Vec<String>,
    pub selection: Option<TextSelection>,
    mouse_down: Option<(usize, usize, Option<String>)>,
}

impl App {
    pub fn new(config: Config) -> Self {
        let (tx, rx) = mpsc::channel();
        let (approval_tx, approval_rx) = mpsc::channel();
        let approval_rx = Arc::new(Mutex::new(approval_rx));
        let logger = TokenLogger::new(std::path::PathBuf::from(&config.paths.log_dir));

        // Coba jalankan MCP; aplikasi tetap jalan tanpa tool jika gagal.
        let mcp_client = McpClient::spawn(
            &config.mcp.command,
            &config.mcp.args,
            Some(&config.workspace),
        );
        let (mcp_opt, router, mcp_status) = match mcp_client {
            Ok(client) => {
                let status = format!(
                    "MCP terhubung ({} tool dari {})",
                    client.tools.len(),
                    if client.server_name.is_empty() { "server" } else { &client.server_name }
                );
                let router = ToolRouter::new(client.tools.clone());
                (Some(client), router, status)
            }
            Err(e) => (
                None,
                ToolRouter::new(Vec::new()),
                format!("MCP tidak tersedia: {}", e),
            ),
        };

        let mcp_tool_count = mcp_opt.as_ref().map(|c| c.tools.len());
        let database = Database::new(&config.db_path());
        let mut memory = Memory::new(config.history_limit());
        memory.add_info("Selamat datang di Priv. Ketik pesan, atau /help untuk perintah.");
        memory.add_info(mcp_status);

        let mut app = Self {
            database,
            memory,
            input: String::new(),
            input_cursor: 0,
            pastes: HashMap::new(),
            pending_images: HashMap::new(),
            palette_index: 0,
            follow_bottom: true,
            scroll_offset: 0,
            last_max_scroll: 0,
            quit: false,
            streaming: false,
            compacting: false,
            stream_buf: String::new(),
            reasoning_buf: String::new(),
            status: "Siap".to_string(),
            stats: Stats::default(),
            tool_history: Vec::new(),
            tool_runs: Vec::new(),
            running_tools: Vec::new(),
            turn_started: std::time::Instant::now(),
            pending_approval: None,
            session_name: new_session_name(),
            session_dirty: false,
            model_override: None,
            mcp: Arc::new(Mutex::new(mcp_opt)),
            mcp_tool_count,
            router,
            tx,
            rx,
            approval_tx,
            approval_rx,
            logger,
            last_breakdown: None,
            live_breakdown: None,
            turn_prompt: 0,
            turn_completion: 0,
            turn_cached: 0,
            turn_calls: 0,
            call_usage_known: true,
            live_output_est: 0,
            live_stream_chars: 0,
            live_thinking_open: true,
            reasoning_started: None,
            expanded_tools: HashSet::new(),
            tool_hit_rows: Vec::new(),
            tool_card_ids: Vec::new(),
            chat_inner: Rect::default(),
            chat_plain: Vec::new(),
            selection: None,
            mouse_down: None,
            config,
        };
        app
    }

    /// Simpan sesi aktif secara otomatis (dipanggil saat selesai giliran / keluar).
    /// Sesi baru yang belum pernah dipakai tidak disimpan agar tidak menumpuk sesi kosong.
    pub fn auto_save(&mut self) {
        if !self.session_dirty {
            return;
        }
        let name = if self.session_name.trim().is_empty() {
            "sesi-baru"
        } else {
            self.session_name.as_str()
        };
        let json = self.memory.to_json();
        if self.database.save_session(name, &json).is_ok() {
            self.session_dirty = false;
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if self.pending_approval.is_some() {
            let quit = key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL);
            if quit {
                let _ = self.approval_tx.send(false);
                self.pending_approval = None;
                self.quit = true;
                return;
            }
            let approve = matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter);
            let reject = matches!(key.code, KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc);
            if approve || reject {
                let _ = self.approval_tx.send(approve);
                self.pending_approval = None;
                self.status = if approve {
                    "Izin diberikan.".to_string()
                } else {
                    "Izin ditolak.".to_string()
                };
            }
            return;
        }
        if key.code == KeyCode::Char('k') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.set_input("/".to_string());
            self.palette_index = 0;
            return;
        }
        if key.modifiers.contains(KeyModifiers::ALT) {
            if let KeyCode::Char(c) = key.code {
                if let Some(d) = c.to_digit(10) {
                    if d >= 1 {
                        self.toggle_tool_card(d as usize);
                        return;
                    }
                }
            }
        }
        if key.code == KeyCode::Char('t') && key.modifiers.contains(KeyModifiers::CONTROL) {
            let last = self.tool_card_ids.len();
            if last > 0 {
                self.toggle_tool_card(last);
            }
            return;
        }
        if key.code == KeyCode::Char('v') && key.modifiers.contains(KeyModifiers::CONTROL) {
            self.attach_clipboard_image();
            return;
        }
        let palette_len = self.palette_matches().len();
        if palette_len > 0 {
            match key.code {
                KeyCode::Up => {
                    if self.palette_index == 0 {
                        self.palette_index = palette_len - 1;
                    } else {
                        self.palette_index -= 1;
                    }
                    return;
                }
                KeyCode::Down => {
                    self.palette_index = (self.palette_index + 1) % palette_len;
                    return;
                }
                KeyCode::Tab | KeyCode::Enter => {
                    self.choose_command();
                    return;
                }
                KeyCode::Esc => {
                    self.set_input(String::new());
                    self.palette_index = 0;
                    return;
                }
                _ => {}
            }
        }

        match key.code {
            KeyCode::Char('q') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.quit = true;
            }
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.quit = true;
            }
            KeyCode::Enter if key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.insert_input('\n');
                self.palette_index = 0;
            }
            KeyCode::Enter => self.submit(),
            KeyCode::Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.insert_input('\n');
                self.palette_index = 0;
            }
            KeyCode::Backspace => {
                if let Some((start, end, key)) = self.paste_ending_at(self.input_cursor) {
                    self.remove_paste_span(start, end, &key);
                } else if self.input_cursor > 0 {
                    let prev = prev_boundary(&self.input, self.input_cursor);
                    self.input.replace_range(prev..self.input_cursor, "");
                    self.input_cursor = prev;
                }
                self.palette_index = 0;
            }
            KeyCode::Delete => {
                if let Some((start, end, key)) = self.paste_starting_at(self.input_cursor) {
                    self.remove_paste_span(start, end, &key);
                } else if self.input_cursor < self.input.len() {
                    let next = next_boundary(&self.input, self.input_cursor);
                    self.input.replace_range(self.input_cursor..next, "");
                }
                self.palette_index = 0;
            }
            KeyCode::Esc => {
                self.set_input(String::new());
                self.palette_index = 0;
            }
            KeyCode::Left => {
                if let Some((start, _, _)) = self.paste_containing(self.input_cursor) {
                    self.input_cursor = start;
                } else {
                    self.input_cursor = prev_boundary(&self.input, self.input_cursor);
                }
            }
            KeyCode::Right => {
                if let Some((_, end, _)) = self.paste_containing(self.input_cursor) {
                    self.input_cursor = end;
                } else {
                    self.input_cursor = next_boundary(&self.input, self.input_cursor);
                }
            }
            KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.input_cursor = 0;
            }
            KeyCode::Char('e') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.input_cursor = self.input.len();
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.input.replace_range(0..self.input_cursor, "");
                self.input_cursor = 0;
                self.palette_index = 0;
            }
            KeyCode::Home => {
                if self.input.is_empty() {
                    self.follow_bottom = true;
                } else {
                    self.input_cursor = line_start(&self.input, self.input_cursor);
                }
            }
            KeyCode::End => {
                if self.input.is_empty() {
                    self.follow_bottom = true;
                } else {
                    self.input_cursor = line_end(&self.input, self.input_cursor);
                }
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.insert_input(c);
                self.palette_index = 0;
            }
            KeyCode::Up => {
                if self.input.contains('\n') {
                    self.move_input_cursor_vertical(false);
                } else {
                    self.scroll_up(1);
                }
            }
            KeyCode::Down => {
                if self.input.contains('\n') {
                    self.move_input_cursor_vertical(true);
                } else {
                    self.scroll_down(1);
                }
            }
            KeyCode::PageUp => self.scroll_up(8),
            KeyCode::PageDown => self.scroll_down(8),
            _ => {}
        }
    }

    fn set_input(&mut self, value: String) {
        self.input_cursor = value.len();
        self.input = value;
        self.pastes.clear();
        self.pending_images.clear();
    }

    /// Tangani teks hasil paste (bracketed paste). Teks panjang/multi-baris
    /// ditampilkan sebagai token `[pasted N chars]`, isi lengkap disimpan terpisah.
    pub fn handle_paste(&mut self, text: String) {
        if self.pending_approval.is_some() {
            return;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text.is_empty() {
            return;
        }
        let count = text.chars().count();
        if count > 80 || text.contains('\n') {
            let mut token = format!("[pasted {} chars]", count);
            if let Some(existing) = self.pastes.get(&token) {
                if existing != &text {
                    let mut n = 2;
                    loop {
                        let cand = format!("[pasted {} chars #{}]", count, n);
                        if !self.pastes.contains_key(&cand) {
                            token = cand;
                            break;
                        }
                        n += 1;
                    }
                }
            }
            self.pastes.insert(token.clone(), text);
            self.insert_str_at_cursor(&token);
        } else {
            self.insert_str_at_cursor(&text);
        }
        self.palette_index = 0;
    }

    /// Baca gambar dari clipboard dan sisipkan sebagai token di input.
    /// Gambar dikirim ke model sebagai bagian multimodal saat pesan dikirim.
    pub fn attach_clipboard_image(&mut self) {
        if self.pending_approval.is_some() {
            return;
        }
        match read_clipboard_image() {
            Ok(bytes) => {
                let kb = (bytes.len() as f64 / 1024.0).ceil() as u64;
                let size_text = if kb >= 1024 {
                    format!("{:.1} MB", kb as f64 / 1024.0).replace('.', ",")
                } else {
                    format!("{} KB", kb.max(1))
                };
                let mut token = format!("[Gambar: {}]", size_text);
                if self.pending_images.contains_key(&token) {
                    let mut n = 2;
                    loop {
                        let cand = format!("[Gambar {}: {}]", n, size_text);
                        if !self.pending_images.contains_key(&cand)
                            && !self.pastes.contains_key(&cand)
                        {
                            token = cand;
                            break;
                        }
                        n += 1;
                    }
                }
                let mime = detect_image_mime(&bytes);
                let data_url = format!(
                    "data:{};base64,{}",
                    mime,
                    base64_encode_bytes(&bytes)
                );
                self.pending_images.insert(token.clone(), data_url);
                self.insert_str_at_cursor(&token);
                self.status = format!("Gambar {} ditambahkan dari clipboard.", size_text);
                self.palette_index = 0;
            }
            Err(e) => {
                self.status = e;
            }
        }
    }

    /// Ambil data URL gambar yang tokennya muncul di input, berurutan sesuai posisi.
    fn images_in_input(&self, text: &str) -> Vec<String> {
        let mut found: Vec<(usize, String)> = Vec::new();
        for key in self.pending_images.keys() {
            if let Some(pos) = text.find(key.as_str()) {
                if let Some(url) = self.pending_images.get(key) {
                    found.push((pos, url.clone()));
                }
            }
        }
        found.sort_by_key(|(p, _)| *p);
        found.into_iter().map(|(_, url)| url).collect()
    }

    fn insert_str_at_cursor(&mut self, s: &str) {
        let at = self.input_cursor.min(self.input.len());
        self.input.insert_str(at, s);
        self.input_cursor = at + s.len();
    }

    /// Rentang byte semua token (paste teks & gambar) di input: (awal, akhir, token).
    fn paste_spans(&self) -> Vec<(usize, usize, String)> {
        let mut spans = Vec::new();
        for key in self.pastes.keys().chain(self.pending_images.keys()) {
            let mut from = 0usize;
            while let Some(pos) = self.input[from..].find(key.as_str()) {
                let start = from + pos;
                let end = start + key.len();
                spans.push((start, end, key.clone()));
                from = end;
            }
        }
        spans.sort_by_key(|(s, _, _)| *s);
        spans
    }

    fn paste_ending_at(&self, idx: usize) -> Option<(usize, usize, String)> {
        if idx == 0 {
            return None;
        }
        self.paste_spans()
            .into_iter()
            .find(|(_, end, _)| *end == idx)
    }

    fn paste_starting_at(&self, idx: usize) -> Option<(usize, usize, String)> {
        self.paste_spans()
            .into_iter()
            .find(|(start, _, _)| *start == idx)
    }

    fn paste_containing(&self, idx: usize) -> Option<(usize, usize, String)> {
        self.paste_spans()
            .into_iter()
            .find(|(start, end, _)| idx > *start && idx <= *end)
    }

    fn remove_paste_span(&mut self, start: usize, end: usize, key: &str) {
        self.input.replace_range(start..end, "");
        self.input_cursor = start;
        if !self.input.contains(key) {
            self.pastes.remove(key);
            self.pending_images.remove(key);
        }
    }

    /// Ganti semua token paste di teks dengan isi aslinya.
    fn expand_pastes(&self, text: &str) -> String {
        let mut spans = Vec::new();
        for key in self.pastes.keys() {
            let mut from = 0usize;
            while let Some(pos) = text[from..].find(key.as_str()) {
                let start = from + pos;
                let end = start + key.len();
                spans.push((start, end, key.clone()));
                from = end;
            }
        }
        if spans.is_empty() {
            return text.to_string();
        }
        spans.sort_by_key(|(s, _, _)| *s);
        let mut out = String::new();
        let mut last = 0usize;
        for (start, end, key) in spans {
            if start < last {
                continue;
            }
            out.push_str(&text[last..start]);
            if let Some(full) = self.pastes.get(&key) {
                out.push_str(full);
            }
            last = end;
        }
        out.push_str(&text[last..]);
        out
    }

    fn insert_input(&mut self, c: char) {
        let at = self.input_cursor.min(self.input.len());
        self.input.insert(at, c);
        self.input_cursor = at + c.len_utf8();
    }

    /// Pindah cursor naik/turun antar baris input multi-baris dengan kolom karakter terjaga.
    fn move_input_cursor_vertical(&mut self, down: bool) {
        let cur = self.input_cursor.min(self.input.len());
        let start = line_start(&self.input, cur);
        let col = self.input[start..cur].chars().count();
        if down {
            let end = line_end(&self.input, cur);
            if end >= self.input.len() {
                return;
            }
            let next_start = end + 1;
            let next_end = line_end(&self.input, next_start);
            self.input_cursor = byte_at_col(&self.input, next_start, next_end, col);
        } else {
            if start == 0 {
                return;
            }
            let prev_end = start - 1;
            let prev_start = line_start(&self.input, prev_end);
            self.input_cursor = byte_at_col(&self.input, prev_start, prev_end, col);
        }
    }

    /// Buka/tutup kartu tool berdasarkan urutan kemunculan (1-based).
    fn toggle_tool_card(&mut self, index: usize) {
        if index == 0 {
            return;
        }
        if let Some(id) = self.tool_card_ids.get(index - 1).cloned() {
            self.toggle_tool_id(id);
        }
    }

    fn toggle_tool_id(&mut self, id: String) {
        if id == "__live_thinking__" {
            self.live_thinking_open = !self.live_thinking_open;
            return;
        }
        if !self.expanded_tools.remove(&id) {
            self.expanded_tools.insert(id);
        }
    }

    /// Klik kiri pada header kartu tool untuk buka/tutup detailnya.
    fn in_chat(&self, ev: &MouseEvent) -> Option<(usize, usize)> {
        let r = self.chat_inner;
        if r.width == 0
            || r.height == 0
            || ev.column < r.x
            || ev.column >= r.x + r.width
            || ev.row < r.y
            || ev.row >= r.y + r.height
        {
            return None;
        }
        let line = (ev.row - r.y) as usize + self.scroll_offset as usize;
        let col = (ev.column - r.x) as usize;
        Some((line, col))
    }

    pub fn handle_mouse(&mut self, ev: MouseEvent) {
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.selection = None;
                if let Some((line, col)) = self.in_chat(&ev) {
                    let id = self
                        .tool_hit_rows
                        .iter()
                        .find(|(row, _)| *row == line)
                        .map(|(_, id)| id.clone());
                    self.mouse_down = Some((line, col, id));
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some((df, dc, _)) = self.mouse_down {
                    if let Some((line, col)) = self.in_chat(&ev) {
                        if line != df || col != dc {
                            self.selection = Some(TextSelection {
                                start_line: df,
                                start_col: dc,
                                end_line: line,
                                end_col: col,
                                active: true,
                            });
                        }
                    }
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if let Some((df, dc, id)) = self.mouse_down.take() {
                    if let Some(sel) = self.selection.take() {
                        if sel.active {
                            let text = self.selection_text(sel);
                            if !text.trim().is_empty() {
                                if self.copy_to_clipboard(&text) {
                                    self.info(format!(
                                        "{} karakter disalin ke clipboard.",
                                        text.chars().count()
                                    ));
                                } else {
                                    self.info("Gagal menyalin ke clipboard.");
                                }
                            }
                            return;
                        }
                    }
                    // Tanpa drag: klik kartu tool untuk buka/tutup.
                    if let Some((line, col)) = self.in_chat(&ev) {
                        if line == df && col == dc {
                            if let Some(id) = id {
                                self.toggle_tool_id(id);
                            }
                        }
                    }
                }
            }
            MouseEventKind::ScrollUp => self.scroll_up(3),
            MouseEventKind::ScrollDown => self.scroll_down(3),
            _ => {}
        }
    }

    /// Ambil teks dari rentang seleksi berdasarkan baris visual yang dirender.
    fn selection_text(&self, sel: TextSelection) -> String {
        let mut a = (sel.start_line, sel.start_col);
        let mut b = (sel.end_line, sel.end_col);
        if (b.0, b.1) < (a.0, a.1) {
            std::mem::swap(&mut a, &mut b);
        }
        if self.chat_plain.is_empty() {
            return String::new();
        }
        let max_line = self.chat_plain.len() - 1;
        let a_line = a.0.min(max_line);
        let b_line = b.0.min(max_line);
        let mut out: Vec<String> = Vec::new();
        for li in a_line..=b_line {
            let line = &self.chat_plain[li];
            let start_col = if li == a_line { a.1 } else { 0 };
            let end_col = if li == b_line { b.1 } else { usize::MAX };
            let start_b = col_to_byte(line, start_col);
            let end_b = if end_col == usize::MAX {
                line.len()
            } else {
                col_to_byte(line, end_col.saturating_add(1))
            };
            let slice = if start_b <= end_b && end_b <= line.len() {
                &line[start_b..end_b]
            } else {
                ""
            };
            out.push(slice.trim_end().to_string());
        }
        out.join("\n").trim_end().to_string()
    }

    fn copy_to_clipboard(&self, text: &str) -> bool {
        use std::io::Write;
        use std::process::{Command, Stdio};

        let try_cmd = |prog: &str, args: &[&str]| -> bool {
            let Ok(mut child) = Command::new(prog)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            else {
                return false;
            };
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            child.wait().map(|s| s.success()).unwrap_or(false)
        };

        if std::env::var("TMUX").is_ok() && try_cmd("tmux", &["load-buffer", "-w", "-"]) {
            return true;
        }
        if try_cmd("wl-copy", &[]) {
            return true;
        }
        if try_cmd("xclip", &["-selection", "clipboard"]) {
            return true;
        }
        if try_cmd("xsel", &["--clipboard", "--input"]) {
            return true;
        }
        // Fallback universal: OSC 52 ke terminal.
        let b64 = base64_encode(text);
        let seq = format!("\x1b]52;c;{}\x07", b64);
        let mut out = std::io::stdout();
        let ok = out.write_all(seq.as_bytes()).is_ok();
        let _ = out.flush();
        ok
    }

    /// Daftar perintah yang cocok dengan input saat ini (hanya nama, belum ada argumen).
    pub fn palette_matches(&self) -> Vec<&'static CommandDef> {
        if !self.input.starts_with('/')
            || self.input.contains(' ')
            || self.input.contains('\n')
        {
            return Vec::new();
        }
        let prefix = self.input.as_str();
        COMMANDS
            .iter()
            .filter(|c| c.name.starts_with(prefix))
            .collect()
    }

    fn choose_command(&mut self) {
        let matches = self.palette_matches();
        if matches.is_empty() {
            return;
        }
        let idx = self.palette_index.min(matches.len() - 1);
        let cmd = matches[idx];
        if cmd.has_args {
            self.set_input(format!("{} ", cmd.name));
            self.palette_index = 0;
        } else {
            self.set_input(cmd.name.to_string());
            self.palette_index = 0;
            self.submit();
        }
    }

    fn scroll_up(&mut self, n: u16) {
        self.follow_bottom = false;
        self.scroll_offset = self.scroll_offset.saturating_sub(n);
    }

    fn scroll_down(&mut self, n: u16) {
        self.scroll_offset = self.scroll_offset.saturating_add(n).min(self.last_max_scroll);
        if self.scroll_offset >= self.last_max_scroll {
            self.follow_bottom = true;
        }
    }

    fn submit(&mut self) {
        self.palette_index = 0;
        let expanded = self.expand_pastes(&self.input);
        let text = expanded.trim().to_string();
        if text.is_empty() {
            return;
        }
        if text.starts_with('/') {
            self.handle_slash(&text);
            self.set_input(String::new());
            return;
        }
        if self.streaming {
            self.status = "Tunggu jawaban selesai…".to_string();
            return;
        }

        let images = self.images_in_input(&self.input);
        self.set_input(String::new());
        self.session_dirty = true;
        if images.is_empty() {
            self.memory.add_user(text.clone());
        } else {
            self.memory.add_user_with_images(text.clone(), images);
        }
        self.follow_bottom = true;

        self.start_turn(&text);
    }

    fn start_turn(&mut self, user_text: &str) {
        let cfg = self.config.clone();
        let history = self.memory.llm_messages();
        let facts = self
            .database
            .get_relevant_facts(cfg.memory_top_k)
            .unwrap_or_default()
            .into_iter()
            .map(|f| f.fact)
            .collect::<Vec<_>>();

        let mut routed = self.router.route(user_text, 10);
        if routed.is_empty() && !self.router.is_empty() {
            routed = self.router.default_tools();
        }
        let model = self.pick_model(user_text, !routed.is_empty());

        // Peringatan anggaran konteks sebelum request dikirim.
        let estimated = self.memory.estimated_tokens();
        if estimated >= cfg.effective_context() {
            self.info(format!(
                "Peringatan: estimasi prompt ({}) melebihi batas konteks ({}). Pertimbangkan /compact.",
                estimated,
                cfg.effective_context()
            ));
        } else if cfg.is_budget_warning(estimated) {
            self.info(format!(
                "Peringatan anggaran: estimasi prompt {} token ({}% dari konteks).",
                estimated,
                (estimated as f32 / cfg.effective_context() as f32 * 100.0) as u32
            ));
        }

        self.streaming = true;
        self.turn_started = std::time::Instant::now();
        self.stream_buf.clear();
        self.reasoning_buf.clear();
        self.reasoning_started = None;
        self.live_breakdown = None;
        self.turn_prompt = 0;
        self.turn_completion = 0;
        self.turn_cached = 0;
        self.turn_calls = 0;
        self.call_usage_known = true;
        self.live_output_est = 0;
        self.live_stream_chars = 0;
        self.live_thinking_open = true;
        self.status = format!("Menghubungi {}…", model);

        let tx = self.tx.clone();
        let mcp = self.mcp.clone();
        let approval_rx = self.approval_rx.clone();
        std::thread::spawn(move || {
            agent::run_turn(cfg, model, history, facts, routed, mcp, approval_rx, tx);
        });
    }

    fn pick_model(&self, user_text: &str, has_tools: bool) -> String {
        if let Some(m) = &self.model_override {
            return m.clone();
        }
        // Tugas yang membutuhkan tool dianggap cukup kompleks untuk model utama.
        if has_tools {
            return self.config.main_model.clone();
        }
        let router = ModelRouter::new(self.config.clone());
        let (_, model) = router.get_routing_info(user_text);
        model
    }

    pub fn current_model(&self) -> String {
        self.model_override
            .clone()
            .unwrap_or_else(|| self.config.main_model.clone())
    }

    fn handle_slash(&mut self, cmd: &str) {
        let mut parts = cmd.trim().splitn(2, ' ');
        let name = parts.next().unwrap_or("");
        let arg = parts.next().unwrap_or("").trim();

        match name {
            "/quit" | "/exit" => self.quit = true,
            "/clear" => {
                self.memory.clear();
                self.info("Riwayat percakapan dibersihkan.");
                self.session_dirty = true;
                self.auto_save();
            }
            "/compact" => self.start_compaction(),
            "/model" => self.cmd_model(arg),
            "/tools" => {
                let mut text = self.router.summary();
                if self.router.is_empty() {
                    text = format!("{}\nPeriksa mcp.command di config.", text);
                }
                self.info(format!("Tool tersedia:\n{}", text));
            }
            "/skills" => {
                let all = crate::skills::load_all(&self.config.skills_dir);
                let text = crate::skills::list_text(&self.config.skills_dir, &all);
                self.info(text);
            }
            "/tokens" => self.cmd_tokens(),
            "/save" => self.cmd_save(arg),
            "/load" => self.cmd_load(arg),
            "/sessions" => self.cmd_sessions(),
            "/mode" => self.cmd_mode(arg),
            "/permissions" | "/premissions" => self.cmd_permissions(arg),
            "/ingat" => {
                if arg.is_empty() {
                    self.info("Pakai: /ingat <fakta>");
                } else {
                    match self.database.save_fact(arg, 1.0) {
                        Ok(_) => self.info(format!("Fakta disimpan ke memori jangka panjang: {}", arg)),
                        Err(e) => self.info(format!("Gagal menyimpan fakta: {}", e)),
                    }
                }
            }
            "/help" => self.info(help_text()),
            _ => self.info(format!("Perintah tidak dikenal: {}. Ketik /help.", name)),
        }
    }

    fn cmd_model(&mut self, arg: &str) {
        let arg = arg.trim();
        match arg {
            "" => {
                self.info(format!(
                    "Model aktif: {} (override: {})\nModel utama: {}\nModel murah: {}\nProvider:\n{}\nPakai: /model auto | /model main | /model cheap | /model <provider/model-id>",
                    self.current_model(),
                    self.model_override.as_deref().unwrap_or("tidak ada"),
                    self.config.main_model,
                    self.config.cheap_model,
                    self.config.providers_summary()
                ));
            }
            "auto" => {
                self.model_override = None;
                self.info("Routing model dikembalikan ke otomatis.");
            }
            "main" => {
                self.model_override = Some(self.config.main_model.clone());
                self.info(format!("Model di-override ke model utama: {}", self.config.main_model));
            }
            "cheap" => {
                self.model_override = Some(self.config.cheap_model.clone());
                self.info(format!("Model di-override ke model murah: {}", self.config.cheap_model));
            }
            other => {
                self.model_override = Some(other.to_string());
                self.info(format!("Model di-override ke: {}", other));
            }
        }
    }

    fn cmd_tokens(&mut self) {
        let s = &self.stats;
        let mut text = format!(
            "Statistik sesi:\n- Token input: {}\n- Token output: {}\n- Token dari cache: {}\n- Jumlah panggilan: {}\n- Total pemakaian: {}",
            s.input_tokens,
            s.output_tokens,
            s.cache_tokens,
            s.call_count,
            s.total()
        );
        if let Some(b) = &self.last_breakdown {
            text.push_str(&format!(
                "\n\nRequest terakhir:\n- System: {}\n- Tool: {}\n- Riwayat: {}\n- Hasil tool: {}\n- Output: {}\n- Total: {}",
                b.system_tokens,
                b.tool_tokens,
                b.history_tokens,
                b.tool_result_tokens,
                b.output_tokens,
                b.total_tokens
            ));
        }
        match self.logger.read_tail(10) {
            Ok(tail) if !tail.trim().is_empty() => {
                text.push_str(&format!("\n\nLog terakhir:\n{}", tail));
            }
            _ => {}
        }
        self.info(text);
    }

    fn cmd_save(&mut self, arg: &str) {
        let name = if arg.is_empty() { "default" } else { arg };
        let json = self.memory.to_json();
        let result = match self.database.load_session(name) {
            Ok(Some(session)) => self.database.update_session(session.id, &json).map(|_| session.id),
            _ => self.database.save_session(name, &json),
        };
        match result {
            Ok(id) => {
                self.session_name = name.to_string();
                self.session_dirty = false;
                self.info(format!("Sesi '{}' disimpan (id {}).", name, id));
            }
            Err(e) => self.info(format!("Gagal menyimpan sesi: {}", e)),
        }
    }

    fn cmd_sessions(&mut self) {
        let rows = match self.database.list_sessions() {
            Ok(r) => r,
            Err(e) => {
                self.info(format!("Gagal membaca daftar sesi: {}", e));
                return;
            }
        };
        if rows.is_empty() {
            self.info("Belum ada sesi tersimpan. Sesi aktif disimpan otomatis saat keluar.");
            return;
        }
        let mut lines = vec!["Sesi tersimpan (terbaru di atas):".to_string()];
        for s in rows {
            let msgs = Memory::from_json(&s.messages).unwrap_or_default();
            let count = msgs.iter().filter(|m| m.role != "info").count();
            let preview = msgs
                .iter()
                .find(|m| m.role == "user")
                .map(|m| {
                    let one = m.content.replace('\n', " ");
                    let short: String = one.chars().take(40).collect();
                    if one.chars().count() > 40 {
                        format!("{}…", short)
                    } else {
                        short
                    }
                })
                .unwrap_or_else(|| "(kosong)".to_string());
            let mark = if s.name == self.session_name { "*" } else { " " };
            lines.push(format!(
                "- {} {} · {} pesan · {} · \"{}\"",
                mark,
                s.name,
                count,
                format_epoch(&s.updated_at),
                preview
            ));
        }
        lines.push("Pakai: /load <nama> untuk membuka sesi, /save [nama] untuk menamai sesi aktif.".to_string());
        self.info(lines.join("\n"));
    }

    fn cmd_load(&mut self, arg: &str) {
        let name = if arg.is_empty() { "default" } else { arg };
        match self.database.load_session(name) {
            Ok(Some(session)) => match Memory::from_json(&session.messages) {
                Ok(msgs) => {
                    let count = msgs.len();
                    self.memory.load(msgs);
                    self.follow_bottom = true;
                    self.session_name = name.to_string();
                    self.session_dirty = false;
                    self.info(format!("Sesi '{}' dimuat ({} pesan). Gunakan /sessions untuk daftar sesi.", name, count));
                }
                Err(e) => self.info(format!("Gagal memuat sesi: {}", e)),
            },
            Ok(None) => self.info(format!("Sesi '{}' tidak ditemukan.", name)),
            Err(e) => self.info(format!("Gagal memuat sesi: {}", e)),
        }
    }

    fn cmd_permissions(&mut self, arg: &str) {
        let arg = arg.trim();
        if arg.is_empty() {
            self.info(format!(
                "Izin tool aktif: {}\nPilihan: /permissions low | med | high\n- low  : semua tool perlu persetujuan\n- med  : tool rawan (tulis/hapus/eksekusi/git/db/docker/paket) perlu persetujuan\n- high : akses penuh tanpa persetujuan",
                tools::permission_label(&self.config.permissions)
            ));
            return;
        }
        let level = match arg.to_lowercase().as_str() {
            "low" | "rendah" | "strict" | "ketat" => "low",
            "med" | "medium" | "sedang" => "medium",
            "high" | "tinggi" | "full" | "penuh" | "bebas" => "high",
            _ => {
                self.info("Pakai: /permissions low | med | high");
                return;
            }
        };
        self.config.permissions = level.to_string();
        self.info(format!("Izin tool diubah ke: {}", tools::permission_label(level)));
    }

    fn cmd_mode(&mut self, arg: &str) {
        let mode: String = match arg {
            "saving" | "hemat" => "saving".to_string(),
            "balanced" | "seimbang" => "balanced".to_string(),
            "extended" | "longgar" => "extended".to_string(),
            "" => match self.config.mode.as_str() {
                "saving" => "balanced".to_string(),
                "balanced" => "extended".to_string(),
                _ => "saving".to_string(),
            },
            _ => {
                self.info("Pakai: /mode saving|balanced|extended");
                return;
            }
        };
        self.config.mode = mode;
        self.memory.set_max_history(self.config.history_limit());
        self.info(format!("Mode diubah ke: {}", self.config.mode));
    }

    fn info(&mut self, text: impl Into<String>) {
        self.memory.add_info(text);
        self.follow_bottom = true;
    }

    fn start_compaction(&mut self) {
        if self.streaming || self.compacting {
            self.status = "Sedang ada proses berjalan…".to_string();
            return;
        }
        let keep_count = 8;
        let (to_summarize, keep) = self.memory.split_for_compaction(keep_count);
        if to_summarize.is_empty() {
            self.info("Tidak ada riwayat lama yang perlu diringkas.");
            return;
        }
        self.compacting = true;
        self.status = format!("Meringkas {} pesan dengan model murah…", to_summarize.len());
        let cfg = self.config.clone();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            agent::run_compaction(cfg, to_summarize, keep, tx);
        });
    }

    /// Simpan reasoning yang sudah selesai ke riwayat sebagai kartu lipat.
    fn archive_reasoning(&mut self) {
        let text = self.reasoning_buf.trim().to_string();
        self.reasoning_buf.clear();
        let started = self.reasoning_started.take();
        if text.is_empty() {
            return;
        }
        let duration_ms = started
            .map(|t| t.elapsed().as_millis() as u64)
            .unwrap_or(0);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let id = format!("think-{}-{}", self.turn_calls, now);
        self.memory
            .add_info(format!("@thinking {}\n{}\n@body\n{}", id, duration_ms, text));
        self.session_dirty = true;
    }

    fn refresh_live_output_est(&mut self) {
        if self.call_usage_known {
            self.live_output_est = 0;
        } else {
            self.live_output_est = (self.live_stream_chars as f32 / 4.0).ceil() as u64;
        }
    }

    fn live_prompt_estimate(&self) -> u64 {
        match &self.live_breakdown {
            Some(b) => {
                (b.system_tokens + b.tool_tokens + b.history_tokens + b.tool_result_tokens) as u64
            }
            None => self.memory.estimated_tokens() as u64,
        }
    }

    /// Statistik sesi termasuk estimasi live selama streaming.
    pub fn live_stats(&self) -> Stats {
        if !self.streaming {
            return self.stats.clone();
        }
        let mut s = self.stats.clone();
        s.input_tokens += self.turn_prompt;
        if !self.call_usage_known {
            s.input_tokens += self.live_prompt_estimate();
        }
        s.output_tokens += self.turn_completion;
        if !self.call_usage_known {
            s.output_tokens += self.live_output_est;
        }
        s.cache_tokens += self.turn_cached;
        s.call_count += self.turn_calls;
        s
    }

    /// Proses event dari thread agent dan kompaksi.
    pub fn poll_events(&mut self) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                AppEvent::Chunk(s) => {
                    // Saat jawaban mulai mengalir, lipat blok berpikir menjadi
                    // kartu riwayat agar jawaban langsung terlihat.
                    if !self.reasoning_buf.trim().is_empty() {
                        self.archive_reasoning();
                    }
                    self.live_stream_chars += s.chars().count();
                    self.refresh_live_output_est();
                    self.stream_buf.push_str(&s);
                    self.follow_bottom = true;
                }
                AppEvent::StreamReset(s) => {
                    self.archive_reasoning();
                    self.stream_buf = s;
                    self.follow_bottom = true;
                }
                AppEvent::Reasoning(s) => {
                    if self.reasoning_started.is_none() {
                        self.reasoning_started = Some(std::time::Instant::now());
                    }
                    self.live_stream_chars += s.chars().count();
                    self.refresh_live_output_est();
                    self.reasoning_buf.push_str(&s);
                    self.follow_bottom = true;
                }
                AppEvent::ReasoningReset => {
                    self.archive_reasoning();
                }
                AppEvent::ToolStatus(s) => {
                    self.status = s;
                }
                AppEvent::CallStarted {
                    sys_tokens,
                    tool_tokens,
                    history_tokens,
                    tool_result_tokens,
                } => {
                    let total = sys_tokens + tool_tokens + history_tokens + tool_result_tokens;
                    self.live_breakdown = Some(TokenBreakdown {
                        system_tokens: sys_tokens as u32,
                        tool_tokens: tool_tokens as u32,
                        history_tokens: history_tokens as u32,
                        tool_result_tokens: tool_result_tokens as u32,
                        output_tokens: 0,
                        total_tokens: total as u32,
                        cache_hit: false,
                    });
                    self.call_usage_known = false;
                    self.live_output_est = 0;
                    self.live_stream_chars = 0;
                    self.turn_calls += 1;
                }
                AppEvent::CallUsage {
                    prompt_tokens,
                    completion_tokens,
                    cached_tokens,
                } => {
                    self.turn_prompt += prompt_tokens;
                    self.turn_completion += completion_tokens;
                    self.turn_cached += cached_tokens;
                    self.call_usage_known = true;
                    self.live_output_est = 0;
                }
                AppEvent::Done {
                    prompt_tokens,
                    completion_tokens,
                    cached_tokens,
                    calls,
                    sys_tokens,
                    tool_tokens,
                    history_tokens,
                    tool_result_tokens,
                } => {
                    self.archive_reasoning();
                    if !self.stream_buf.is_empty() {
                        self.memory.add_assistant(self.stream_buf.clone());
                    }
                    self.stream_buf.clear();
                    self.streaming = false;
                    self.running_tools.clear();
                    self.status = "Siap".to_string();
                    self.live_breakdown = None;
                    self.turn_prompt = 0;
                    self.turn_completion = 0;
                    self.turn_cached = 0;
                    self.turn_calls = 0;
                    self.call_usage_known = true;
                    self.live_output_est = 0;
                    self.live_stream_chars = 0;
                    self.live_thinking_open = true;

                    self.stats.input_tokens += prompt_tokens;
                    self.stats.output_tokens += completion_tokens;
                    self.stats.cache_tokens += cached_tokens;
                    self.stats.call_count += calls;

                    let breakdown = TokenBreakdown {
                        system_tokens: sys_tokens as u32,
                        tool_tokens: tool_tokens as u32,
                        history_tokens: history_tokens as u32,
                        tool_result_tokens: tool_result_tokens as u32,
                        output_tokens: completion_tokens as u32,
                        total_tokens: (sys_tokens
                            + tool_tokens
                            + history_tokens
                            + tool_result_tokens
                            + completion_tokens) as u32,
                        cache_hit: cached_tokens > 0,
                    };
                    let _ = self.logger.log_breakdown(&breakdown, &self.current_model());
                    self.last_breakdown = Some(breakdown);
                    self.auto_save();
                    self.maybe_auto_compact();
                }
                AppEvent::Compacted { summary, keep } => {
                    self.compacting = false;
                    self.status = "Siap".to_string();
                    self.memory.apply_compaction(summary, keep);
                    // Segarkan breakdown konteks agar sidebar langsung
                    // mencerminkan riwayat yang baru diringkas.
                    let hist_tokens = self.memory.estimated_tokens();
                    if let Some(b) = &mut self.last_breakdown {
                        b.history_tokens = hist_tokens;
                        b.tool_result_tokens = 0;
                        b.total_tokens = b.system_tokens
                            + b.tool_tokens
                            + b.history_tokens
                            + b.tool_result_tokens
                            + b.output_tokens;
                    }
                    self.info("Riwayat lama telah diringkas.");
                    self.follow_bottom = true;
                    self.auto_save();
                }
                AppEvent::ToolStarted {
                    id,
                    name,
                    arguments,
                } => {
                    self.running_tools.push(RunningTool {
                        name: name.clone(),
                        started: std::time::Instant::now(),
                    });
                    let req = serde_json::from_str::<serde_json::Value>(&arguments)
                        .ok()
                        .and_then(|v| serde_json::to_string_pretty(&v).ok())
                        .unwrap_or(arguments);
                    self.memory
                        .add_info(tool_card(&id, &name, "running", None, &req, ""));
                    self.follow_bottom = true;
                }
                AppEvent::ToolUsed {
                    id,
                    name,
                    duration_ms,
                    output,
                } => {
                    if let Some(pos) = self.running_tools.iter().position(|t| t.name == name) {
                        self.running_tools.remove(pos);
                    }
                    if let Some(entry) = self.tool_history.iter_mut().find(|(n, _)| n == &name) {
                        entry.1 += 1;
                    } else {
                        self.tool_history.push((name.clone(), 1));
                    }
                    let res = truncate_chars(&output, 6000);
                    let mut req = String::new();
                    for m in self.memory.display().iter().rev() {
                        if m.role == "info"
                            && m.content.starts_with(&format!("@toolcard {}\n", id))
                        {
                            req = extract_request(&m.content);
                            break;
                        }
                    }
                    let status = if output.trim_start().starts_with("ERROR:") {
                        "error"
                    } else {
                        "done"
                    };
                    self.memory.update_tool_card(
                        &id,
                        tool_card(&id, &name, status, Some(duration_ms), &req, &res),
                    );
                    if let Some(b) = &mut self.live_breakdown {
                        let t = estimate_tokens(&output) as u32;
                        b.tool_result_tokens = b.tool_result_tokens.saturating_add(t);
                        b.total_tokens = b.total_tokens.saturating_add(t);
                    }
                    self.tool_runs.push(ToolRun {
                        name,
                        duration_ms,
                    });
                    if self.tool_runs.len() > 8 {
                        let excess = self.tool_runs.len() - 8;
                        self.tool_runs.drain(0..excess);
                    }
                }
                AppEvent::ApprovalRequest { name, arguments } => {
                    let req = serde_json::from_str::<serde_json::Value>(&arguments)
                        .ok()
                        .and_then(|v| serde_json::to_string_pretty(&v).ok())
                        .unwrap_or(arguments);
                    self.pending_approval = Some((name.clone(), req));
                    self.status = format!("Menunggu izin tool {} (y/n)…", name);
                }
                AppEvent::Info(s) => {
                    self.info(s);
                }
                AppEvent::Error(s) => {
                    self.archive_reasoning();
                    self.streaming = false;
                    self.compacting = false;
                    self.running_tools.clear();
                    self.stream_buf.clear();
                    self.live_breakdown = None;
                    self.turn_prompt = 0;
                    self.turn_completion = 0;
                    self.turn_cached = 0;
                    self.turn_calls = 0;
                    self.call_usage_known = true;
                    self.live_output_est = 0;
                    self.live_stream_chars = 0;
                    self.status = "Error".to_string();
                    self.info(format!("Error: {}", s));
                }
            }
        }
    }

    fn maybe_auto_compact(&mut self) {
        if self.compacting || self.streaming {
            return;
        }
        if self.memory.needs_compaction(self.config.compaction_limit()) {
            self.start_compaction();
        }
    }

    pub fn status_model(&self) -> String {
        self.model_override
            .clone()
            .unwrap_or_else(|| "auto".to_string())
    }

    /// Jumlah tool MCP yang dimuat, atau None bila MCP tidak terhubung.
    pub fn mcp_tool_count(&self) -> Option<usize> {
        self.mcp_tool_count
    }

    /// Jumlah pemakaian tool berdasarkan nama.
    pub fn tool_count(&self, name: &str) -> u64 {
        self.tool_history
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, c)| *c)
            .unwrap_or(0)
    }
}

fn help_text() -> &'static str {
    "Perintah:\n\
     /clear - bersihkan riwayat\n\
     /compact - ringkas riwayat lama menjadi rolling summary\n\
     /model [auto|main|cheap|<nama>] - atur/override model\n\
     /tools - daftar tool MCP yang dimuat\n\
     /tokens - statistik token dan breakdown per komponen\n\
     /save [nama] - simpan sesi ke database\n\
     /load [nama] - muat sesi dari database\n\
     /sessions - daftar sesi tersimpan\n\
     /mode [saving|balanced|extended] - ubah mode hemat\n\
     /permissions [low|med|high] - atur izin eksekusi tool\n\
     /ingat <fakta> - simpan fakta ke memori jangka panjang\n\
     /quit - keluar\n\n\
     Ketik / atau Ctrl+K untuk membuka daftar perintah (↑↓ pilih, Enter/Tab jalankan).\n\n\
     Tool: Ctrl+T buka/tutup kartu tool terakhir, Alt+1..9 kartu tool ke-N. Klik baris tool/berpikir untuk buka/tutup.
     Gambar: Ctrl+V tempel gambar dari clipboard (PNG/JPEG/WebP).\n     Navigasi: Enter kirim, Shift+Enter baris baru, PgUp/PgDn scroll, Ctrl+Q keluar."
}


fn tool_card(
    id: &str,
    name: &str,
    status: &str,
    duration_ms: Option<u64>,
    req: &str,
    res: &str,
) -> String {
    let mut s = format!("@toolcard {}\n{}\n@status {}\n", id, name, status);
    if let Some(ms) = duration_ms {
        s.push_str(&format!("@duration {}\n", ms));
    }
    s.push_str(&format!("@request\n{}\n@result\n{}", req, res));
    s
}

fn extract_request(content: &str) -> String {
    let mut out = Vec::new();
    let mut in_req = false;
    for line in content.lines().skip(1) {
        if line == "@request" {
            in_req = true;
            continue;
        }
        if line == "@result" {
            break;
        }
        if in_req {
            out.push(line);
        }
    }
    out.join("\n")
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max).collect();
        out.push_str("\n… (dipotong)");
        out
    }
}


fn prev_boundary(s: &str, idx: usize) -> usize {
    let idx = idx.min(s.len());
    s[..idx]
        .char_indices()
        .next_back()
        .map(|(i, _)| i)
        .unwrap_or(0)
}

fn next_boundary(s: &str, idx: usize) -> usize {
    let idx = idx.min(s.len());
    s[idx..]
        .chars()
        .next()
        .map(|c| idx + c.len_utf8())
        .unwrap_or(s.len())
}

fn line_start(s: &str, idx: usize) -> usize {
    let idx = idx.min(s.len());
    s[..idx].rfind('\n').map(|i| i + 1).unwrap_or(0)
}

fn line_end(s: &str, idx: usize) -> usize {
    let idx = idx.min(s.len());
    s[idx..].find('\n').map(|i| idx + i).unwrap_or(s.len())
}

fn byte_at_col(s: &str, start: usize, end: usize, col: usize) -> usize {
    let slice = &s[start..end];
    let mut byte = start;
    for (i, (off, _)) in slice.char_indices().enumerate() {
        if i == col {
            byte = start + off;
            return byte;
        }
        byte = start + off;
    }
    if col >= slice.chars().count() {
        end
    } else {
        byte
    }
}


/// Kolom tampilan (lebar karakter) -> indeks byte pada string.
fn col_to_byte(s: &str, col: usize) -> usize {
    let mut width = 0usize;
    for (i, ch) in s.char_indices() {
        if width >= col {
            return i;
        }
        width += unicode_width::UnicodeWidthChar::width(ch).unwrap_or(1);
    }
    s.len()
}

fn base64_encode(input: &str) -> String {
    base64_encode_bytes(input.as_bytes())
}

fn base64_encode_bytes(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn detect_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        "image/png"
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/png"
    }
}

fn run_clipboard_cmd(program: &str, args: &[&str]) -> Option<Vec<u8>> {
    let out = std::process::Command::new(program).args(args).output().ok()?;
    if out.status.success() && !out.stdout.is_empty() {
        Some(out.stdout)
    } else {
        None
    }
}

/// Baca gambar dari clipboard sistem (Wayland `wl-paste` atau X11 `xclip`).
fn read_clipboard_image() -> Result<Vec<u8>, String> {
    let mut bytes: Option<Vec<u8>> = None;

    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Some(types) = run_clipboard_cmd("wl-paste", &["--list-types"]) {
            let types = String::from_utf8_lossy(&types).to_lowercase();
            for mime in ["image/png", "image/jpeg", "image/webp", "image/gif"] {
                if types.lines().any(|l| l.trim() == mime) {
                    if let Some(data) =
                        run_clipboard_cmd("wl-paste", &["--type", mime, "--no-newline"])
                    {
                        bytes = Some(data);
                        break;
                    }
                }
            }
        }
    }
    if bytes.is_none() {
        for mime in ["image/png", "image/jpeg", "image/webp"] {
            if let Some(data) = run_clipboard_cmd(
                "xclip",
                &["-selection", "clipboard", "-t", mime, "-o"],
            ) {
                bytes = Some(data);
                break;
            }
        }
    }

    let data = bytes.ok_or_else(|| {
        "Clipboard tidak berisi gambar (butuh wl-paste di Wayland atau xclip di X11).".to_string()
    })?;
    if data.len() > 8 * 1024 * 1024 {
        return Err(format!(
            "Gambar terlalu besar ({} KB, maksimal 8 MB).",
            data.len() / 1024
        ));
    }
    let valid = data.starts_with(&[0x89, b'P', b'N', b'G'])
        || data.starts_with(&[0xff, 0xd8, 0xff])
        || data.starts_with(b"GIF8")
        || (data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WEBP");
    if !valid {
        return Err("Data clipboard bukan gambar yang didukung (PNG/JPEG/GIF/WebP).".to_string());
    }
    Ok(data)
}


/// Nama sesi baru yang unik berdasarkan waktu lokal.
fn new_session_name() -> String {
    let stamp = std::process::Command::new("date")
        .arg("+%Y%m%d-%H%M%S")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs().to_string())
                .unwrap_or_else(|_| "baru".to_string())
        });
    format!("sesi-{}", stamp)
}

/// Format timestamp epoch (detik) menjadi tanggal lokal yang mudah dibaca.
fn format_epoch(secs: &str) -> String {
    let Ok(n) = secs.parse::<i64>() else {
        return secs.to_string();
    };
    std::process::Command::new("date")
        .args(["-d", &format!("@{}", n), "+%Y-%m-%d %H:%M"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| secs.to_string())
}
