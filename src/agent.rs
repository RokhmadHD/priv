use crate::chat::{ChatClient, StreamResult, Usage};
use crate::config::{estimate_tokens, Config};
use crate::mcp::{McpClient, McpTool};
use crate::memory::{ChatMessage, IMAGE_TOKEN_ESTIMATE};
use crate::tools;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

/// System prompt stabil; jangan pernah menyisipkan data dinamis di sini agar cache prompt tetap hit.
pub const SYSTEM_PROMPT: &str = "Kamu adalah Priv, asisten AI yang ringkas dan akurat. \
Aturan: (1) Jawab langsung dalam bahasa Indonesia, maksimal 3-5 kalimat kecuali diminta detail. \
(2) Jangan mengulang pertanyaan atau basa-basi. \
(3) Jika perlu tool, panggil tool yang relevan dan LANJUTKAN sampai tugas benar-benar selesai dan terverifikasi; jangan berhenti di tengah tugas dengan teks seperti 'Now running...' atau 'Selanjutnya jalankan...'. \
(3b) Jangan hanya menjelaskan perintah terminal atau langkah manual; JALANKAN langsung lewat tool. Untuk dev server yang berjalan lama, jalankan di background (mis. 'nohup npm run dev -- --port 5173 > /tmp/vite.log 2>&1 &'), lalu verifikasi dengan curl/cek proses dalam tool berikutnya. \
(4) Jika tool gagal, baca pesan error singkat dan jangan mengulang pemanggilan yang sama persis. \
(5) Jika pengguna bertanya tool atau kemampuan apa yang tersedia, panggil tool_list lalu jawab berdasarkan hasilnya. \
(6) Jangan memanggil tool yang sama dengan argumen sama berulang kali; setelah data cukup, berikan jawaban akhir yang merangkum hasil nyata. (7) Panggil tool lewat mekanisme tool call API; jangan menulis 'Tool use:', blok JSON tool, atau hasil tool palsu di dalam teks jawaban. \
(8) Jika ada skill yang cocok dengan tugas (khususnya ngoding/desain web), baca SKILL.md-nya dengan fs_read_file sebelum bekerja dan ikuti panduannya.";

/// Hasil yang dikirim dari thread agent ke UI.
pub enum AppEvent {
    Chunk(String),
    StreamReset(String),
    Reasoning(String),
    ReasoningReset,
    ToolStatus(String),
    /// Komposisi konteks (estimasi) untuk panggilan LLM yang sedang berjalan.
    CallStarted {
        sys_tokens: u64,
        tool_tokens: u64,
        history_tokens: u64,
        tool_result_tokens: u64,
    },
    /// Pemakaian token aktual satu panggilan LLM (dari provider).
    CallUsage {
        prompt_tokens: u64,
        completion_tokens: u64,
        cached_tokens: u64,
    },
    Done {
        prompt_tokens: u64,
        completion_tokens: u64,
        cached_tokens: u64,
        calls: u64,
        sys_tokens: u64,
        tool_tokens: u64,
        history_tokens: u64,
        tool_result_tokens: u64,
    },
    Compacted {
        summary: String,
        keep: Vec<ChatMessage>,
    },
    ToolUsed {
        id: String,
        name: String,
        duration_ms: u64,
        output: String,
    },
    ToolStarted {
        id: String,
        name: String,
        arguments: String,
    },
    ApprovalRequest {
        name: String,
        arguments: String,
    },
    Info(String),
    Error(String),
}

