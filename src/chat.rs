use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::collections::HashSet;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub cached_tokens: u64,
}

#[derive(Debug, Clone)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Default)]
pub struct StreamResult {
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
}

pub struct ChatClient {
    client: Client,
    base_url: String,
    api_key: String,
}

/// Sembunyikan tag `<tool_call>...</tool_call>` dari output streaming.
/// Bila model mengirim tool call sebagai teks (bukan field tool_calls), isi tag
/// tetap ditangkap utuh di `result.content` mentah lalu diparsing di akhir.
struct TagFilter {
    pending: String,
    in_tag: bool,
}

impl TagFilter {
    fn new() -> Self {
        Self {
            pending: String::new(),
            in_tag: false,
        }
    }

    fn feed(&mut self, s: &str, emit: &mut impl FnMut(&str)) {
        const OPEN: &str = "<tool_call>";
        const CLOSE: &str = "</tool_call>";
        self.pending.push_str(s);
        loop {
            if self.in_tag {
                if let Some(pos) = self.pending.find(CLOSE) {
                    self.pending.drain(..pos + CLOSE.len());
                    self.in_tag = false;
                    continue;
                }
                let keep = suffix_prefix_len(&self.pending, CLOSE);
                let drain_to = self.pending.len().saturating_sub(keep);
                if drain_to > 0 {
                    self.pending.drain(..drain_to);
                }
                break;
            }
            if let Some(pos) = self.pending.find(OPEN) {
                let before = self.pending[..pos].to_string();
                if !before.is_empty() {
                    emit(&before);
                }
                self.pending.drain(..pos + OPEN.len());
                self.in_tag = true;
                continue;
            }
            let keep = suffix_prefix_len(&self.pending, OPEN);
            let emit_len = self.pending.len().saturating_sub(keep);
            if emit_len > 0 {
                let out = self.pending[..emit_len].to_string();
                emit(&out);
                self.pending.drain(..emit_len);
            }
            break;
        }
    }

    fn finish(&mut self, emit: &mut impl FnMut(&str)) {
        if !self.in_tag && !self.pending.is_empty() {
            let out = std::mem::take(&mut self.pending);
            emit(&out);
        }
        self.pending.clear();
    }
}

fn suffix_prefix_len(s: &str, marker: &str) -> usize {
    let max = marker.len().min(s.len());
    for k in (1..=max).rev() {
        if marker.is_char_boundary(k) && s.ends_with(&marker[..k]) {
            return k;
        }
    }
    0
}

/// Ambil semua `<tool_call>...</tool_call>` dari teks jawaban model,
/// kembalikan teks bersih (tanpa tag) + daftar tool call.
fn extract_inline_tool_calls(raw: &str) -> (String, Vec<ToolCall>) {
    const OPEN: &str = "<tool_call>";
    const CLOSE: &str = "</tool_call>";
    let mut out = String::new();
    let mut calls: Vec<ToolCall> = Vec::new();
    let mut rest = raw;
    let mut idx = 0usize;
    let mut had_tag = false;

    while let Some(start) = rest.find(OPEN) {
        had_tag = true;
        out.push_str(&rest[..start]);
        let after = &rest[start + OPEN.len()..];
        if let Some(end) = after.find(CLOSE) {
            let inner = after[..end].trim();
            if let Some((name, args)) = parse_inline_call(inner) {
                calls.push(ToolCall {
                    id: format!("call_inline_{}_{}", now_millis(), idx),
                    name,
                    arguments: args,
                });
                idx += 1;
            } else if !inner.is_empty() {
                out.push_str(inner);
            }
            rest = &after[end + CLOSE.len()..];
        } else {
            // Tag pembuka tanpa penutup (mis. model mengirim penanda `<tool_call>`
            // terpisah dari native tool_calls): buang tag, sisakan teksnya.
            rest = after;
            break;
        }
    }
    out.push_str(rest);

    // Buang tag penutup yatim yang tersisa.
    while let Some(pos) = out.find(CLOSE) {
        had_tag = true;
        out.replace_range(pos..pos + CLOSE.len(), "");
    }

    // Dukung juga model yang mengirim JSON tool call polos tanpa tag.
    if calls.is_empty() {
        let trimmed = out.trim();
        if trimmed.starts_with('{') && trimmed.ends_with('}') {
            if let Some((name, args)) = parse_inline_call(trimmed) {
                calls.push(ToolCall {
                    id: format!("call_inline_{}", now_millis()),
                    name,
                    arguments: args,
                });
                out.clear();
            }
        }
    }

    if calls.is_empty() {
        if had_tag {
            return (out.trim().to_string(), calls);
        }
        return (raw.to_string(), calls);
    }
    let cleaned = out.trim().to_string();
    (cleaned, calls)
}

