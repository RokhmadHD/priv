use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpConfig {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PathsConfig {
    pub data_dir: String,
    pub log_dir: String,
    pub tool_results_dir: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProviderOptions {
    #[serde(rename = "baseURL", alias = "base_url")]
    pub base_url: String,
    #[serde(rename = "apiKey", alias = "api_key", default)]
    pub api_key: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProviderModel {
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub options: ProviderOptions,
    #[serde(default)]
    pub models: HashMap<String, ProviderModel>,
}

#[derive(Debug, Clone)]
pub struct ResolvedModel {
    pub provider: String,
    pub model_id: String,
    pub base_url: String,
    pub api_key: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub providers: HashMap<String, ProviderConfig>,
    pub main_model: String,
    pub cheap_model: String,

    pub max_tokens: u32,
    pub summary_max_tokens: u32,
    pub context_window: u32,
    pub max_history: usize,
    pub budget_warning: f32,
    pub compact_threshold: f32,

    pub max_steps: usize,
    pub max_retry: usize,
    pub tool_result_max_chars: usize,
    pub memory_top_k: usize,
    pub stream_usage: bool,
    pub mode: String,
    #[serde(default = "default_permissions")]
    pub permissions: String,
    /// Direktori kerja sesi; disisipkan ke system prompt dan jadi basis path relatif.
    #[serde(default)]
    pub workspace: String,
    /// Direktori kumpulan skill (berisi SKILL.md). Default ~/Skills.
    #[serde(default = "default_skills_dir")]
    pub skills_dir: String,

    pub mcp: McpConfig,
    pub paths: PathsConfig,
}

fn default_skills_dir() -> String {
    "~/Skills".to_string()
}

impl Default for Config {
    fn default() -> Self {
        let data = "~/.config/priv".to_string();
        Self {
            providers: HashMap::new(),
            main_model: "ollama/model-id".to_string(),
            cheap_model: "ollama/model-id".to_string(),
            max_tokens: 2048,
            summary_max_tokens: 512,
            context_window: 8192,
            max_history: 20,
            budget_warning: 0.8,
            compact_threshold: 0.7,
            max_steps: 24,
            max_retry: 2,
            tool_result_max_chars: 2000,
            memory_top_k: 4,
            stream_usage: true,
            mode: "balanced".to_string(),
            permissions: "medium".to_string(),
            workspace: String::new(),
            skills_dir: default_skills_dir(),
            mcp: McpConfig {
                command: "/home/tensanq/Desktop/projects/private-mcp/target/release/private-mcp"
                    .to_string(),
                args: vec![],
            },
            paths: PathsConfig {
                data_dir: data.clone(),
                log_dir: "~/.config/priv/logs".to_string(),
                tool_results_dir: "~/.config/priv/tool_results".to_string(),
            },
        }
    }
}

impl Config {
    pub fn load(path: &str) -> Result<Self, String> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| format!("Gagal membaca config {}: {}", path, e))?;
        let mut cfg: Self = serde_json::from_str(&content)
            .map_err(|e| format!("Config JSON tidak valid: {}", e))?;
        cfg.normalize();
        Ok(cfg)
    }

    pub fn save(&self, path: &str) -> Result<(), String> {
        let content = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Gagal serialisasi config: {}", e))?;
        std::fs::write(path, content).map_err(|e| format!("Gagal menulis config: {}", e))
    }

    pub fn normalize(&mut self) {
        self.skills_dir = expand_tilde(self.skills_dir.trim());
        if self.skills_dir.trim().is_empty() {
            self.skills_dir = "~/Skills".to_string();
        }
        self.paths.data_dir = expand_tilde(&self.paths.data_dir);
        self.paths.log_dir = expand_tilde(&self.paths.log_dir);
        self.paths.tool_results_dir = expand_tilde(&self.paths.tool_results_dir);
        self.mcp.command = expand_tilde(&self.mcp.command);
        if self.max_steps == 0 {
            self.max_steps = 1;
        }
        if self.max_history < 4 {
            self.max_history = 4;
        }
        if self.context_window == 0 {
            self.context_window = 4096;
        }
        self.budget_warning = self.budget_warning.clamp(0.1, 1.0);
        self.compact_threshold = self.compact_threshold.clamp(0.1, 0.95);
        if self.mode != "saving" && self.mode != "balanced" && self.mode != "extended" {
            self.mode = "balanced".to_string();
        }
        self.permissions = normalize_permission(&self.permissions).to_string();
        let ws = self.workspace.trim().to_string();
        self.workspace = if ws.is_empty() {
            std::env::current_dir()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|_| ".".to_string())
        } else {
            let expanded = expand_tilde(&ws);
            let path = std::path::Path::new(&expanded);
            if path.is_absolute() {
                expanded
            } else {
                std::env::current_dir()
                    .map(|p| p.join(&expanded).display().to_string())
                    .unwrap_or(expanded)
            }
        };
        self.main_model = self.main_model.trim().to_string();
        self.cheap_model = self.cheap_model.trim().to_string();
        for p in self.providers.values_mut() {
            p.options.base_url = p.options.base_url.trim().trim_end_matches('/').to_string();
            p.options.api_key = p.options.api_key.trim().to_string();
        }
    }

    /// Pecah "provider/model-id" lalu ambil baseURL + apiKey provider terkait.
    pub fn resolve_model(&self, model: &str) -> Result<ResolvedModel, String> {
        let model = model.trim();
        let (provider_id, model_id) = match model.split_once('/') {
            Some((p, m)) if !p.is_empty() && !m.is_empty() => (p, m),
            _ => {
                return Err(format!(
                    "Format model '{}' harus provider/model-id (contoh: ollama/model-id).",
                    model
                ));
            }
        };
        let provider = self.providers.get(provider_id).ok_or_else(|| {
            let mut names: Vec<&str> = self.providers.keys().map(|s| s.as_str()).collect();
            names.sort();
            format!(
                "Provider '{}' tidak ditemukan di config.providers (tersedia: {}).",
                provider_id,
                if names.is_empty() { "kosong".to_string() } else { names.join(", ") }
            )
        })?;
        if provider.options.base_url.is_empty() {
            return Err(format!(
                "Provider '{}' belum punya options.baseURL.",
                provider_id
            ));
        }
        let display_name = provider
            .models
            .get(model_id)
            .map(|m| m.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| model_id.to_string());
        Ok(ResolvedModel {
            provider: provider_id.to_string(),
            model_id: model_id.to_string(),
            base_url: provider.options.base_url.clone(),
            api_key: provider.options.api_key.clone(),
            display_name,
        })
    }

    /// Daftar ringkas provider dan model untuk tampilan /model.
    pub fn providers_summary(&self) -> String {
        if self.providers.is_empty() {
            return "(belum ada provider)".to_string();
        }
        let mut keys: Vec<&String> = self.providers.keys().collect();
        keys.sort();
        let mut out = Vec::new();
        for key in keys {
            let p = &self.providers[key];
            let label = if p.name.is_empty() { key.as_str() } else { p.name.as_str() };
            let mut models: Vec<&String> = p.models.keys().collect();
            models.sort();
            let models_str = if models.is_empty() {
                "-".to_string()
            } else {
                models.iter().map(|m| m.as_str()).collect::<Vec<_>>().join(", ")
            };
            out.push(format!("- {}/<model> [{}] baseURL={} model: {}", key, label, p.options.base_url, models_str));
        }
        out.join("\n")
    }

    pub fn data_dir(&self) -> PathBuf {
        PathBuf::from(&self.paths.data_dir)
    }

    pub fn db_path(&self) -> PathBuf {
        self.data_dir().join("memory.db")
    }

    pub fn is_saving(&self) -> bool {
        self.mode == "saving"
    }

    /// Batas token konteks efektif setelah mode hemat diterapkan.
    pub fn effective_context(&self) -> u32 {
        if self.is_saving() {
            (self.context_window as f32 * 0.6) as u32
        } else {
            self.context_window
        }
    }

    /// max_tokens output per panggilan, dipersempit pada mode hemat.
    pub fn effective_max_tokens(&self) -> u32 {
        match self.mode.as_str() {
            "saving" => (self.max_tokens as f32 * 0.5).max(128.0) as u32,
            "extended" => (self.max_tokens as f32 * 1.5) as u32,
            _ => self.max_tokens,
        }
    }

    /// Ambang token untuk memicu kompaksi otomatis.
    pub fn compaction_limit(&self) -> u32 {
        (self.effective_context() as f32 * self.compact_threshold) as u32
    }

    pub fn tool_result_limit(&self) -> usize {
        if self.is_saving() {
            (self.tool_result_max_chars as f32 * 0.6) as usize
        } else {
            self.tool_result_max_chars
        }
    }

    pub fn history_limit(&self) -> usize {
        if self.is_saving() {
            (self.max_history as f32 * 0.6).max(4.0) as usize
        } else {
            self.max_history
        }
    }

    pub fn is_budget_warning(&self, tokens: u32) -> bool {
        tokens as f32 >= self.effective_context() as f32 * self.budget_warning
    }
}