/// Satu giliran percakapan: streaming jawaban + loop tool call agent.
pub fn run_turn(
    cfg: Config,
    model: String,
    history: Vec<ChatMessage>,
    facts: Vec<String>,
    routed_tools: Vec<McpTool>,
    mcp: Arc<Mutex<Option<McpClient>>>,
    approval_rx: Arc<Mutex<std::sync::mpsc::Receiver<bool>>>,
    tx: Sender<AppEvent>,
) {
    let resolved = match cfg.resolve_model(&model) {
        Ok(r) => r,
        Err(e) => {
            let _ = tx.send(AppEvent::Error(e));
            return;
        }
    };
    let client = ChatClient::new(&resolved.base_url, &resolved.api_key);
    let model = resolved.model_id;
    let mut messages: Vec<Value> = Vec::new();
    let mut sys_tokens: u64 = 0;
    let mut tool_tokens: u64 = 0;
    let mut history_tokens: u64 = 0;

    // Katalog nama tool + contoh penggunaan disisipkan ke system prompt (stabil, ramah cache).
    let (catalog, all_tool_names) = {
        let guard = mcp.lock().ok();
        let catalog = guard
            .as_ref()
            .and_then(|g| g.as_ref())
            .map(|c| tools::catalog_text(&c.tools))
            .unwrap_or_default();
        let names = guard
            .as_ref()
            .and_then(|g| g.as_ref())
            .map(|c| c.tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default();
        (catalog, names)
    };
    let cwd = if cfg.workspace.is_empty() {
        std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| ".".to_string())
    } else {
        cfg.workspace.clone()
    };
    let path_rule = format!(
        "Workspace sesi: {}. Path relatif dihitung dari workspace ini; untuk mengakses folder di luar workspace pakai path absolut (mis. {}). Jangan menyimpulkan ada sandbox/akses ditolak kecuali pesan error tool benar-benar menyebut Access denied.",
        cwd,
        if cwd == "/" { "/".to_string() } else { format!("{}/..", cwd) }
    );
    let all_skills = crate::skills::load_all(&cfg.skills_dir);
    let last_user = history
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.content.clone())
        .unwrap_or_default();
    let relevant_skills = crate::skills::select_relevant(&all_skills, &last_user, 3);
    let skill_section = crate::skills::prompt_section(&cfg.skills_dir, &all_skills, &relevant_skills);
    let sys_prompt = if catalog.is_empty() {
        format!("{}\n\n{}{}", SYSTEM_PROMPT, path_rule, skill_section)
    } else {
        format!("{}\n\n{}\n\n{}{}", SYSTEM_PROMPT, path_rule, catalog, skill_section)
    };
    sys_tokens += estimate_tokens(&sys_prompt) as u64;
    messages.push(json!({ "role": "system", "content": sys_prompt }));

    if !facts.is_empty() {
        let fact_text = format!("Fakta relevan yang diingat:\n- {}", facts.join("\n- "));
        sys_tokens += estimate_tokens(&fact_text) as u64;
        messages.push(json!({ "role": "system", "content": fact_text }));
    }

    for m in &history {
        if m.role == "info" {
            continue;
        }
        history_tokens += estimate_tokens(&m.content) as u64
            + m.images.len() as u64 * IMAGE_TOKEN_ESTIMATE as u64;
        if m.images.is_empty() {
            messages.push(json!({ "role": m.role, "content": m.content }));
        } else {
            let mut parts: Vec<Value> = vec![json!({ "type": "text", "text": m.content })];
            for img in &m.images {
                parts.push(json!({
                    "type": "image_url",
                    "image_url": { "url": img }
                }));
            }
            messages.push(json!({ "role": m.role, "content": parts }));
        }
    }

    let mut tools_json: Vec<Value> = routed_tools.iter().map(tools::to_openai_tool).collect();
    if !routed_tools.is_empty() {
        tools_json.push(tools::result_read_tool());
    }
    let last_user = history
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.content.as_str())
        .unwrap_or("");
    if tools::asks_about_tools(last_user) {
        tools_json.push(tools::tool_list_tool());
    }
    tool_tokens += tools::estimate_tool_tokens(&tools_json);

    // Semua tool MCP yang ada boleh dieksekusi bila model memanggilnya;
    // routing hanya membatasi daftar tool yang dikirim ke request (hemat token),
    // bukan memblokir tool yang dipilih model setelah pengguna memberi izin.
    let allowed: Vec<String> = all_tool_names.clone();
    let max_tokens = cfg.effective_max_tokens();

    let mut prompt_tokens = 0u64;
    let mut completion_tokens = 0u64;
    let mut cached_tokens = 0u64;
    let mut calls = 0u64;
    let mut last_content = String::new();
    let mut ended_with_tools = false;
    let mut old_tool_indices: Vec<usize> = Vec::new();
    let mut tool_result_tokens = 0u64;
    let mut tool_cache: HashMap<String, String> = HashMap::new();

    for _step in 0..cfg.max_steps {
        // Buang isi panjang dari hasil tool langkah sebelumnya agar hemat token.
        for &idx in &old_tool_indices {
            if let Some(msg) = messages.get_mut(idx) {
                if let Some(content) = msg.get("content").and_then(|v| v.as_str()) {
                    if content.chars().count() > 200 {
                        let short: String = content.chars().take(150).collect();
                        msg["content"] = json!(format!("{}…[dihapus untuk hemat token]", short));
                    }
                }
            }
        }
        old_tool_indices.clear();

        let (sys_est, hist_est, res_est) = estimate_context(&messages);
        let _ = tx.send(AppEvent::CallStarted {
            sys_tokens: sys_est,
            tool_tokens,
            history_tokens: hist_est,
            tool_result_tokens: res_est,
        });
        let result = call_with_retry(
            &client,
            &model,
            &messages,
            &tools_json,
            &all_tool_names,
            max_tokens,
            cfg.stream_usage,
            cfg.max_retry,
            &tx,
        );

        let result: StreamResult = match result {
            Ok(r) => r,
            Err(e) => {
                let _ = tx.send(AppEvent::Error(e));
                return;
            }
        };

        let _ = tx.send(AppEvent::CallUsage {
            prompt_tokens: result.usage.prompt_tokens,
            completion_tokens: result.usage.completion_tokens,
            cached_tokens: result.usage.cached_tokens,
        });
        calls += 1;
        let usage: &Usage = &result.usage;
        prompt_tokens += usage.prompt_tokens;
        completion_tokens += usage.completion_tokens;
        cached_tokens += usage.cached_tokens;
        last_content = result.content.clone();

        if result.tool_calls.is_empty() {
            // Sinkronkan teks final (tag tool yang tersembunyi/terbuang saat streaming).
            let _ = tx.send(AppEvent::StreamReset(result.content.clone()));
            ended_with_tools = false;
            break;
        }
        ended_with_tools = true;

        // Tambahkan pesan assistant berisi tool_calls ke konteks.
        let tool_calls_json: Vec<Value> = result
            .tool_calls
            .iter()
            .map(|tc| {
                json!({
                    "id": tc.id,
                    "type": "function",
                    "function": { "name": tc.name, "arguments": tc.arguments }
                })
            })
            .collect();
        messages.push(json!({
            "role": "assistant",
            "content": result.content,
            "tool_calls": tool_calls_json
        }));

        let _ = tx.send(AppEvent::StreamReset(result.content.clone()));
        if !result.content.trim().is_empty() {
            let _ = tx.send(AppEvent::Chunk("\n\n".to_string()));
        }
        let _ = tx.send(AppEvent::ToolStatus(format!(
            "Menjalankan {} tool…",
            result.tool_calls.len()
        )));

        // Eksekusi tool secara paralel (akses MCP diserialisasi oleh mutex).
        // Panggilan identik dalam satu giliran tidak dieksekusi ulang.
        let mut jobs: Vec<Option<std::thread::JoinHandle<(Result<String, String>, u64)>>> = Vec::new();
        let mut notes: Vec<Option<String>> = Vec::new();
        let mut executed: Vec<bool> = Vec::new();
        let mut keys: Vec<String> = Vec::new();
        let mut seen_keys: HashSet<String> = HashSet::new();
        for (i, tc) in result.tool_calls.iter().enumerate() {
            let key = format!("{}|{}", tc.name.trim(), tc.arguments.trim());
            let duplicate = seen_keys.contains(&key) || tool_cache.contains_key(&key);
            keys.push(key.clone());
            let call_id = format!("{}-{}", calls, i);
            if duplicate {
                let _ = tx.send(AppEvent::ToolStarted {
                    id: call_id,
                    name: tc.name.clone(),
                    arguments: tc.arguments.clone(),
                });
                jobs.push(None);
                executed.push(false);
                notes.push(Some(format!(
                    "Hasil {} dengan argumen sama sudah diambil sebelumnya. Gunakan hasil tersebut dan jawab sekarang tanpa memanggil ulang.",
                    tc.name
                )));
                continue;
            }
            seen_keys.insert(key);

            // Minta izin pengguna bila level permissions mewajibkan.
            let mut denied = false;
            if tools::approval_required(&cfg.permissions, &tc.name) {
                let _ = tx.send(AppEvent::ApprovalRequest {
                    name: tc.name.clone(),
                    arguments: tc.arguments.clone(),
                });
                let verdict = approval_rx
                    .lock()
                    .map(|rx| rx.recv_timeout(std::time::Duration::from_secs(300)))
                    .unwrap_or(Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
                match verdict {
                    Ok(true) => {}
                    _ => denied = true,
                }
            }

            let _ = tx.send(AppEvent::ToolStarted {
                id: call_id,
                name: tc.name.clone(),
                arguments: tc.arguments.clone(),
            });
            if denied {
                jobs.push(None);
                executed.push(false);
                notes.push(Some(format!(
                    "ERROR: Tool '{}' ditolak oleh pengguna (izin {}). Jangan panggil ulang tool ini; jelaskan bahwa akses ditolak.",
                    tc.name, cfg.permissions
                )));
                continue;
            }
            notes.push(None);
            executed.push(true);
            let mcp_clone = mcp.clone();
            let cfg_clone = cfg.clone();
            let name = tc.name.clone();
            let args = tc.arguments.clone();
            let allowed_clone = allowed.clone();
            jobs.push(Some(std::thread::spawn(move || {
                let started = std::time::Instant::now();
                let res = tools::execute(&cfg_clone, &mcp_clone, &name, &args, &allowed_clone);
                (res, started.elapsed().as_millis() as u64)
            })));
        }

        for (i, job) in jobs.into_iter().enumerate() {
            let tc = &result.tool_calls[i];
            let (output, duration_ms) = if let Some(note) = notes[i].take() {
                (note, 0)
            } else {
                match job.map(|h| h.join()) {
                    Some(Ok((Ok(text), ms))) => (text, ms),
                    Some(Ok((Err(err), ms))) => (format!("ERROR: {}", err), ms),
                    Some(Err(_)) => ("ERROR: eksekusi tool gagal".to_string(), 0),
                    None => ("ERROR: eksekusi tool gagal".to_string(), 0),
                }
            };
            if executed[i] {
                tool_cache.insert(keys[i].clone(), output.clone());
            }
            tool_result_tokens += estimate_tokens(&output) as u64;
            let call_id = format!("{}-{}", calls, i);
            let _ = tx.send(AppEvent::ToolUsed {
                id: call_id,
                name: tc.name.clone(),
                duration_ms,
                output: output.clone(),
            });
            let _ = tx.send(AppEvent::ToolStatus(format!(
                "Tool {} selesai ({} karakter)",
                tc.name,
                output.chars().count()
            )));
            messages.push(json!({
                "role": "tool",
                "tool_call_id": tc.id,
                "content": output
            }));
            old_tool_indices.push(messages.len() - 1);
        }

    }

    // Jika langkah habis saat model masih memanggil tool, beri satu panggilan
    // terakhir tanpa tools agar model merangkum hasil yang sudah ada.
    if ended_with_tools || last_content.trim().is_empty() {
        let _ = tx.send(AppEvent::StreamReset(String::new()));
        messages.push(json!({
            "role": "system",
            "content": "Batas langkah tercapai. Jangan memanggil tool lagi. Berikan jawaban akhir sekarang berdasarkan hasil tool yang sudah ada, dan jelaskan apa yang sudah selesai dan apa yang belum."
        }));
        let (sys_est, hist_est, res_est) = estimate_context(&messages);
        let _ = tx.send(AppEvent::CallStarted {
            sys_tokens: sys_est,
            tool_tokens,
            history_tokens: hist_est,
            tool_result_tokens: res_est,
        });
        match call_with_retry(
            &client,
            &model,
            &messages,
            &[],
            &all_tool_names,
            max_tokens,
            cfg.stream_usage,
            cfg.max_retry,
            &tx,
        ) {
            Ok(r) => {
                let _ = tx.send(AppEvent::CallUsage {
                    prompt_tokens: r.usage.prompt_tokens,
                    completion_tokens: r.usage.completion_tokens,
                    cached_tokens: r.usage.cached_tokens,
                });
                calls += 1;
                prompt_tokens += r.usage.prompt_tokens;
                completion_tokens += r.usage.completion_tokens;
                cached_tokens += r.usage.cached_tokens;
                last_content = r.content;
            }
            Err(e) => {
                let _ = tx.send(AppEvent::Error(e));
                return;
            }
        }
    }

    if last_content.trim().is_empty() {
        let _ = tx.send(AppEvent::Info(
            "Batas langkah agent tercapai tanpa jawaban akhir.".to_string(),
        ));
    }

    let _ = tx.send(AppEvent::Done {
        prompt_tokens,
        completion_tokens,
        cached_tokens,
        calls,
        sys_tokens,
        tool_tokens,
        history_tokens,
        tool_result_tokens,
    });
}