fn parse_inline_call(inner: &str) -> Option<(String, String)> {
    let inner = inner.trim();
    if inner.starts_with('{') {
        let v: Value = serde_json::from_str(inner).ok()?;
        // Format {"name": "...", "arguments": {...}}
        if let Some(name) = v.get("name").and_then(|n| n.as_str()) {
            let args = v
                .get("arguments")
                .or_else(|| v.get("parameters"))
                .map(|a| match a {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_else(|| "{}".to_string());
            return Some((name.to_string(), args));
        }
        // Format {"fs_list_dir": {"path": "."}}
        if let Some(obj) = v.as_object() {
            if obj.len() == 1 {
                let (name, args) = obj.iter().next()?;
                return Some((
                    name.clone(),
                    match args {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    },
                ));
            }
        }
        return None;
    }
    // Format fs_list_dir{"path": "."}
    let brace = inner.find('{')?;
    let name = inner[..brace].trim();
    if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    let args = inner[brace..].trim();
    let normalized = if serde_json::from_str::<Value>(args).is_ok() {
        args.to_string()
    } else {
        // Ambil sampai kurung kurawal terakhir yang valid.
        let last = args.rfind('}')?;
        let candidate = &args[..=last];
        serde_json::from_str::<Value>(candidate).ok()?;
        candidate.to_string()
    };
    Some((name.to_string(), normalized))
}

/// Ambil tool call polos dari teks, mis. `exec_run_command {"command": "pwd &amp;&amp; ls"}`.
/// Hanya nama tool yang dikenal (ada di daftar tools request) yang dianggap panggilan.
fn extract_bare_tool_calls(raw: &str, known: &HashSet<String>) -> (String, Vec<ToolCall>) {
    if known.is_empty() {
        return (raw.to_string(), Vec::new());
    }
    let mut names: Vec<&String> = known.iter().collect();
    names.sort_by(|a, b| b.len().cmp(&a.len()));
    let mut out = String::new();
    let mut calls = Vec::new();
    let mut i = 0usize;
    let bytes = raw.as_bytes();
    while i < raw.len() {
        let mut matched: Option<(usize, &str)> = None;
        for name in &names {
            if !raw[i..].starts_with(name.as_str()) {
                continue;
            }
            let before_ok = i == 0
                || !matches!(bytes[i - 1], b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'-');
            if !before_ok {
                continue;
            }
            let mut j = i + name.len();
            while j < raw.len() && raw[j..].chars().next().map(|c| c.is_whitespace()).unwrap_or(false) {
                j += raw[j..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
            }
            if j < raw.len() && bytes[j] == b'{' {
                matched = Some((j, name.as_str()));
                break;
            }
        }
        let Some((brace_start, name)) = matched else {
            let ch = raw[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
            continue;
        };
        // Cari kurung kurawal penutup yang seimbang (abaikan string JSON).
        let mut depth = 0i32;
        let mut in_str = false;
        let mut escape = false;
        let mut end = None;
        let mut k = brace_start;
        while k < raw.len() {
            let c = bytes[k];
            if in_str {
                if escape {
                    escape = false;
                } else if c == b'\\' {
                    escape = true;
                } else if c == b'"' {
                    in_str = false;
                }
            } else {
                match c {
                    b'"' => in_str = true,
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(k);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            k += 1;
        }
        let Some(end) = end else {
            out.push_str(name);
            i += name.len();
            continue;
        };
        let args = &raw[brace_start..=end];
        if serde_json::from_str::<Value>(args).is_ok() {
            calls.push(ToolCall {
                id: format!("call_bare_{}_{}", now_millis(), calls.len()),
                name: name.to_string(),
                arguments: args.to_string(),
            });
            i = end + 1;
        } else {
            out.push_str(name);
            i += name.len();
        }
    }
    if calls.is_empty() {
        return (raw.to_string(), Vec::new());
    }
    let cleaned = out.trim().to_string();
    (cleaned, calls)
}

impl ChatClient {
    pub fn new(base_url: &str, api_key: &str) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(180))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
        }
    }

    fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.base_url)
    }

    fn build_body(
        &self,
        model: &str,
        messages: &[Value],
        tools: &[Value],
        max_tokens: u32,
        stream: bool,
        stream_usage: bool,
    ) -> Value {
        let mut body = json!({
            "model": model,
            "messages": messages,
            "max_tokens": max_tokens,
            "stream": stream
        });
        if !tools.is_empty() {
            body["tools"] = json!(tools);
            body["tool_choice"] = json!("auto");
        }
        if stream && stream_usage {
            body["stream_options"] = json!({ "include_usage": true });
        }
        body
    }

    /// Kirim request streaming SSE; memanggil `on_chunk` untuk tiap potongan teks.
    pub fn stream(
        &self,
        model: &str,
        messages: &[Value],
        tools: &[Value],
        all_tool_names: &[String],
        max_tokens: u32,
        stream_usage: bool,
        mut on_chunk: impl FnMut(&str),
        mut on_reasoning: impl FnMut(&str),
    ) -> Result<StreamResult, String> {
        let body = self.build_body(model, messages, tools, max_tokens, true, stream_usage);
        let resp = self
            .client
            .post(self.endpoint())
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .map_err(map_reqwest_error)?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().unwrap_or_default();
            return Err(map_http_error(status.as_u16(), &text));
        }

        let mut result = StreamResult::default();
        let mut partial_tools: Vec<PartialToolCall> = Vec::new();
        let mut raw_content = String::new();
        let mut filter = TagFilter::new();

        let mut reader = BufReader::new(resp);
        let mut line = String::new();
        loop {
            line.clear();
            let n = reader
                .read_line(&mut line)
                .map_err(|e| format!("Gagal membaca stream: {}", e))?;
            if n == 0 {
                break;
            }
            let trimmed = line.trim();
            let data = match trimmed.strip_prefix("data:") {
                Some(d) => d.trim_start(),
                None => continue,
            };
            if data == "[DONE]" {
                break;
            }
            let value: Value = match serde_json::from_str(data) {
                Ok(v) => v,
                Err(_) => continue,
            };

            if let Some(usage) = value.get("usage") {
                if !usage.is_null() {
                    result.usage = parse_usage(usage);
                }
            }

            let choices = match value.get("choices").and_then(|c| c.as_array()) {
                Some(c) => c,
                None => continue,
            };
            let choice = match choices.first() {
                Some(c) => c,
                None => continue,
            };
            let delta = match choice.get("delta") {
                Some(d) => d,
                None => continue,
            };

            // Reasoning/thinking delta dari model reasoning (DeepSeek, dll).
            let mut got_reasoning = false;
            for key in ["reasoning_content", "reasoning", "thinking"] {
                if let Some(r) = delta.get(key).and_then(|c| c.as_str()) {
                    got_reasoning = true;
                    if !r.is_empty() {
                        result.reasoning.push_str(r);
                        on_reasoning(r);
                    }
                    break;
                }
            }
            let _ = got_reasoning;

            if let Some(content) = delta.get("content").and_then(|c| c.as_str()) {
                if !content.is_empty() {
                    raw_content.push_str(content);
                    filter.feed(content, &mut on_chunk);
                }
            }

            if let Some(tool_deltas) = delta.get("tool_calls").and_then(|t| t.as_array()) {
                for td in tool_deltas {
                    let index = td.get("index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                    while partial_tools.len() <= index {
                        partial_tools.push(PartialToolCall::default());
                    }
                    let slot = &mut partial_tools[index];
                    if let Some(id) = td.get("id").and_then(|v| v.as_str()) {
                        if !id.is_empty() {
                            slot.id = id.to_string();
                        }
                    }
                    if let Some(function) = td.get("function") {
                        if let Some(name) = function.get("name").and_then(|v| v.as_str()) {
                            if !name.is_empty() {
                                slot.name.push_str(name);
                            }
                        }
                        if let Some(args) = function.get("arguments").and_then(|v| v.as_str()) {
                            slot.arguments.push_str(args);
                        }
                    }
                }
            }
        }

        filter.finish(&mut on_chunk);
        let (mut cleaned, mut inline_calls) = extract_inline_tool_calls(&raw_content);
        let mut known: HashSet<String> = tools
            .iter()
            .filter_map(|t| {
                t.get("function")
                    .and_then(|f| f.get("name"))
                    .and_then(|n| n.as_str())
                    .or_else(|| t.get("name").and_then(|n| n.as_str()))
                    .map(|s| s.to_string())
            })
            .collect();
        known.extend(all_tool_names.iter().cloned());
        if inline_calls.is_empty() && !known.is_empty() {
            let (c2, bare_calls) = extract_bare_tool_calls(&cleaned, &known);
            if !bare_calls.is_empty() {
                cleaned = c2;
                inline_calls = bare_calls;
            }
        }
        result.content = cleaned;

        result.tool_calls = partial_tools
            .into_iter()
            .filter(|t| !t.name.is_empty())
            .map(|t| ToolCall {
                id: if t.id.is_empty() {
                    format!("call_{}", now_millis())
                } else {
                    t.id
                },
                name: t.name,
                arguments: t.arguments,
            })
            .collect();
        result.tool_calls.extend(inline_calls);

        Ok(result)
    }

    /// Panggilan non-streaming untuk tugas sederhana (ringkasan, klasifikasi).
    pub fn complete_once(
        &self,
        model: &str,
        messages: &[Value],
        max_tokens: u32,
    ) -> Result<(String, Usage), String> {
        let body = self.build_body(model, messages, &[], max_tokens, false, false);
        let resp = self
            .client
            .post(self.endpoint())
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .map_err(map_reqwest_error)?;

        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().unwrap_or_default();
            return Err(map_http_error(status.as_u16(), &text));
        }

        let value: Value = resp
            .json()
            .map_err(|e| format!("Respons server tidak valid: {}", e))?;

        let content = value
            .get("choices")
            .and_then(|c| c.as_array())
            .and_then(|c| c.first())
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_string();

        let usage = value
            .get("usage")
            .map(parse_usage)
            .unwrap_or_default();

        Ok((content, usage))
    }
}

