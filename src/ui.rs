use ratatui::{
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Paragraph, Wrap},
    Frame,
};

use crate::app::{App, CommandDef};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

// Palet warna desain "Priv Chat TUI".
const BG: Color = Color::Rgb(0x14, 0x16, 0x1b);
const BORDER: Color = Color::Rgb(0x3a, 0x42, 0x58);
const USER: Color = Color::Rgb(0xa9, 0x9b, 0xff);
const ASSISTANT: Color = Color::Rgb(0x5f, 0xd0, 0xd8);
const TITLE: Color = Color::Rgb(0x7a, 0xa2, 0xf7);
const SUCCESS: Color = Color::Rgb(0x7f, 0xd8, 0x8f);
const WARN: Color = Color::Rgb(0xe6, 0xb4, 0x50);
const TEXT: Color = Color::Rgb(0xc9, 0xd1, 0xe3);
const DIM: Color = Color::Rgb(0x8c, 0x97, 0xb0);
const CODE_BG: Color = Color::Rgb(0x1c, 0x20, 0x2a);
const CHIP_BG: Color = Color::Rgb(0x25, 0x2b, 0x3a);
const ERROR: Color = Color::Rgb(0xe0, 0x6c, 0x75);
const PINK: Color = Color::Rgb(0xff, 0x79, 0xc6);

/// Render seluruh UI sesuai desain: header, chat + sidebar, input, footer.
pub fn render(app: &mut App, f: &mut Frame) {
    let area = f.area();
    f.render_widget(Block::default().style(Style::default().bg(BG)), area);

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // header
            Constraint::Min(8),    // chat + sidebar
            Constraint::Length(4), // input
            Constraint::Length(1), // footer keycap
        ])
        .split(area);

    render_header(app, f, rows[0]);

    let main_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(30), Constraint::Length(34)])
        .split(rows[1]);

    let palette = app.palette_matches();
    if palette.is_empty() {
        render_chat(app, f, main_cols[0]);
    } else {
        let h = (palette.len() as u16 + 2).min(13);
        let left = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(4), Constraint::Length(h)])
            .split(main_cols[0]);
        render_chat(app, f, left[0]);
        render_palette(app, &palette, f, left[1]);
    }

    render_sidebar(app, f, main_cols[1]);
    render_input(app, f, rows[2]);
    render_footer(f, rows[3]);
}

fn panel_block(title: &str) -> Block<'static> {
    Block::default()
        .title(Line::from(Span::styled(
            format!(" {} ", title),
            Style::default().fg(TITLE).add_modifier(Modifier::BOLD),
        )))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER))
        .style(Style::default().bg(BG))
}

fn render_header(app: &App, f: &mut Frame, area: Rect) {
    let state_color = if app.status.starts_with("Error") {
        ERROR
    } else if app.streaming || app.compacting {
        WARN
    } else {
        SUCCESS
    };
    let mcp_text = match app.mcp_tool_count() {
        Some(n) => format!("MCP {} tool", n),
        None => "MCP offline".to_string(),
    };
    let mode_icon = match app.config.mode.as_str() {
        "saving" => "💰",
        "extended" => "🚀",
        _ => "⚖",
    };
    let mode_text = format!("{} {}", mode_icon, app.config.mode);
    let right_plain = format!("● {}  ·  {} ", mcp_text, mode_text);
    let right_w = (right_plain.chars().count() as u16 + 1).min(area.width);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(10), Constraint::Length(right_w)])
        .split(area);

    let left = Line::from(vec![
        Span::styled(
            " █ ",
            Style::default().fg(USER).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "priv",
            Style::default().fg(USER).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("  ·  {}  ·  {}", app.session_name, app.current_model()),
            Style::default().fg(DIM),
        ),
    ]);
    f.render_widget(
        Paragraph::new(left).style(Style::default().bg(BG)),
        cols[0],
    );

    let right = Line::from(vec![
        Span::styled("● ", Style::default().fg(state_color)),
        Span::styled(mcp_text, Style::default().fg(text_or_dim(app.mcp_tool_count().is_some()))),
        Span::styled("  ·  ", Style::default().fg(DIM)),
        Span::styled(mode_text, Style::default().fg(WARN)),
        Span::raw(" "),
    ]);
    f.render_widget(
        Paragraph::new(right)
            .alignment(Alignment::Right)
            .style(Style::default().bg(BG)),
        cols[1],
    );
}

fn text_or_dim(ok: bool) -> Color {
    if ok { TEXT } else { ERROR }
}

