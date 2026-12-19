use crate::config::{Config, estimate_tokens};
use crate::mcp::{McpClient, McpTool};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

/// Router tool sederhana berbasis kata kunci / kelompok.
pub struct ToolRouter {
    tools: Vec<McpTool>,
}

impl ToolRouter {
    pub fn new(tools: Vec<McpTool>) -> Self {
        Self { tools }
    }

    pub fn all(&self) -> &[McpTool] {
        &self.tools
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    /// Pilih tool yang relevan berdasarkan pesan pengguna.
    pub fn route(&self, message: &str, max_tools: usize) -> Vec<McpTool> {
        if self.tools.is_empty() {
            return Vec::new();
        }
        let m = message.to_lowercase();
        let mut groups: HashSet<&'static str> = HashSet::new();

        if contains_any(
            &m,
            &[
                "baca", "file", "folder", "direktori", "directory", "dir", "tulis",
                "hapus", "pindah", "list", "ls", "cek", "lihat isi", "isi folder",
                "isi direktori", "struktur", "buka file", "buka folder",
            ],
        ) {
            groups.insert("files");
        }
        if contains_any(&m, &["grep", "cari", "search", "temukan", "symbol", "fungsi", "refactor", "replace", "regex"]) {
            groups.insert("search");
        }
        if contains_any(&m, &["jalankan", "command", "perintah", "shell", "terminal", "test", "build", "compile", "cargo", "npm", "python", "script"]) {
            groups.insert("shell");
        }
        if contains_any(&m, &["git", "commit", "diff", "branch", "repo"]) {
            groups.insert("git");
        }
        if contains_any(&m, &["sql", "database", "sqlite", "query", "tabel"]) {
            groups.insert("db");
        }
        if contains_any(&m, &["docker", "container", "image"]) {
            groups.insert("docker");
        }
        if contains_any(&m, &["install", "package", "dependensi", "dependensi"]) {
            groups.insert("pkg");
        }
        if contains_any(&m, &["complexity", "lint", "format", "analisis kode"]) {
            groups.insert("analysis");
        }

        // Jika pengguna menyebut nama tool secara eksplisit, sertakan kelompoknya.
        for t in &self.tools {
            if m.contains(&t.name.to_lowercase()) {
                groups.insert(group_of(&t.name));
            }
        }

        if groups.is_empty() {
            return Vec::new();
        }

        self.tools
            .iter()
            .filter(|t| groups.contains(group_of(&t.name)))
            .take(max_tools)
            .cloned()
            .collect()
    }

    /// Tool inti yang selalu dikirim bila router tidak menemukan kata kunci,
    /// agar model tetap bisa memanggil tool untuk permintaan umum.
    pub fn default_tools(&self) -> Vec<McpTool> {
        const CORE: &[&str] = &[
            "fs_read_file",
            "fs_write_file",
            "fs_list_dir",
            "fs_move_file",
            "fs_delete_file",
            "fs_search_files",
            "search_find_files",
            "search_grep",
            "search_symbol",
            "search_replace",
            "exec_run_command",
            "exec_run_script",
        ];
        self.tools
            .iter()
            .filter(|t| CORE.contains(&t.name.as_str()))
            .cloned()
            .collect()
    }

    pub fn summary(&self) -> String {
        if self.tools.is_empty() {
            return "Belum ada tool MCP yang dimuat.".to_string();
        }
        self.tools
            .iter()
            .map(|t| format!("- {} [{}]: {}", t.name, group_of(&t.name), concise_desc(&t.description)))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// Katalog ringkas semua tool (nama per kelompok + contoh penggunaan) untuk system prompt.
pub fn catalog_text(tools: &[McpTool]) -> String {
    if tools.is_empty() {
        return String::new();
    }
    let mut out = String::from("Tool MCP yang tersedia (panggil lewat tool call):\n");
    for g in unique_groups(tools) {
        let names: Vec<&str> = tools
            .iter()
            .filter(|t| group_of(&t.name) == g)
            .map(|t| t.name.as_str())
            .collect();
        let label = match g {
            "files" => "file",
            "search" => "cari",
            "shell" => "shell",
            "git" => "git",
            "db" => "database",
            "docker" => "docker",
            "pkg" => "paket",
            "analysis" => "analisis",
            _ => "lain",
        };
        out.push_str(&format!("[{}] {}\n", label, names.join(", ")));
    }
    out.push_str(
        "Contoh penggunaan:\n- lihat isi folder: fs_list_dir {\"path\": \".\"}\n- baca file: fs_read_file {\"path\": \"README.md\", \"start_line\": 1, \"max_lines\": 100}\n- daftar file: search_find_files {\"path\": \".\", \"pattern\": \"*.rs\"}\n- cari teks: search_grep {\"pattern\": \"TODO\", \"path\": \".\"}\n- jalankan perintah: exec_run_command {\"command\": \"ls -la\", \"cwd\": \".\"}\n- status git: git_status {\"repo\": \".\"}\n- query sqlite: db_query {\"connection_str\": \"data.db\", \"sql\": \"SELECT 1\"}\nGunakan tool bila perlu data nyata; jangan bilang tool tidak tersedia jika ada di daftar di atas.",
    );
    out
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

fn group_of(name: &str) -> &'static str {
    if name.starts_with("fs_") || name == "search_find_files" {
        "files"
    } else if name.starts_with("search_") {
        "search"
    } else if name.starts_with("exec_") {
        "shell"
    } else if name.starts_with("git_") {
        "git"
    } else if name.starts_with("db_") {
        "db"
    } else if name.starts_with("docker_") {
        "docker"
    } else if name.starts_with("pkg_") {
        "pkg"
    } else if name.starts_with("analysis_") {
        "analysis"
    } else {
        "other"
    }
}

/// Apakah tool ini "rawan" (menulis, menghapus, menjalankan perintah, dll).
pub fn is_risky_tool(name: &str) -> bool {
    if matches!(
        name,
        "tool_list"
            | "result_read"
            | "fs_read_file"
            | "fs_list_dir"
            | "fs_search_files"
            | "search_find_files"
            | "search_grep"
            | "search_symbol"
            | "git_status"
            | "git_diff"
            | "git_log"
            | "db_list_tables"
            | "db_describe_table"
            | "docker_list_containers"
            | "docker_logs"
            | "pkg_info"
            | "pkg_list"
            | "analysis_complexity"
            | "analysis_lint"
            | "analysis_format"
    ) {
        return false;
    }
    matches!(
        name,
        "fs_write_file"
            | "fs_delete_file"
            | "fs_move_file"
            | "search_replace"
            | "exec_run_command"
            | "exec_run_script"
            | "git_commit"
            | "git_push_pull"
            | "git_clone"
            | "git_branch"
            | "db_query"
            | "docker_run"
            | "docker_exec"
            | "docker_build"
            | "pkg_install"
            | "pkg_uninstall"
    ) || true
}

/// True bila tool perlu persetujuan pengguna pada level izin tertentu.
pub fn approval_required(level: &str, name: &str) -> bool {
    match level {
        "high" => false,
        "low" => true,
        _ => is_risky_tool(name),
    }
}

/// Deskripsi level izin untuk ditampilkan di UI.
pub fn permission_label(level: &str) -> &'static str {
    match level {
        "low" => "low · semua tool perlu izin",
        "high" => "high · akses penuh tanpa izin",
        _ => "medium · tool rawan perlu izin",
    }
}

/// Deskripsi ringkas: kalimat pertama, maksimal 90 karakter.
pub fn concise_desc(desc: &str) -> String {
    let first = desc.split(['.', '\n']).next().unwrap_or("").trim();
    let chars: Vec<char> = first.chars().collect();
    if chars.len() > 90 {
        let s: String = chars.into_iter().take(89).collect();
        format!("{}…", s)
    } else {
        first.to_string()
    }
}

/// Konversi McpTool ke skema function OpenAI.
pub fn to_openai_tool(tool: &McpTool) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": tool.name,
            "description": concise_desc(&tool.description),
            "parameters": tool.input_schema
        }
    })
}

