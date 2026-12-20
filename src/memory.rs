use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

use crate::config::estimate_tokens;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: String,
    /// Data URL gambar (mis. `data:image/png;base64,...`) untuk pesan multimodal.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}

impl ChatMessage {
    pub fn user(content: impl Into<String>) -> Self {
        Self { role: "user".into(), content: content.into(), images: Vec::new() }
    }
    pub fn user_with_images(content: impl Into<String>, images: Vec<String>) -> Self {
        Self { role: "user".into(), content: content.into(), images }
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        Self { role: "assistant".into(), content: content.into(), images: Vec::new() }
    }
    pub fn info(content: impl Into<String>) -> Self {
        Self { role: "info".into(), content: content.into(), images: Vec::new() }
    }
}

/// Estimasi token untuk satu gambar (kasar, setara gambar resolusi sedang).
pub const IMAGE_TOKEN_ESTIMATE: u32 = 1000;

/// Riwayat percakapan + rolling summary.
/// Pesan ber-role "info" hanya untuk tampilan dan tidak dikirim ke model.
pub struct Memory {
    items: VecDeque<ChatMessage>,
    max_history: usize,
    summary: Option<String>,
}

impl Memory {
    pub fn new(max_history: usize) -> Self {
        Self {
            items: VecDeque::new(),
            max_history: max_history.max(4),
            summary: None,
        }
    }

    pub fn set_max_history(&mut self, n: usize) {
        self.max_history = n.max(4);
    }

    fn push(&mut self, msg: ChatMessage) {
        self.items.push_back(msg);
        // Batas keras pengaman agar konteks tidak tumbuh tanpa kendali.
        let non_info = self.items.iter().filter(|m| m.role != "info").count();
        let cap = self.max_history * 4;
        if non_info > cap {
            if let Some(pos) = self.items.iter().position(|m| m.role != "info") {
                self.items.remove(pos);
            }
        }
    }

    pub fn add_user(&mut self, content: impl Into<String>) {
        self.push(ChatMessage::user(content));
    }

    pub fn add_user_with_images(&mut self, content: impl Into<String>, images: Vec<String>) {
        self.push(ChatMessage::user_with_images(content, images));
    }

    pub fn add_assistant(&mut self, content: impl Into<String>) {
        self.push(ChatMessage::assistant(content));
    }

    pub fn add_info(&mut self, content: impl Into<String>) {
        self.push(ChatMessage::info(content));
    }

    /// Ganti isi kartu tool berdasarkan id (baris pertama "@toolcard <id>").
    pub fn update_tool_card(&mut self, id: &str, content: String) {
        let prefix = format!("@toolcard {}\n", id);
        if let Some(msg) = self
            .items
            .iter_mut()
            .rev()
            .find(|m| m.role == "info" && m.content.starts_with(&prefix))
        {
            msg.content = content;
        }
    }

    /// Semua pesan untuk tampilan (termasuk info).
    pub fn display(&self) -> Vec<ChatMessage> {
        self.items.iter().cloned().collect()
    }

    /// Pesan yang dikirim ke model: summary lalu riwayat non-info.
    pub fn llm_messages(&self) -> Vec<ChatMessage> {
        let mut out = Vec::new();
        if let Some(s) = &self.summary {
            out.push(ChatMessage {
                role: "system".into(),
                content: format!("Ringkasan percakapan sebelumnya:\n{}", s),
                images: Vec::new(),
            });
        }
        out.extend(self.items.iter().filter(|m| m.role != "info").cloned());
        out
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.summary = None;
    }

    pub fn estimated_tokens(&self) -> u32 {
        self.llm_messages()
            .iter()
            .map(|m| {
                estimate_tokens(&m.content) + m.images.len() as u32 * IMAGE_TOKEN_ESTIMATE
            })
            .sum()
    }

    pub fn needs_compaction(&self, limit_tokens: u32) -> bool {
        self.estimated_tokens() > limit_tokens
    }

    pub fn non_info_count(&self) -> usize {
        self.items.iter().filter(|m| m.role != "info").count()
    }

    /// Pisahkan pesan lama (untuk diringkas) dan pesan terbaru (dipertahankan).
    pub fn split_for_compaction(&self, keep_recent: usize) -> (Vec<ChatMessage>, Vec<ChatMessage>) {
        let msgs: Vec<ChatMessage> = self
            .items
            .iter()
            .filter(|m| m.role != "info")
            .cloned()
            .collect();
        let keep = keep_recent.max(2);
        if msgs.len() <= keep {
            return (Vec::new(), msgs);
        }
        let split = msgs.len() - keep;
        (msgs[..split].to_vec(), msgs[split..].to_vec())
    }

    pub fn apply_compaction(&mut self, summary: String, keep: Vec<ChatMessage>) {
        let merged = match self.summary.take() {
            Some(old) if !old.is_empty() => format!("{}\n{}", old, summary),
            _ => summary,
        };
        self.summary = Some(merged);
        self.items = keep.into_iter().collect();
    }

    pub fn load(&mut self, msgs: Vec<ChatMessage>) {
        self.items = msgs.into();
        self.summary = None;
    }

    pub fn summary(&self) -> Option<&str> {
        self.summary.as_deref()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.display()).unwrap_or_else(|_| "[]".to_string())
    }

    pub fn from_json(json: &str) -> Result<Vec<ChatMessage>, String> {
        serde_json::from_str(json).map_err(|e| format!("Sesi tidak valid: {}", e))
    }
}