fn render_chat(app: &mut App, f: &mut Frame, area: Rect) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(BORDER).bg(BG))
        .style(Style::default().bg(BG));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let width = inner.width as usize;
    let mut lines: Vec<Line> = Vec::new();
    let mut line_ids: Vec<Option<String>> = Vec::new();
    let messages = app.memory.display();
    let mut card_ids: Vec<String> = Vec::new();

    for msg in &messages {
        if msg.role == "info" {
            if let Some(card) = parse_tool_card(&msg.content) {
                let expanded = app.expanded_tools.contains(&card.id);
                card_ids.push(card.id.clone());
                let elapsed = if card.status == "running" {
                    app.running_tools
                        .iter()
                        .find(|t| t.name == card.name)
                        .map(|t| t.started.elapsed())
                } else {
                    None
                };
                let start = lines.len();
                render_tool_card(&mut lines, &card, expanded, width, elapsed);
                let count = lines.len() - start;
                for i in 0..count {
                    line_ids.push(if i == 0 { Some(card.id.clone()) } else { None });
                }
                continue;
            }
            if let Some(card) = parse_thinking_card(&msg.content) {
                let expanded = app.expanded_tools.contains(&card.id);
                let start = lines.len();
                render_thinking_card(&mut lines, &card, expanded);
                let count = lines.len() - start;
                for i in 0..count {
                    line_ids.push(if i == 0 { Some(card.id.clone()) } else { None });
                }
                continue;
            }
        }
        let start = lines.len();
        push_message(&mut lines, &msg.role, &msg.content, width);
        for _ in start..lines.len() {
            line_ids.push(None);
        }
    }
    // Blok thinking/reasoning live (bisa dilipat dengan klik).
    if !app.reasoning_buf.trim().is_empty() {
        let start = lines.len();
        let elapsed = app
            .reasoning_started
            .map(|t| t.elapsed())
            .unwrap_or_default();
        render_thinking_live(
            &mut lines,
            app.reasoning_buf.trim(),
            app.live_thinking_open,
            elapsed,
            app.streaming,
        );
        let count = lines.len() - start;
        for i in 0..count {
            line_ids.push(if i == 0 {
                Some("__live_thinking__".to_string())
            } else {
                None
            });
        }
    }

    if !app.stream_buf.is_empty() {
        let start = lines.len();
        push_message(&mut lines, "assistant", &app.stream_buf, width);
        for _ in start..lines.len() {
            line_ids.push(None);
        }
        if app.streaming && app.running_tools.is_empty() && blink_on() {
            if let Some(line) = lines.iter_mut().rev().find(|l| !l.spans.is_empty()) {
                line.spans.push(Span::styled(
                    "▌",
                    Style::default().fg(ASSISTANT).add_modifier(Modifier::BOLD),
                ));
            }
        }
    }
    if app.streaming {
        let frame = spinner_frame();
        if let Some((name, _)) = &app.pending_approval {
            let start = lines.len();
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled("◆ ", Style::default().fg(WARN)),
                Span::styled(
                    "Izin",
                    Style::default().fg(WARN).add_modifier(Modifier::BOLD),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::raw("   "),
                Span::styled(
                    format!("{} ", frame),
                    Style::default().fg(WARN).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("Menunggu izin tool {} (y/n)…", name),
                    Style::default().fg(TEXT),
                ),
            ]));
            for _ in start..lines.len() {
                line_ids.push(None);
            }
        } else if app.stream_buf.trim().is_empty()
            && app.reasoning_buf.trim().is_empty()
            && app.running_tools.is_empty()
        {
            let start = lines.len();
            let secs = app.turn_started.elapsed().as_secs();
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled("◆ ", Style::default().fg(ASSISTANT)),
                Span::styled(
                    "Priv",
                    Style::default().fg(ASSISTANT).add_modifier(Modifier::BOLD),
                ),
            ]));
            lines.push(Line::from(vec![
                Span::raw("   "),
                Span::styled(
                    format!("{} ", frame),
                    Style::default().fg(ASSISTANT).add_modifier(Modifier::BOLD),
                ),
                Span::styled("AI sedang berpikir…", Style::default().fg(DIM)),
                Span::styled(format!("  · {}s", secs), Style::default().fg(DIM)),
            ]));
            for _ in start..lines.len() {
                line_ids.push(None);
            }
        }
    }

    // Bungkus sendiri semua baris agar jumlah baris logis = jumlah baris visual,
    // sehingga scroll dan blok kode selalu akurat.
    let wrapped = wrap_lines_with_ids(lines, line_ids, width);
    let mut lines: Vec<Line> = Vec::with_capacity(wrapped.len());
    let mut hit_rows: Vec<(usize, String)> = Vec::new();
    for (line, id) in wrapped {
        if let Some(id) = id {
            hit_rows.push((lines.len(), id));
        }
        lines.push(line);
    }
    app.tool_hit_rows = hit_rows;
    app.tool_card_ids = card_ids;
    app.chat_inner = inner;
    app.chat_plain = lines
        .iter()
        .map(|l| {
            l.spans
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        })
        .collect();

    let total_lines = lines.len() as u16;
    let max_scroll = total_lines.saturating_sub(inner.height);
    app.last_max_scroll = max_scroll;

    let scroll = if app.follow_bottom {
        app.scroll_offset = max_scroll;
        max_scroll
    } else {
        let clamped = app.scroll_offset.min(max_scroll);
        app.scroll_offset = clamped;
        clamped
    };

    // Baris sudah di-wrap sendiri oleh wrap_lines_with_ids; jangan wrap lagi
    // di Paragraph agar jumlah baris visual sama dengan total_lines (scroll akurat).
    let paragraph = Paragraph::new(lines)
        .style(Style::default().fg(TEXT).bg(BG))
        .scroll((scroll, 0));
    f.render_widget(paragraph, inner);

    // Sorot teks yang sedang diseleksi dengan mouse.
    if let Some(sel) = app.selection {
        if sel.active {
            let mut a = (sel.start_line, sel.start_col);
            let mut b = (sel.end_line, sel.end_col);
            if (b.0, b.1) < (a.0, a.1) {
                std::mem::swap(&mut a, &mut b);
            }
            let buf = f.buffer_mut();
            let sel_style = Style::default().fg(BG).bg(PINK).add_modifier(Modifier::BOLD);
            for vis in 0..inner.height {
                let abs = scroll as usize + vis as usize;
                if abs < a.0 || abs > b.0 {
                    continue;
                }
                let c_start = if abs == a.0 { a.1 } else { 0 };
                let c_end = if abs == b.0 { b.1 } else { inner.width as usize - 1 };
                for c in c_start..=c_end.min(inner.width as usize - 1) {
                    let x = inner.x + c as u16;
                    let y = inner.y + vis;
                    if let Some(cell) = buf.cell_mut((x, y)) {
                        cell.set_style(sel_style);
                    }
                }
            }
        }
    }
}

fn push_message(lines: &mut Vec<Line<'static>>, role: &str, content: &str, width: usize) {
    match role {
        "info" => {
            for (i, raw) in content.lines().enumerate() {
                if raw.trim().is_empty() {
                    continue;
                }
                let prefix = if i == 0 { "  · " } else { "    " };
                lines.push(Line::from(vec![
                    Span::styled(prefix.to_string(), Style::default().fg(DIM)),
                    Span::styled(raw.trim_end().to_string(), Style::default().fg(DIM)),
                ]));
            }
            lines.push(Line::from(""));
        }
        "user" => {
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled("› ", Style::default().fg(USER).add_modifier(Modifier::BOLD)),
                Span::styled(
                    "Kamu",
                    Style::default().fg(USER).add_modifier(Modifier::BOLD),
                ),
            ]));
            for raw in content.lines() {
                lines.push(Line::from(Span::styled(
                    format!("   {}", raw),
                    Style::default().fg(TEXT),
                )));
            }
            lines.push(Line::from(""));
        }
        "assistant" => {
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled("◆ ", Style::default().fg(ASSISTANT)),
                Span::styled(
                    "Priv",
                    Style::default().fg(ASSISTANT).add_modifier(Modifier::BOLD),
                ),
            ]));
            lines.extend(render_markdown(content, width));
            lines.push(Line::from(""));
        }
        "system" => {
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    "Sistem",
                    Style::default().fg(WARN).add_modifier(Modifier::BOLD),
                ),
            ]));
            for raw in content.lines() {
                lines.push(Line::from(Span::styled(
                    format!("   {}", raw),
                    Style::default().fg(DIM),
                )));
            }
            lines.push(Line::from(""));
        }
        _ => {
            lines.push(Line::from(Span::styled(
                format!("  {}", content),
                Style::default().fg(TEXT),
            )));
            lines.push(Line::from(""));
        }
    }
}

struct ToolCard {
    id: String,
    name: String,
    status: String,
    duration_ms: Option<u64>,
    req: String,
    res: String,
}

fn parse_duration_text(text: &str) -> Option<u64> {
    let t = text.trim();
    if let Some(ms) = t.strip_suffix("ms") {
        return ms.replace(',', ".").parse::<f64>().ok().map(|v| v as u64);
    }
    if let Some(s) = t.strip_suffix('s') {
        return s
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .map(|v| (v * 1000.0) as u64);
    }
    None
}