/// Estimasi komposisi konteks dari daftar pesan: (system, riwayat, hasil tool).
fn message_content_tokens(msg: &Value) -> u64 {
    match msg.get("content") {
        Some(Value::String(s)) => estimate_tokens(s) as u64,
        Some(Value::Array(parts)) => parts
            .iter()
            .map(|part| match part.get("type").and_then(|t| t.as_str()) {
                Some("image_url") => IMAGE_TOKEN_ESTIMATE as u64,
                _ => part
                    .get("text")
                    .and_then(|t| t.as_str())
                    .map(|t| estimate_tokens(t) as u64)
                    .unwrap_or(0),
            })
            .sum(),
        _ => 0,
    }
}

fn estimate_context(messages: &[Value]) -> (u64, u64, u64) {
    let mut sys = 0u64;
    let mut hist = 0u64;
    let mut res = 0u64;
    for msg in messages {
        let role = msg.get("role").and_then(|r| r.as_str()).unwrap_or("");
        let tokens = message_content_tokens(msg);
        match role {
            "system" => sys += tokens,
            "tool" => res += tokens,
            _ => {
                hist += tokens;
                if let Some(calls) = msg.get("tool_calls") {
                    if let Ok(text) = serde_json::to_string(calls) {
                        hist += estimate_tokens(&text) as u64;
                    }
                }
            }
        }
    }
    (sys, hist, res)
}