/// Tool lokal berisi daftar nama tool yang tersedia (tanpa skema penuh).
pub fn tool_list_tool() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "tool_list",
            "description": "Daftar nama tool yang tersedia per kelompok, atau detail ringkas satu kelompok.",
            "parameters": {
                "type": "object",
                "properties": {
                    "group": { "type": "string", "description": "Nama kelompok, opsional" }
                }
            }
        }
    })
}

/// True bila pesan pengguna bertanya tentang tool/kemampuan.
pub fn asks_about_tools(message: &str) -> bool {
    let m = message.to_lowercase();
    contains_any(
        &m,
        &["tool", "tools", "alat", "kemampuan", "fitur", "skill", "bisa apa", "daftar tool"],
    )
}

/// Ringkasan singkat kelompok tool (nama saja) atau detail satu kelompok.
pub fn tool_list_text(
    mcp: &Arc<Mutex<Option<McpClient>>>,
    group: Option<&str>,
) -> Result<String, String> {
    let guard = mcp.lock().map_err(|_| "MCP terkunci".to_string())?;
    let client = guard.as_ref().ok_or_else(|| "MCP tidak tersedia".to_string())?;
    if client.tools.is_empty() {
        return Ok("Tidak ada tool MCP yang dimuat.".to_string());
    }

    if let Some(g) = group {
        let g = g.trim().to_lowercase();
        let lines: Vec<String> = client
            .tools
            .iter()
            .filter(|t| group_of(&t.name) == g.as_str())
            .map(|t| format!("- {}: {}", t.name, concise_desc(&t.description)))
            .collect();
        if !lines.is_empty() {
            return Ok(lines.join("\n"));
        }
        // Kelompok tidak dikenal: jatuh ke daftar lengkap di bawah.
    }

    let mut out = Vec::new();
    for g in unique_groups(&client.tools) {
        let names: Vec<&str> = client
            .tools
            .iter()
            .filter(|t| group_of(&t.name) == g)
            .map(|t| t.name.as_str())
            .collect();
        out.push(format!("[{}] {}", g, names.join(", ")));
    }
    Ok(out.join("\n"))
}