pub fn default_permissions() -> String {
    "medium".to_string()
}

pub fn normalize_permission(value: &str) -> &'static str {
    match value.trim().to_lowercase().as_str() {
        "low" | "rendah" | "strict" | "ketat" => "low",
        "high" | "tinggi" | "full" | "penuh" | "bebas" => "high",
        _ => "medium",
    }
}

pub fn expand_tilde(path: &str) -> String {
    if path == "~" {
        return dirs::home_dir()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| path.to_string());
    }
    if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest).to_string_lossy().to_string();
        }
    }
    path.to_string()
}

/// Estimasi token kasar: ~4 karakter per token.
pub fn estimate_tokens(text: &str) -> u32 {
    (text.chars().count() as f32 / 4.0).ceil() as u32
}

pub fn ensure_dirs(cfg: &Config) -> Result<(), String> {
    for p in [
        cfg.data_dir(),
        PathBuf::from(&cfg.paths.log_dir),
        PathBuf::from(&cfg.paths.tool_results_dir),
    ] {
        std::fs::create_dir_all(&p).map_err(|e| format!("Gagal membuat folder {}: {}", p.display(), e))?;
    }
    Ok(())
}

pub fn config_path_from_env() -> String {
    if let Ok(p) = std::env::var("PRIV_CONFIG") {
        return p;
    }
    let default = dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("~/.config"))
        .join("priv")
        .join("config.json");
    default.to_string_lossy().to_string()
}

pub fn _unused(_: &Path) {}