fn call_with_retry(
    client: &ChatClient,
    model: &str,
    messages: &[Value],
    tools_json: &[Value],
    all_tool_names: &[String],
    max_tokens: u32,
    stream_usage: bool,
    max_retry: usize,
    tx: &Sender<AppEvent>,
) -> Result<StreamResult, String> {
    let mut last_err = String::new();
    for attempt in 0..=max_retry {
        let emitted = std::cell::Cell::new(false);
        let tx_clone = tx.clone();
        let tx_reason = tx.clone();
        let _ = tx.send(AppEvent::ReasoningReset);
        let res = client.stream(
            model,
            messages,
            tools_json,
            all_tool_names,
            max_tokens,
            stream_usage,
            |chunk| {
                emitted.set(true);
                let _ = tx_clone.send(AppEvent::Chunk(chunk.to_string()));
            },
            |reason| {
                emitted.set(true);
                let _ = tx_reason.send(AppEvent::Reasoning(reason.to_string()));
            },
        );
        match res {
            Ok(r) => return Ok(r),
            Err(e) => {
                last_err = e;
                if emitted.get() {
                    return Err(last_err);
                }
                if attempt < max_retry {
                    let _ = tx.send(AppEvent::ToolStatus(format!(
                        "Gagal menghubungi server, mencoba ulang ({}/{})…",
                        attempt + 1,
                        max_retry
                    )));
                    std::thread::sleep(std::time::Duration::from_millis(400 * (attempt as u64 + 1)));
                }
            }
        }
    }
    Err(last_err)
}