fn parse_tool_card(content: &str) -> Option<ToolCard> {
    let mut lines = content.lines();
    let head = lines.next()?;
    let id = head.strip_prefix("@toolcard ")?.to_string();
    let mut name = String::new();
    let mut status = String::new();
    let mut duration_ms = None;
    let mut req = Vec::new();
    let mut res = Vec::new();
    let mut section = 0u8;
    for line in lines {
        if let Some(s) = line.strip_prefix("@status ") {
            status = s.trim().to_string();
            continue;
        }
        if let Some(d) = line.strip_prefix("@duration ") {
            duration_ms = d.trim().parse::<u64>().ok();
            continue;
        }
        match line {
            "@request" => section = 1,
            "@result" => section = 2,
            _ => match section {
                0 => {
                    if name.is_empty() {
                        name = line.to_string();
                    }
                }
                1 => req.push(line),
                2 => res.push(line),
                _ => {}
            },
        }
    }
    let req_text = req.join("\n");
    let res_text = res.join("\n");
    if status.is_empty() {
        // Kompatibilitas dengan format kartu lama.
        if let Some(rest) = name.strip_prefix("Menjalankan ") {
            status = "running".to_string();
            name = rest.trim_end_matches('…').trim().to_string();
        } else if let Some((n, d)) = name.rsplit_once(" · ") {
            let parsed_duration = parse_duration_text(d);
            name = n.to_string();
            duration_ms = parsed_duration;
            status = if res_text.trim_start().starts_with("ERROR:") {
                "error"
            } else {
                "done"
            }
            .to_string();
        }
    }
    if status.is_empty() {
        status = if res_text.trim().is_empty() {
            "running".to_string()
        } else {
            "done".to_string()
        };
    }
    Some(ToolCard {
        id,
        name,
        status,
        duration_ms,
        req: req_text,
        res: res_text,
    })
}

struct ThinkingCard {
    id: String,
    duration_ms: u64,
    body: String,
}

fn parse_thinking_card(content: &str) -> Option<ThinkingCard> {
    let mut lines = content.lines();
    let head = lines.next()?;
    let id = head.strip_prefix("@thinking ")?.to_string();
    let mut duration_ms = 0u64;
    let mut body = Vec::new();
    let mut in_body = false;
    for line in lines {
        if line == "@body" {
            in_body = true;
            continue;
        }
        if in_body {
            body.push(line);
        } else if let Ok(d) = line.trim().parse::<u64>() {
            duration_ms = d;
        }
    }
    Some(ThinkingCard {
        id,
        duration_ms,
        body: body.join("\n"),
    })
}

fn tool_glyph(name: &str) -> (&'static str, Color) {
    let n = name.to_lowercase();
    if n.contains("exec") || n.contains("run") || n.contains("command") || n.contains("shell") {
        ("$", WARN)
    } else if n.contains("read") || n.contains("list") || n.contains("search")
        || n.contains("grep") || n.contains("glob") || n.contains("find")
    {
        ("⌕", TITLE)
    } else if n.contains("write") || n.contains("edit") || n.contains("create")
        || n.contains("delete") || n.contains("move") || n.contains("replace")
    {
        ("✎", USER)
    } else if n.contains("git") {
        ("⎇", USER)
    } else {
        ("⚙", ASSISTANT)
    }
}