fn unique_groups(tools: &[McpTool]) -> Vec<&'static str> {
    let mut seen = Vec::new();
    for t in tools {
        let g = group_of(&t.name);
        if !seen.contains(&g) {
            seen.push(g);
        }
    }
    seen
}

/// Tool lokal untuk membaca hasil tool yang dipotong.
pub fn result_read_tool() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "result_read",
            "description": "Baca bagian dari hasil tool yang dipotong (berdasarkan id).",
            "parameters": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "ID hasil tool" },
                    "offset": { "type": "integer", "description": "Offset karakter", "default": 0 },
                    "limit": { "type": "integer", "description": "Jumlah karakter", "default": 2000 }
                },
                "required": ["id"]
            }
        }
    })
}

/// Eksekusi satu tool call (MCP) dengan whitelist + pemangkasan hasil.
pub fn execute(
    cfg: &Config,
    mcp: &Arc<Mutex<Option<McpClient>>>,
    name: &str,
    arguments: &str,
    allowed: &[String],
) -> Result<String, String> {
    if name == "result_read" {
        return read_result_part(cfg, arguments);
    }
    if name == "tool_list" {
        let args: Value = if arguments.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(arguments).map_err(|_| "Argumen tool_list tidak valid".to_string())?
        };
        let group = args.get("group").and_then(|v| v.as_str());
        return tool_list_text(mcp, group);
    }
    if !allowed.iter().any(|a| a == name) {
        return Err(format!("Tool '{}' tidak diizinkan pada langkah ini", name));
    }
    let mut args: Value = if arguments.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(arguments).map_err(|_| "Argumen tool bukan JSON valid".to_string())?
    };
    absolutize_paths(&mut args, cfg);

    let mut guard = mcp.lock().map_err(|_| "MCP terkunci".to_string())?;
    let client = guard.as_mut().ok_or_else(|| "MCP tidak tersedia".to_string())?;
    let raw = client.call_tool(name, args)?;
    Ok(trim_result(cfg, &raw))
}

