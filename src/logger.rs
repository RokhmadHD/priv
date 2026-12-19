use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct TokenBreakdown {
    pub system_tokens: u32,
    pub tool_tokens: u32,
    pub history_tokens: u32,
    pub tool_result_tokens: u32,
    pub output_tokens: u32,
    pub total_tokens: u32,
    pub cache_hit: bool,
}

/// Catat rincian token per komponen ke file log.
pub struct TokenLogger {
    log_path: PathBuf,
}

impl TokenLogger {
    pub fn new(log_dir: PathBuf) -> Self {
        std::fs::create_dir_all(&log_dir).ok();
        Self {
            log_path: log_dir.join("token_usage.log"),
        }
    }

    pub fn log_breakdown(&self, b: &TokenBreakdown, model: &str) -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)?;
        let cache_mark = if b.cache_hit { " [CACHE]" } else { "" };
        writeln!(
            file,
            "[{}] model={}{} system={} tool={} history={} tool_result={} output={} total={}",
            now(),
            model,
            cache_mark,
            b.system_tokens,
            b.tool_tokens,
            b.history_tokens,
            b.tool_result_tokens,
            b.output_tokens,
            b.total_tokens
        )
    }

    /// Ambil n baris terakhir dari log.
    pub fn read_tail(&self, n: usize) -> std::io::Result<String> {
        let content = std::fs::read_to_string(&self.log_path)?;
        let lines: Vec<&str> = content.lines().collect();
        let start = lines.len().saturating_sub(n);
        Ok(lines[start..].join("\n"))
    }
}

fn now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{}", secs)
}