fn tool_arg_summary(req: &str) -> String {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(req.trim()) else {
        return req.lines().next().unwrap_or("").trim().to_string();
    };
    let Some(obj) = v.as_object() else {
        return String::new();
    };
    for key in [
        "command", "cmd", "path", "file_path", "query", "pattern", "name", "url",
    ] {
        if let Some(val) = obj.get(key) {
            let text = match val {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let mut out: String = one_line.chars().take(90).collect();
            if one_line.chars().count() > 90 {
                out.push('…');
            }
            return out;
        }
    }
    String::new()
}

fn format_elapsed(elapsed: std::time::Duration) -> String {
    let secs = elapsed.as_secs();
    if secs >= 60 {
        format!("{}m {:02}s", secs / 60, secs % 60)
    } else {
        format!("{}s", secs)
    }
}

fn render_tool_card(
    lines: &mut Vec<Line<'static>>,
    card: &ToolCard,
    expanded: bool,
    width: usize,
    running_elapsed: Option<std::time::Duration>,
) {
    let arrow = if expanded { "▾" } else { "▸" };
    let arrow_color = if expanded { TITLE } else { DIM };
    let (glyph, glyph_color) = tool_glyph(&card.name);
    let summary = tool_arg_summary(&card.req);

    let mut spans = vec![
        Span::raw("  "),
        Span::styled(
            format!("{} ", arrow),
            Style::default().fg(arrow_color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{} ", glyph),
            Style::default().fg(glyph_color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            card.name.clone(),
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
    ];
    if !summary.is_empty() {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(summary, Style::default().fg(DIM)));
    }
    match card.status.as_str() {
        "running" => {
            let el = running_elapsed
                .map(format_elapsed)
                .unwrap_or_else(|| "…".to_string());
            spans.push(Span::styled(
                format!("  {} {}", spinner_frame(), el),
                Style::default().fg(WARN),
            ));
        }
        "error" => {
            spans.push(Span::styled(
                "  ✗",
                Style::default().fg(ERROR).add_modifier(Modifier::BOLD),
            ));
            if let Some(ms) = card.duration_ms {
                spans.push(Span::styled(
                    format!(" {}", format_duration(ms)),
                    Style::default().fg(DIM),
                ));
            }
        }
        _ => {
            spans.push(Span::styled(
                "  ✓",
                Style::default().fg(SUCCESS).add_modifier(Modifier::BOLD),
            ));
            if let Some(ms) = card.duration_ms {
                spans.push(Span::styled(
                    format!(" {}", format_duration(ms)),
                    Style::default().fg(DIM),
                ));
            }
        }
    }
    lines.push(Line::from(spans));

    if !expanded {
        return;
    }
    if !card.req.trim().is_empty() {
        push_tool_detail(lines, "input", &card.req, width, WARN);
    }
    if card.status == "running" || card.res.trim().is_empty() {
        push_tool_detail(lines, "output", "(menunggu hasil…)", width, DIM);
    } else {
        let color = if card.status == "error" { ERROR } else { ASSISTANT };
        push_tool_detail(lines, "output", &card.res, width, color);
    }
}

fn render_thinking_header(
    lines: &mut Vec<Line<'static>>,
    expanded: bool,
    suffix: Vec<Span<'static>>,
) {
    let arrow = if expanded { "▾" } else { "▸" };
    let mut spans = vec![
        Span::raw("  "),
        Span::styled(
            format!("{} ", arrow),
            Style::default().fg(if expanded { TITLE } else { DIM }),
        ),
        Span::styled("✎ ", Style::default().fg(USER)),
        Span::styled(
            "Berpikir",
            Style::default().fg(USER).add_modifier(Modifier::BOLD),
        ),
    ];
    spans.extend(suffix);
    lines.push(Line::from(spans));
}

fn render_thinking_body(lines: &mut Vec<Line<'static>>, body: &str) {
    for raw in body.lines() {
        let content = raw.trim_end();
        if content.is_empty() {
            continue;
        }
        lines.push(Line::from(vec![
            Span::raw("    "),
            Span::styled("│ ", Style::default().fg(BORDER)),
            Span::styled(
                content.to_string(),
                Style::default().fg(DIM).add_modifier(Modifier::ITALIC),
            ),
        ]));
    }
    lines.push(Line::from(""));
}

fn render_thinking_card(lines: &mut Vec<Line<'static>>, card: &ThinkingCard, expanded: bool) {
    let suffix = if card.duration_ms > 0 {
        vec![Span::styled(
            format!("  · {}", format_duration(card.duration_ms)),
            Style::default().fg(DIM),
        )]
    } else {
        Vec::new()
    };
    render_thinking_header(lines, expanded, suffix);
    if expanded {
        render_thinking_body(lines, &card.body);
    }
}

fn render_thinking_live(
    lines: &mut Vec<Line<'static>>,
    text: &str,
    expanded: bool,
    elapsed: std::time::Duration,
    streaming: bool,
) {
    let suffix = if streaming {
        vec![Span::styled(
            format!("  {} {}", spinner_frame(), format_elapsed(elapsed)),
            Style::default().fg(USER),
        )]
    } else {
        Vec::new()
    };
    render_thinking_header(lines, expanded, suffix);
    if expanded {
        render_thinking_body(lines, text);
    }
}

fn preview_lines(text: &str, max_lines: usize) -> Vec<String> {
    let raw: Vec<&str> = text.split('\n').collect();
    if raw.len() <= max_lines {
        return raw.into_iter().map(|s| s.to_string()).collect();
    }
    let head = 6usize;
    let tail = max_lines.saturating_sub(head + 1);
    let hidden = raw.len().saturating_sub(head + tail);
    let mut out: Vec<String> = raw[..head].iter().map(|s| s.to_string()).collect();
    out.push(format!("… {} baris disembunyikan …", hidden));
    out.extend(raw[raw.len() - tail..].iter().map(|s| s.to_string()));
    out
}

fn push_tool_detail(
    lines: &mut Vec<Line<'static>>,
    label: &str,
    text: &str,
    width: usize,
    color: Color,
) {
    lines.push(Line::from(vec![
        Span::raw("    "),
        Span::styled("│ ", Style::default().fg(BORDER)),
        Span::styled(
            label.to_string(),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
    ]));
    let pretty = serde_json::from_str::<serde_json::Value>(text.trim())
        .ok()
        .and_then(|v| serde_json::to_string_pretty(&v).ok());
    let text = pretty.as_deref().unwrap_or(text);
    let is_json = pretty.is_some();
    let max_inner = width.saturating_sub(8).max(8);
    for raw in preview_lines(text, 20) {
        if raw.starts_with("… ") && raw.ends_with(" …") {
            lines.push(Line::from(vec![
                Span::raw("    "),
                Span::styled("│ ", Style::default().fg(BORDER)),
                Span::styled(raw, Style::default().fg(DIM).add_modifier(Modifier::ITALIC)),
            ]));
            continue;
        }
        let chunks = split_by_width(&raw, max_inner);
        for chunk in chunks {
            let mut spans = vec![
                Span::raw("    "),
                Span::styled("│ ", Style::default().fg(BORDER)),
            ];
            let styled = if is_json {
                highlight_code(&chunk, "json")
            } else {
                vec![Span::styled(
                    chunk.clone(),
                    Style::default().fg(TEXT).bg(CODE_BG),
                )]
            };
            spans.extend(styled);
            let used = UnicodeWidthStr::width(chunk.as_str());
            spans.push(Span::styled(
                " ".repeat(max_inner.saturating_sub(used)),
                Style::default().bg(CODE_BG),
            ));
            lines.push(Line::from(spans));
        }
    }
    lines.push(Line::from(""));
}

/// Render markdown dasar: blok kode ber-nomor + highlight ringan, **bold**, `inline code`, # judul.
fn render_markdown(content: &str, width: usize) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut in_code = false;
    let mut code_lang = String::new();
    let mut code_buf: Vec<String> = Vec::new();
    // Sisakan margin kiri 3 kolom (sejajar teks chat) dan kanan 2 kolom.
    let code_avail = width.saturating_sub(5).max(20);

    for raw_line in content.split('\n') {
        let raw_line = raw_line.trim_end_matches('\r').replace('\t', "    ");
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("```") {
            if !in_code {
                if lines.last().map(|l| !l.spans.is_empty()).unwrap_or(false) {
                    lines.push(Line::from(""));
                }
                in_code = true;
                code_lang = trimmed.trim_start_matches('`').trim().to_string();
                code_buf.clear();
            } else {
                lines.extend(render_code_block(&code_lang, &code_buf, code_avail));
                lines.push(Line::from(""));
                in_code = false;
                code_lang.clear();
                code_buf.clear();
            }
            continue;
        }

        if in_code {
            code_buf.push(raw_line);
        } else if let Some(rest) = trimmed.strip_prefix('#') {
            let title = rest.trim_start_matches('#').trim();
            lines.push(Line::from(vec![
                Span::raw("   "),
                Span::styled(
                    title.to_string(),
                    Style::default().fg(TITLE).add_modifier(Modifier::BOLD),
                ),
            ]));
        } else {
            let mut spans = vec![Span::raw("   ")];
            spans.extend(parse_inline_markdown(&raw_line));
            lines.push(Line::from(spans));
        }
    }

    if in_code && !code_buf.is_empty() {
        lines.extend(render_code_block(&code_lang, &code_buf, code_avail));
    }

    lines
}

/// Blok kode berbingkai dengan lebar mengikuti isi (tidak selalu penuh).
fn render_code_block(lang: &str, buf: &[String], avail: usize) -> Vec<Line<'static>> {
    let digits = buf.len().to_string().len().max(2);
    let prefix_w = digits + 2; // spasi + nomor rata kanan + spasi
    let max_line = buf
        .iter()
        .map(|l| UnicodeWidthStr::width(l.as_str()))
        .max()
        .unwrap_or(0);
    let max_inner = avail.saturating_sub(2).max(12);
    let inner_w = (max_line + prefix_w + 2).max(12).min(max_inner);
    let wrap_w = inner_w.saturating_sub(prefix_w + 2).max(1);
    let label = if lang.is_empty() { "code" } else { lang };
    let label_shown = split_by_width(label, inner_w.saturating_sub(4).max(1))
        .into_iter()
        .next()
        .unwrap_or_default();
    let label_plain = format!("─ {} ", label_shown);
    let label_w = UnicodeWidthStr::width(label_plain.as_str());
    let fill = inner_w.saturating_sub(label_w);

    let border = Style::default().fg(BORDER).bg(BG);
    let base = Style::default().bg(CODE_BG);

    let mut out: Vec<Line<'static>> = Vec::new();
    let indent = Span::raw("   ");
    let mut top = vec![indent.clone(), Span::styled("╭", border)];
    if inner_w > label_w {
        top.push(Span::styled("─ ", border));
        top.push(Span::styled(
            label_shown,
            Style::default()
                .fg(TITLE)
                .bg(BG)
                .add_modifier(Modifier::BOLD),
        ));
        top.push(Span::styled(" ".to_string(), border));
        top.push(Span::styled("─".repeat(fill), border));
    } else {
        top.push(Span::styled("─".repeat(inner_w), border));
    }
    top.push(Span::styled("╮", border));
    out.push(Line::from(top));

    if buf.is_empty() {
        out.push(Line::from(vec![
            indent.clone(),
            Span::styled("│", border),
            Span::styled(" ".repeat(inner_w), base),
            Span::styled("│", border),
        ]));
    }

    for (idx, raw) in buf.iter().enumerate() {
        let chunks = split_by_width(raw, wrap_w);
        for (ci, chunk) in chunks.iter().enumerate() {
            let lead = if ci == 0 {
                format!(" {:>digits$} ", idx + 1)
            } else {
                " ".repeat(prefix_w)
            };
            let mut spans = vec![indent.clone(), Span::styled("│", border)];
            spans.push(Span::styled(lead, Style::default().fg(DIM).bg(CODE_BG)));
            spans.extend(highlight_code(chunk, lang));
            let used = prefix_w + UnicodeWidthStr::width(chunk.as_str());
            spans.push(Span::styled(
                " ".repeat(inner_w.saturating_sub(used)),
                base,
            ));
            spans.push(Span::styled("│", border));
            out.push(Line::from(spans));
        }
    }

    out.push(Line::from(vec![
        indent,
        Span::styled(format!("╰{}╯", "─".repeat(inner_w)), border),
    ]));
    out
}

/// Potong string menjadi beberapa bagian yang lebar tampilannya <= max.
fn split_by_width(s: &str, max: usize) -> Vec<String> {
    if max == 0 {
        return vec![s.to_string()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut w = 0usize;
    for ch in s.chars() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if w + cw > max && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            w = 0;
        }
        cur.push(ch);
        w += cw;
    }
    out.push(cur);
    out
}

/// Bungkus setiap Line agar lebar tampilannya tidak melebihi max_width.
/// Gaya tiap span dipertahankan dan indentasi awal diulang pada baris lanjutan
/// (hanging indent) agar teks tetap sejajar dengan margin percakapan.
fn wrap_lines_with_ids(
    lines: Vec<Line<'static>>,
    ids: Vec<Option<String>>,
    max_width: usize,
) -> Vec<(Line<'static>, Option<String>)> {
    if max_width == 0 {
        return lines.into_iter().zip(ids).collect();
    }
    let mut out: Vec<(Line<'static>, Option<String>)> = Vec::with_capacity(lines.len());
    for (line, id) in lines.into_iter().zip(ids) {
        let total: usize = line
            .spans
            .iter()
            .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
            .sum();
        if total <= max_width {
            out.push((line, id));
            continue;
        }

        // Ratakan span menjadi unit karakter + gaya agar bisa wrap per kata
        // tanpa kehilangan styling.
        let mut units: Vec<(char, Style)> = Vec::new();
        for span in line.spans {
            for ch in span.content.chars() {
                units.push((ch, span.style));
            }
        }

        let mut lead_chars = 0usize;
        let mut lead_w = 0usize;
        for (ch, _) in &units {
            if *ch == ' ' {
                lead_chars += 1;
                lead_w += 1;
            } else {
                break;
            }
        }
        if lead_chars >= units.len() || lead_w + 8 >= max_width {
            lead_chars = 0;
            lead_w = 0;
        }
        let lead_style = units.first().map(|(_, st)| *st).unwrap_or_default();

        let mut idx = 0usize;
        let mut first = true;
        while idx < units.len() {
            let avail = if first {
                max_width
            } else {
                max_width.saturating_sub(lead_w)
            };
            let start = idx;
            let mut w = 0usize;
            let mut end = idx;
            let mut last_space: Option<usize> = None;
            while end < units.len() {
                let (ch, _) = units[end];
                let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
                if w + cw > avail && end > start {
                    break;
                }
                w += cw;
                end += 1;
                if ch == ' ' {
                    last_space = Some(end);
                }
            }
            let cut = if end < units.len() {
                match last_space {
                    Some(ws) if ws > start => ws,
                    _ => end.max(start + 1),
                }
            } else {
                end
            };
            let mut from = start;
            if !first {
                while from < cut && units[from].0 == ' ' {
                    from += 1;
                }
            }
            if from >= cut && !first {
                idx = cut;
                while idx < units.len() && units[idx].0 == ' ' {
                    idx += 1;
                }
                continue;
            }
            let mut spans: Vec<Span<'static>> = Vec::new();
            if !first && lead_chars > 0 {
                spans.push(Span::styled(" ".repeat(lead_w), lead_style));
            }
            let mut buf = String::new();
            let mut cur_style: Option<Style> = None;
            for (ch, style) in &units[from..cut] {
                if let Some(st) = cur_style {
                    if st != *style {
                        spans.push(Span::styled(std::mem::take(&mut buf), st));
                        cur_style = Some(*style);
                    }
                } else {
                    cur_style = Some(*style);
                }
                buf.push(*ch);
            }
            if let Some(st) = cur_style {
                if !buf.is_empty() {
                    spans.push(Span::styled(buf, st));
                }
            }
            out.push((Line::from(spans), id.clone()));
            idx = cut;
            while idx < units.len() && units[idx].0 == ' ' {
                idx += 1;
            }
            first = false;
        }
    }
    out
}

fn highlight_code(line: &str, lang: &str) -> Vec<Span<'static>> {
    let chars: Vec<char> = line.chars().collect();
    let mut spans = Vec::new();
    let mut i = 0;
    let base = Style::default().fg(TEXT).bg(CODE_BG);
    let is_json = lang.eq_ignore_ascii_case("json") || lang.eq_ignore_ascii_case("jsonc");

    while i < chars.len() {
        let c = chars[i];
        if c == '"' || c == '\'' {
            let quote = c;
            let mut lit = String::new();
            lit.push(c);
            i += 1;
            while i < chars.len() {
                let ch = chars[i];
                lit.push(ch);
                i += 1;
                if ch == quote && !lit.ends_with("\\\"") {
                    break;
                }
            }
            let is_key = is_json && {
                let mut j = i;
                while j < chars.len() && chars[j].is_whitespace() {
                    j += 1;
                }
                chars.get(j) == Some(&':')
            };
            spans.push(Span::styled(lit, base.fg(if is_key { TITLE } else { SUCCESS })));
        } else if c.is_ascii_digit() {
            let mut num = String::new();
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == '_') {
                num.push(chars[i]);
                i += 1;
            }
            spans.push(Span::styled(num, base.fg(WARN)));
        } else if c.is_alphabetic() || c == '_' {
            let mut ident = String::new();
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                ident.push(chars[i]);
                i += 1;
            }
            let color = if is_keyword(&ident) {
                USER
            } else if chars.get(i) == Some(&'(') || chars.get(i) == Some(&'!') {
                TITLE
            } else {
                TEXT
            };
            spans.push(Span::styled(ident, base.fg(color)));
        } else {
            let mut other = String::new();
            while i < chars.len()
                && !chars[i].is_alphanumeric()
                && chars[i] != '_'
                && chars[i] != '"'
                && chars[i] != '\''
            {
                other.push(chars[i]);
                i += 1;
            }
            spans.push(Span::styled(other, base));
        }
    }

    if spans.is_empty() {
        spans.push(Span::styled("", base));
    }
    spans
}