#[derive(Default)]
struct PartialToolCall {
    id: String,
    name: String,
    arguments: String,
}

fn parse_usage(usage: &Value) -> Usage {
    let prompt_tokens = usage
        .get("prompt_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let completion_tokens = usage
        .get("completion_tokens")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    let cached_tokens = usage
        .get("prompt_tokens_details")
        .and_then(|d| d.get("cached_tokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    Usage { prompt_tokens, completion_tokens, cached_tokens }
}

fn map_reqwest_error(e: reqwest::Error) -> String {
    if e.is_timeout() {
        "Waktu habis menunggu server LLM.".to_string()
    } else if e.is_connect() {
        "Gagal terhubung ke server LLM. Periksa options.baseURL provider di config.".to_string()
    } else {
        format!("Kesalahan jaringan: {}", e)
    }
}

fn map_http_error(status: u16, body: &str) -> String {
    let snippet: String = body.chars().take(200).collect();
    match status {
        401 | 403 => "API key ditolak server (401/403). Periksa options.apiKey provider di config.".to_string(),
        404 => "Endpoint tidak ditemukan (404). Periksa options.baseURL provider di config.".to_string(),
        429 => "Rate limit tercapai (429). Tunggu sebentar lalu coba lagi.".to_string(),
        500..=599 => format!("Server LLM error ({}). Coba lagi nanti. {}", status, snippet),
        _ => format!("HTTP {}: {}", status, snippet),
    }
}

fn now_millis() -> u128 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
