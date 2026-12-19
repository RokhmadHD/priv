use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

#[derive(Debug, Clone)]
pub struct McpTool {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// Klien MCP minimal via stdio JSON-RPC 2.0.
pub struct McpClient {
    child: Child,
    stdin: ChildStdin,
    reader: BufReader<ChildStdout>,
    next_id: u64,
    pub tools: Vec<McpTool>,
    pub server_name: String,
}

impl McpClient {
    pub fn spawn(command: &str, args: &[String], cwd: Option<&str>) -> Result<Self, String> {
        let mut cmd = Command::new(command);
        cmd.args(args);
        if let Some(dir) = cwd {
            if !dir.is_empty() && std::path::Path::new(dir).is_dir() {
                cmd.current_dir(dir);
            }
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Gagal menjalankan MCP ({}): {}", command, e))?;

        let stdin = child.stdin.take().ok_or("stdin MCP tidak tersedia")?;
        let stdout = child.stdout.take().ok_or("stdout MCP tidak tersedia")?;

        let mut client = Self {
            child,
            stdin,
            reader: BufReader::new(stdout),
            next_id: 1,
            tools: Vec::new(),
            server_name: String::new(),
        };

        client.initialize()?;
        client.load_tools()?;
        Ok(client)
    }

    fn initialize(&mut self) -> Result<(), String> {
        let params = json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": { "name": "priv", "version": env!("CARGO_PKG_VERSION") }
        });
        let result = self.request("initialize", params)?;
        if let Some(info) = result.get("serverInfo") {
            self.server_name = info
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("mcp")
                .to_string();
        }
        self.notify("notifications/initialized", json!({}))?;
        Ok(())
    }

    fn load_tools(&mut self) -> Result<(), String> {
        let result = self.request("tools/list", json!({}))?;
        let arr = result
            .get("tools")
            .and_then(|v| v.as_array())
            .ok_or("Respons tools/list tidak valid")?;
        self.tools = arr
            .iter()
            .filter_map(|t| {
                let name = t.get("name")?.as_str()?.to_string();
                let description = t
                    .get("description")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let input_schema = t
                    .get("inputSchema")
                    .cloned()
                    .unwrap_or_else(|| json!({"type": "object", "properties": {}}));
                Some(McpTool { name, description, input_schema })
            })
            .collect();
        Ok(())
    }

    fn write_line(&mut self, value: &Value) -> Result<(), String> {
        let mut line = serde_json::to_string(value).map_err(|e| e.to_string())?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .map_err(|e| format!("Gagal menulis ke MCP: {}", e))?;
        self.stdin.flush().map_err(|e| format!("Gagal flush MCP: {}", e))
    }

    fn notify(&mut self, method: &str, params: Value) -> Result<(), String> {
        let msg = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        self.write_line(&msg)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.write_line(&msg)?;

        let mut line = String::new();
        loop {
            line.clear();
            let n = self
                .reader
                .read_line(&mut line)
                .map_err(|e| format!("Gagal membaca dari MCP: {}", e))?;
            if n == 0 {
                return Err("Koneksi MCP terputus".to_string());
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let value: Value = match serde_json::from_str(trimmed) {
                Ok(v) => v,
                Err(_) => continue, // lewati baris non-JSON (log server)
            };
            let matches_id = value.get("id").and_then(|v| v.as_u64()) == Some(id);
            if !matches_id {
                continue;
            }
            if let Some(err) = value.get("error") {
                let msg = err
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("kesalahan MCP");
                return Err(msg.to_string());
            }
            return Ok(value.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    pub fn call_tool(&mut self, name: &str, args: Value) -> Result<String, String> {
        let params = json!({ "name": name, "arguments": args });
        let result = self.request("tools/call", params)?;

        if let Some(is_error) = result.get("isError").and_then(|v| v.as_bool()) {
            if is_error {
                return Err(extract_text(&result).unwrap_or_else(|| "Tool gagal".to_string()));
            }
        }
        if let Some(text) = extract_text(&result) {
            return Ok(text);
        }
        Ok(result.to_string())
    }

    pub fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn extract_text(result: &Value) -> Option<String> {
    let content = result.get("content")?.as_array()?;
    let mut parts = Vec::new();
    for item in content {
        match item.get("type").and_then(|v| v.as_str()) {
            Some("text") => {
                if let Some(t) = item.get("text").and_then(|v| v.as_str()) {
                    parts.push(t.to_string());
                }
            }
            _ => {
                parts.push(item.to_string());
            }
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("\n"))
    }
}