fn is_keyword(ident: &str) -> bool {
    matches!(
        ident,
        "fn" | "let" | "True" | "False" | "None" | "is" | "with" | "lambda"
            | "try" | "except" | "finally" | "raise" | "pass" | "elif" | "del"
            | "global" | "nonlocal" | "assert" | "yield" | "break" | "continue"
            | "null" | "true" | "false" | "export" | "default" | "switch"
            | "mut"
            | "if"
            | "else"
            | "match"
            | "for"
            | "while"
            | "loop"
            | "return"
            | "pub"
            | "struct"
            | "impl"
            | "use"
            | "const"
            | "static"
            | "enum"
            | "trait"
            | "type"
            | "mod"
            | "in"
            | "as"
            | "ref"
            | "move"
            | "async"
            | "await"
            | "where"
            | "self"
            | "Self"
            | "true"
            | "false"
            | "None"
            | "Some"
            | "Ok"
            | "Err"
            | "and"
            | "or"
            | "not"
            | "def"
            | "class"
            | "import"
            | "from"
            | "function"
            | "var"
            | "new"
            | "this"
    )
}

fn parse_inline_markdown(text: &str) -> Vec<Span<'static>> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut current = String::new();
    let mut i = 0;

    while i < chars.len() {
        // Bold: **teks**
        if i + 1 < chars.len() && chars[i] == '*' && chars[i + 1] == '*' {
            if !current.is_empty() {
                spans.push(Span::styled(current.clone(), Style::default().fg(TEXT)));
                current.clear();
            }
            i += 2;
            let mut bold = String::new();
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '*') {
                bold.push(chars[i]);
                i += 1;
            }
            if i + 1 < chars.len() {
                i += 2;
            }
            spans.push(Span::styled(
                bold,
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
            ));
            continue;
        }

        // Inline code: `kode`
        if chars[i] == '`' {
            if !current.is_empty() {
                spans.push(Span::styled(current.clone(), Style::default().fg(TEXT)));
                current.clear();
            }
            i += 1;
            let mut code = String::new();
            while i < chars.len() && chars[i] != '`' {
                code.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                i += 1;
            }
            spans.push(Span::styled(
                format!(" {} ", code),
                Style::default().fg(WARN).bg(CODE_BG),
            ));
            continue;
        }

        current.push(chars[i]);
        i += 1;
    }

    if !current.is_empty() {
        spans.push(Span::styled(current, Style::default().fg(TEXT)));
    }
    if spans.is_empty() {
        spans.push(Span::raw(""));
    }
    spans
}