/// Ubah path relatif pada argumen tool menjadi absolut terhadap cwd,
/// agar hasil tidak bergantung pada direktori kerja proses MCP.
fn absolutize_paths(args: &mut Value, cfg: &Config) {
    let Some(obj) = args.as_object_mut() else {
        return;
    };
    let cwd = if cfg.workspace.is_empty() {
        std::env::current_dir().unwrap_or_default()
    } else {
        std::path::PathBuf::from(&cfg.workspace)
    };
    for key in ["path", "dir", "from", "to", "cwd"] {
        let Some(v) = obj.get(key).and_then(|v| v.as_str()).map(|s| s.to_string()) else {
            continue;
        };
        if v.is_empty() || v.starts_with('~') || std::path::Path::new(&v).is_absolute() {
            continue;
        }
        let joined = cwd.join(&v);
        obj.insert(key.to_string(), json!(normalize_lexical(&joined)));
    }
}

fn normalize_lexical(path: &std::path::Path) -> String {
    use std::path::Component;
    let mut out = std::path::PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out.display().to_string()
}

/// Potong hasil tool jika melebihi batas; simpan versi lengkap ke file lokal.
pub fn trim_result(cfg: &Config, text: &str) -> String {
    let limit = cfg.tool_result_limit();
    let char_count = text.chars().count();
    if char_count <= limit {
        return text.to_string();
    }

    let dir = PathBuf::from(&cfg.paths.tool_results_dir);
    if std::fs::create_dir_all(&dir).is_err() {
        let head: String = text.chars().take(limit).collect();
        return format!("{}\n[... dipotong {} karakter]", head, char_count - limit);
    }

    let id = format!("r{}", now_millis());
    let path = dir.join(format!("{}.txt", id));
    if std::fs::write(&path, text).is_err() {
        let head: String = text.chars().take(limit).collect();
        return format!("{}\n[... dipotong {} karakter]", head, char_count - limit);
    }

    let head: String = text.chars().take(400).collect();
    format!(
        "[HASIL DIPOTONG] id={} ukuran={} karakter file={}\nRingkasan awal:\n{}\n\nGunakan result_read(id=\"{}\", offset=0, limit=2000) untuk membaca bagian lain.",
        id, char_count, path.display(), head, id
    )
}

fn read_result_part(cfg: &Config, arguments: &str) -> Result<String, String> {
    let args: Value = serde_json::from_str(arguments)
        .map_err(|_| "Argumen result_read tidak valid".to_string())?;
    let id = args
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or("Parameter id wajib diisi")?;
    // Cegah path traversal.
    if id.contains('/') || id.contains('\\') || id.contains("..") {
        return Err("ID tidak valid".to_string());
    }
    let offset = args.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(2000) as usize;
    let limit = limit.min(4000);

    let path = PathBuf::from(&cfg.paths.tool_results_dir).join(format!("{}.txt", id));
    let content = std::fs::read_to_string(&path)
        .map_err(|_| format!("Hasil tool dengan id '{}' tidak ditemukan", id))?;
    let total = content.chars().count();
    let slice: String = content.chars().skip(offset).take(limit).collect();
    let end = offset + slice.chars().count();
    Ok(format!(
        "[{}/{} karakter]\n{}",
        end.min(total),
        total,
        slice
    ))
}

/// Estimasi token dari daftar skema tool.
pub fn estimate_tool_tokens(tools: &[Value]) -> u64 {
    tools
        .iter()
        .map(|t| estimate_tokens(&t.to_string()) as u64)
        .sum()
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