/// Ringkas pesan lama menggunakan model murah.
pub fn run_compaction(
    cfg: Config,
    to_summarize: Vec<ChatMessage>,
    keep: Vec<ChatMessage>,
    tx: Sender<AppEvent>,
) {
    let resolved = match cfg.resolve_model(&cfg.cheap_model) {
        Ok(r) => r,
        Err(e) => {
            let _ = tx.send(AppEvent::Error(format!("Kompaksi gagal: {}", e)));
            return;
        }
    };
    let client = ChatClient::new(&resolved.base_url, &resolved.api_key);
    let transcript = to_summarize
        .iter()
        .map(|m| format!("{}: {}", m.role, m.content))
        .collect::<Vec<_>>()
        .join("\n");

    let messages = vec![
        json!({
            "role": "system",
            "content": "Kamu meringkas percakapan. Tulis ringkasan padat berisi fakta penting, keputusan, dan konteks. Jangan menambahkan informasi baru."
        }),
        json!({
            "role": "user",
            "content": format!("Ringkas percakapan berikut:\n\n{}", transcript)
        }),
    ];

    match client.complete_once(&resolved.model_id, &messages, cfg.summary_max_tokens) {
        Ok((summary, _usage)) => {
            let _ = tx.send(AppEvent::Compacted { summary, keep });
        }
        Err(e) => {
            let _ = tx.send(AppEvent::Error(format!("Kompaksi gagal: {}", e)));
        }
    }
}