fn render_palette(app: &App, matches: &[&'static CommandDef], f: &mut Frame, area: Rect) {
    let block = Block::default()
        .title(Line::from(Span::styled(
            " Perintah (↑↓ pilih · Enter/Tab jalankan · Esc batal) ",
            Style::default().fg(TITLE).add_modifier(Modifier::BOLD),
        )))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(USER))
        .style(Style::default().bg(BG));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let idx = app.palette_index.min(matches.len().saturating_sub(1));
    let lines: Vec<Line> = matches
        .iter()
        .enumerate()
        .map(|(i, c)| {
            if i == idx {
                Line::from(vec![
                    Span::styled(
                        format!(" {:<11}", c.name),
                        Style::default()
                            .fg(USER)
                            .bg(CHIP_BG)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!(" {}", c.desc),
                        Style::default().fg(TEXT).bg(CHIP_BG),
                    ),
                ])
            } else {
                Line::from(vec![
                    Span::styled(format!(" {:<11}", c.name), Style::default().fg(TITLE)),
                    Span::styled(format!(" {}", c.desc), Style::default().fg(DIM)),
                ])
            }
        })
        .collect();

    let paragraph = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .style(Style::default().bg(BG));
    f.render_widget(paragraph, inner);
}

fn render_sidebar(app: &App, f: &mut Frame, area: Rect) {
    // Terminal pendek: rapatkan panel tanpa baris jarak agar semua isi tetap tampil.
    let (rows, sesi_i, konteks_i, model_i, tools_i) = if area.height >= 28 {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(6), // Sesi
                Constraint::Length(1),
                Constraint::Length(8), // Konteks
                Constraint::Length(1),
                Constraint::Length(5), // Model
                Constraint::Length(1),
                Constraint::Min(4), // Tool terakhir
            ])
            .split(area);
        (rows, 0, 2, 4, 6)
    } else {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(6), // Sesi
                Constraint::Length(8), // Konteks
                Constraint::Length(5), // Model
                Constraint::Min(3),    // Tool terakhir
            ])
            .split(area);
        (rows, 0, 1, 2, 3)
    };

    render_sesi(app, f, rows[sesi_i]);
    render_konteks(app, f, rows[konteks_i]);
    render_model(app, f, rows[model_i]);
    render_tools(app, f, rows[tools_i]);
}

fn kv_line(width: u16, label: &str, value: &str, value_style: Style) -> Line<'static> {
    let w = width as usize;
    let left = format!(" {}", label);
    let gap = 1usize;
    let max_val = w
        .saturating_sub(left.chars().count() + 1 + gap)
        .max(1);
    let value = fit(value, max_val);
    let right = format!("{} ", value);
    let pad = w
        .saturating_sub(left.chars().count() + right.chars().count())
        .max(gap);
    Line::from(vec![
        Span::styled(left, Style::default().fg(DIM)),
        Span::raw(" ".repeat(pad)),
        Span::styled(right, value_style),
    ])
}

fn legend_line(width: u16, color: Color, label: &str, value: String) -> Line<'static> {
    let w = width as usize;
    let left_len = 3 + label.chars().count();
    let right = format!("{} ", value);
    let pad = w.saturating_sub(left_len + right.chars().count());
    Line::from(vec![
        Span::styled(" ■ ", Style::default().fg(color)),
        Span::styled(label.to_string(), Style::default().fg(DIM)),
        Span::raw(" ".repeat(pad)),
        Span::styled(right, Style::default().fg(TEXT)),
    ])
}

fn render_sesi(app: &App, f: &mut Frame, area: Rect) {
    let block = panel_block(if app.streaming { "Sesi · live" } else { "Sesi" });
    let inner = block.inner(area);
    f.render_widget(block, area);

    let live = app.live_stats();
    let stats = &live;
    let cache_pct = if stats.input_tokens > 0 {
        stats.cache_tokens as f64 / stats.input_tokens as f64 * 100.0
    } else {
        0.0
    };
    let cache_color = if cache_pct >= 50.0 { ASSISTANT } else { TEXT };

    let lines = vec![
        kv_line(
            inner.width,
            "Token input",
            &format_thousands(stats.input_tokens),
            Style::default().fg(TITLE),
        ),
        kv_line(
            inner.width,
            "Token output",
            &format_thousands(stats.output_tokens),
            Style::default().fg(TITLE),
        ),
        kv_line(
            inner.width,
            "Cache hit",
            &format!("{:.1}%", cache_pct).replace('.', ","),
            Style::default().fg(cache_color),
        ),
        kv_line(
            inner.width,
            "Panggilan",
            &format_thousands(stats.call_count),
            Style::default().fg(WARN),
        ),
    ];
    f.render_widget(
        Paragraph::new(lines).style(Style::default().bg(BG)),
        inner,
    );
}

fn render_konteks(app: &App, f: &mut Frame, area: Rect) {
    let block = panel_block(if app.streaming { "Konteks · live" } else { "Konteks" });
    let inner = block.inner(area);
    f.render_widget(block, area);

    let ctx = app.config.effective_context();
    let base = if app.streaming {
        app.live_breakdown.as_ref().or(app.last_breakdown.as_ref())
    } else {
        app.last_breakdown.as_ref()
    };
    let (sys_t, tool_t, hist_t, res_t) = match base {
        Some(b) => {
            let live_out = if app.streaming && !app.call_usage_known {
                app.live_output_est as u32
            } else {
                0
            };
            (
                b.system_tokens,
                b.tool_tokens,
                b.history_tokens.saturating_add(live_out),
                b.tool_result_tokens,
            )
        }
        None => (0, 0, 0, 0),
    };
    let used = sys_t + tool_t + hist_t + res_t;
    let pct = if ctx > 0 {
        used as f64 / ctx as f64 * 100.0
    } else {
        0.0
    };

    let bar_w = inner.width.saturating_sub(2).max(4) as usize;
    let filled = if ctx > 0 {
        ((used as f64 / ctx as f64) * bar_w as f64).round() as usize
    } else {
        0
    }
    .min(bar_w);
    let vals = [sys_t, tool_t, hist_t, res_t];
    let mut segs = [0usize; 4];
    if used > 0 && filled > 0 {
        let mut assigned = 0usize;
        for i in 0..4 {
            segs[i] = (filled as f64 * vals[i] as f64 / used as f64).floor() as usize;
            assigned += segs[i];
        }
        let mut rem = filled.saturating_sub(assigned);
        let mut guard = 0;
        while rem > 0 && guard < 64 {
            for i in 0..4 {
                if rem == 0 {
                    break;
                }
                if vals[i] > 0 {
                    segs[i] += 1;
                    rem -= 1;
                }
            }
            guard += 1;
        }
    }
    let seg_colors = [USER, ASSISTANT, TITLE, WARN];
    let mut bar_spans = vec![Span::raw(" ")];
    for i in 0..4 {
        if segs[i] > 0 {
            bar_spans.push(Span::styled(
                "█".repeat(segs[i]),
                Style::default().fg(seg_colors[i]),
            ));
        }
    }
    let seg_sum: usize = segs.iter().sum();
    if seg_sum < bar_w {
        bar_spans.push(Span::styled(
            "░".repeat(bar_w - seg_sum),
            Style::default().fg(Color::Rgb(0x2a, 0x30, 0x42)),
        ));
    }
    bar_spans.push(Span::raw(" "));

    let lines = vec![
        Line::from(bar_spans),
        kv_line(
            inner.width,
            &format!("{} / {}", format_k(used), format_k(ctx)),
            &format!("{:.0}%", pct),
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        ),
        legend_line(inner.width, USER, "system", format_k(sys_t)),
        legend_line(inner.width, ASSISTANT, "tool", format_k(tool_t)),
        legend_line(inner.width, TITLE, "riwayat", format_k(hist_t)),
        legend_line(inner.width, WARN, "hasil tool", format_k(res_t)),
    ];
    f.render_widget(
        Paragraph::new(lines).style(Style::default().bg(BG)),
        inner,
    );
}

fn render_model(app: &App, f: &mut Frame, area: Rect) {
    let block = panel_block("Model");
    let inner = block.inner(area);
    f.render_widget(block, area);

    let lines = vec![
        kv_line(
            inner.width,
            "Routing",
            &app.status_model(),
            Style::default().fg(TEXT),
        ),
        kv_line(
            inner.width,
            "Utama",
            &app.config.main_model,
            Style::default().fg(SUCCESS),
        ),
        kv_line(
            inner.width,
            "Murah",
            &app.config.cheap_model,
            Style::default().fg(WARN),
        ),
    ];
    f.render_widget(
        Paragraph::new(lines).style(Style::default().bg(BG)),
        inner,
    );
}

fn render_tools(app: &App, f: &mut Frame, area: Rect) {
    let block = panel_block("Tool terakhir");
    let inner = block.inner(area);
    f.render_widget(block, area);

    let w = inner.width as usize;
    let max_rows = inner.height as usize;
    let mut rows: Vec<Line<'static>> = Vec::new();

    for tool in &app.running_tools {
        let secs = tool.started.elapsed().as_secs();
        let right = format!("{}s", secs);
        let left = format!(" … {}", tool.name);
        let pad = w.saturating_sub(left.chars().count() + right.chars().count() + 1);
        rows.push(Line::from(vec![
            Span::styled(" … ", Style::default().fg(WARN)),
            Span::styled(tool.name.clone(), Style::default().fg(TEXT)),
            Span::raw(" ".repeat(pad)),
            Span::styled(right, Style::default().fg(WARN)),
            Span::raw(" "),
        ]));
    }

    let completed = rows.len();
    if max_rows > completed && !app.tool_runs.is_empty() {
        let room = max_rows - completed;
        let start = app.tool_runs.len().saturating_sub(room);
        for (offset, run) in app.tool_runs[start..].iter().enumerate() {
            let abs_idx = start + offset;
            let count = app.tool_count(&run.name);
            let is_last_of_name = !app.tool_runs[abs_idx + 1..]
                .iter()
                .any(|r| r.name == run.name);
            let suffix = if count > 1 && is_last_of_name {
                format!(" ({}x)", count)
            } else {
                String::new()
            };
            let right = format!("{} ", format_duration(run.duration_ms));
            let left_len = 3 + run.name.chars().count() + suffix.chars().count();
            let pad = w.saturating_sub(left_len + right.chars().count());
            rows.push(Line::from(vec![
                Span::styled(" ✓ ", Style::default().fg(SUCCESS)),
                Span::styled(run.name.clone(), Style::default().fg(TEXT)),
                Span::styled(suffix, Style::default().fg(DIM)),
                Span::raw(" ".repeat(pad)),
                Span::styled(right, Style::default().fg(DIM)),
            ]));
        }
    }

    if rows.is_empty() {
        rows.push(Line::from(Span::styled(
            "  (belum ada)",
            Style::default().fg(DIM),
        )));
    }

    let paragraph = Paragraph::new(rows)
        .wrap(Wrap { trim: false })
        .style(Style::default().bg(BG));
    f.render_widget(paragraph, inner);
}

fn push_input_chunk(
    spans: &mut Vec<Span<'static>>,
    chunk: &str,
    abs_start: usize,
    cursor: usize,
    has_cursor: bool,
) {
    if chunk.is_empty() {
        return;
    }
    if !has_cursor || cursor < abs_start || cursor > abs_start + chunk.len() {
        spans.push(Span::styled(chunk.to_string(), Style::default().fg(TEXT)));
        return;
    }
    let rel = (cursor - abs_start).min(chunk.len());
    let before = &chunk[..rel];
    let after = &chunk[rel..];
    if !before.is_empty() {
        spans.push(Span::styled(before.to_string(), Style::default().fg(TEXT)));
    }
    if let Some(ch) = after.chars().next() {
        let len = ch.len_utf8();
        spans.push(Span::styled(
            ch.to_string(),
            Style::default()
                .fg(BG)
                .bg(USER)
                .add_modifier(Modifier::BOLD),
        ));
        let rest = &after[len..];
        if !rest.is_empty() {
            spans.push(Span::styled(rest.to_string(), Style::default().fg(TEXT)));
        }
    }
}

fn render_input(app: &App, f: &mut Frame, area: Rect) {
    let block = Block::default()
        .title(Line::from(Span::styled(
            " Pesan ",
            Style::default().fg(TITLE).add_modifier(Modifier::BOLD),
        )))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(TITLE))
        .style(Style::default().bg(BG));
    let inner = block.inner(area);
    f.render_widget(block, area);

    let mut lines: Vec<Line> = Vec::new();
    if let Some((name, req)) = &app.pending_approval {
        lines.push(Line::from(vec![
            Span::styled("⚠ Izin tool ", Style::default().fg(WARN).add_modifier(Modifier::BOLD)),
            Span::styled(name.clone(), Style::default().fg(TITLE).add_modifier(Modifier::BOLD)),
            Span::styled(" akan dijalankan", Style::default().fg(TEXT)),
        ]));
        let compact = req.split_whitespace().collect::<Vec<_>>().join(" ");
        let hint = "[y] Izinkan  [n] Tolak";
        let room = (inner.width as usize).saturating_sub(hint.chars().count() + 3);
        lines.push(Line::from(vec![
            Span::styled("[y]", Style::default().fg(SUCCESS).add_modifier(Modifier::BOLD)),
            Span::styled(" Izinkan  ", Style::default().fg(TEXT)),
            Span::styled("[n]", Style::default().fg(ERROR).add_modifier(Modifier::BOLD)),
            Span::styled(" Tolak  ", Style::default().fg(TEXT)),
            Span::styled(fit(&compact, room), Style::default().fg(DIM)),
        ]));
        let paragraph = Paragraph::new(lines).style(Style::default().bg(BG));
        f.render_widget(paragraph, inner);
        return;
    }
    if app.input.is_empty() {
        lines.push(Line::from(vec![
            Span::styled(
                "› ",
                Style::default().fg(USER).add_modifier(Modifier::BOLD),
            ),
            Span::styled("Ketik pesan…", Style::default().fg(DIM)),
        ]));
    } else {
        let cursor = app.input_cursor.min(app.input.len());
        let parts: Vec<&str> = app.input.split('\n').collect();
        let mut offset = 0usize;
        let mut cursor_line = 0usize;
        for (i, part) in parts.iter().enumerate() {
            let line_start = offset;
            let line_end = line_start + part.len();
            let mut spans = Vec::new();
            if i == 0 {
                spans.push(Span::styled(
                    "› ",
                    Style::default().fg(USER).add_modifier(Modifier::BOLD),
                ));
            } else {
                spans.push(Span::raw("  "));
            }
            let has_cursor = cursor >= line_start && cursor <= line_end;
            if has_cursor {
                cursor_line = i;
            }
            // Pecah baris berdasarkan token paste agar token tampil pink.
            let mut tokens: Vec<(usize, usize, String)> = Vec::new();
            for key in app.pastes.keys().chain(app.pending_images.keys()) {
                let mut from = 0usize;
                while let Some(pos) = part[from..].find(key.as_str()) {
                    let start = from + pos;
                    let end = start + key.len();
                    tokens.push((start, end, key.clone()));
                    from = end;
                }
            }
            tokens.sort_by_key(|(st, _, _)| *st);
            let mut pos = 0usize;
            for (ts, te, key) in tokens {
                if ts < pos {
                    continue;
                }
                if ts > pos {
                    push_input_chunk(
                        &mut spans,
                        &part[pos..ts],
                        line_start + pos,
                        cursor,
                        has_cursor,
                    );
                }
                let abs_start = line_start + ts;
                let abs_end = line_start + te;
                let on_cursor = has_cursor && cursor >= abs_start && cursor <= abs_end;
                let style = if on_cursor {
                    Style::default()
                        .fg(BG)
                        .bg(PINK)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(PINK).add_modifier(Modifier::BOLD)
                };
                let _ = key;
                spans.push(Span::styled(part[ts..te].to_string(), style));
                pos = te;
            }
            if pos < part.len() {
                push_input_chunk(
                    &mut spans,
                    &part[pos..],
                    line_start + pos,
                    cursor,
                    has_cursor,
                );
            }
            if has_cursor && cursor == line_end {
                spans.push(Span::styled(
                    "▌",
                    Style::default().fg(USER).add_modifier(Modifier::BOLD),
                ));
            }
            lines.push(Line::from(spans));
            offset = line_end + 1;
        }
        // Jaga baris kursor tetap terlihat saat input multi-baris panjang.
        let visible = inner.height as usize;
        if lines.len() > visible && visible > 0 {
            let start = (cursor_line + 1).saturating_sub(visible);
            lines.drain(0..start);
        }
        let paragraph = Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .style(Style::default().bg(BG));
        f.render_widget(paragraph, inner);
        return;
    }

    let visible = inner.height as usize;
    if lines.len() > visible && visible > 0 {
        let start = lines.len() - visible;
        lines.drain(0..start);
    }

    let paragraph = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .style(Style::default().bg(BG));
    f.render_widget(paragraph, inner);
}

fn render_footer(f: &mut Frame, area: Rect) {
    let key_style = Style::default()
        .bg(CHIP_BG)
        .fg(TEXT)
        .add_modifier(Modifier::BOLD);
    let label_style = Style::default().fg(DIM);

    let mut spans = vec![Span::raw(" ")];
    let hints = [
        ("Enter", "kirim"),
        ("Shift+Enter", "baris baru"),
        ("Ctrl+K", "perintah"),
        ("←→", "kursor"),
        ("Tab", "pilih"),
        ("Ctrl+T", "tool buka/tutup"),
        ("/help", "bantuan"),
    ];
    for (key, label) in hints {
        spans.push(Span::styled(format!(" {} ", key), key_style));
        spans.push(Span::styled(format!(" {}   ", label), label_style));
    }
    f.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(BG)),
        area,
    );
}

fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn spinner_frame() -> &'static str {
    const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    FRAMES[((now_millis() / 90) % FRAMES.len() as u128) as usize]
}

fn blink_on() -> bool {
    (now_millis() / 500) % 2 == 0
}

fn fit(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else if max <= 1 {
        "…".to_string()
    } else {
        let mut out: String = s.chars().take(max - 1).collect();
        out.push('…');
        out
    }
}

fn format_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    let bytes = digits.as_bytes();
    for (i, ch) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(*ch as char);
    }
    out
}

fn format_k(n: u32) -> String {
    if n == 0 {
        "0".to_string()
    } else {
        format!("{:.1}K", n as f64 / 1000.0).replace('.', ",")
    }
}

fn format_duration(ms: u64) -> String {
    format!("{:.1}s", ms as f64 / 1000.0).replace('.', ",")
}
