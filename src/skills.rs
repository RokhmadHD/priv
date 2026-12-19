use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub category: String,
    pub path: String,
}

/// Pindai direktori skills secara rekursif mencari file SKILL.md.
pub fn load_all(dir: &str) -> Vec<Skill> {
    let root = PathBuf::from(dir);
    let mut files = Vec::new();
    collect_skill_files(&root, 0, &mut files);
    let mut skills: Vec<Skill> = files
        .into_iter()
        .filter_map(|p| parse_skill(&root, &p))
        .collect();
    skills.sort_by(|a, b| a.name.cmp(&b.name));
    skills
}

fn collect_skill_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 6 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            // Lewati folder tersembunyi dan .git.
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if name.starts_with('.') {
                    continue;
                }
            }
            collect_skill_files(&path, depth + 1, out);
        } else if path.file_name().and_then(|n| n.to_str()) == Some("SKILL.md") {
            out.push(path);
        }
    }
}

fn parse_skill(root: &Path, path: &Path) -> Option<Skill> {
    let text = fs::read_to_string(path).ok()?;
    let rel = path.strip_prefix(root).unwrap_or(path);
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    // Format tipikal: agent-skills/<kategori>/<nama>/SKILL.md
    let dir_name = parts
        .len()
        .checked_sub(2)
        .map(|i| parts[i].clone())
        .unwrap_or_else(|| "skills".to_string());
    let category = if parts.len() >= 4 && parts[0] == "agent-skills" {
        parts[1].clone()
    } else if parts.len() >= 3 {
        parts[0].clone()
    } else {
        "umum".to_string()
    };

    let mut name = dir_name;
    let mut description = String::new();
    let lines: Vec<&str> = text.lines().collect();
    if lines.first().map(|l| l.trim()) == Some("---") {
        let mut key = String::new();
        for line in lines.iter().skip(1) {
            let trimmed = line.trim();
            if trimmed == "---" {
                break;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                if !line.starts_with(' ') && !line.starts_with('\t') {
                    key = k.trim().to_string();
                    let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
                    match key.as_str() {
                        "name" if !val.is_empty() => name = val,
                        "description" => description = val,
                        _ => {}
                    }
                    continue;
                }
            }
            // Lanjutan nilai multi-baris (indentasi).
            if !key.is_empty() && (line.starts_with(' ') || line.starts_with('\t')) {
                let cont = trimmed.trim_matches('"').trim_matches('\'');
                if key == "description" {
                    if !description.is_empty() {
                        description.push(' ');
                    }
                    description.push_str(cont);
                }
            }
        }
    }
    if description.trim().is_empty() {
        // Fallback: paragraf pertama setelah frontmatter.
        let body = text
            .lines()
            .skip_while(|l| l.trim() == "---")
            .skip(1)
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .trim();
        description = body.to_string();
    }
    Some(Skill {
        name,
        description: description.trim().to_string(),
        category,
        path: path.display().to_string(),
    })
}

fn synonyms(token: &str) -> &'static [&'static str] {
    match token {
        "ngoding" | "coding" | "code" | "kode" => &[
            "code", "coding", "build", "implement", "program", "script", "function", "debug",
            "refactor", "review",
        ],
        "bikin" | "buat" | "membuat" | "create" | "make" => &[
            "build", "create", "implement", "add", "setup", "scaffold", "generate",
        ],
        "web" | "website" | "situs" | "landing" | "page" => &[
            "website", "web", "landing", "page", "html", "css", "ui", "frontend", "design",
        ],
        "app" | "aplikasi" | "ui" => &["ui", "app", "interface", "design", "layout", "component"],
        "animasi" | "animation" | "animate" => &["animation", "animate", "motion", "transition", "scroll"],
        "3d" | "threejs" | "three" | "webgl" => &["three.js", "threejs", "webgl", "3d", "shader"],
        "game" => &["game", "three.js", "enemy", "combat", "camera", "player"],
        "desain" | "design" => &["design", "ui", "layout", "style", "system", "palette", "typography"],
        "gambar" | "image" | "foto" => &["image", "artwork", "png", "sprite", "illustration", "avatar"],
        "test" | "testing" => &["test", "verify", "audit", "score", "check", "playwright"],
        "deploy" | "publish" | "ship" => &["publish", "deploy", "github", "release", "ship", "commit"],
        "fix" | "perbaiki" | "debug" | "error" => &["debug", "fix", "audit", "defect", "verify"],
        _ => &[],
    }
}

const STOPWORDS: &[&str] = &[
    "yang", "dan", "di", "ke", "dari", "untuk", "dengan", "pada", "ini", "itu", "atau", "juga",
    "aku", "saya", "kamu", "kita", "bang", "dong", "ya", "gak", "ga", "nggak", "tidak", "mau",
    "bisa", "tolong", "coba", "gimana", "bagaimana", "apa", "itu", "ada", "agar", "biar", "sama",
    "the", "and", "for", "with", "when", "use", "using", "your", "you", "that", "this", "into",
    "from", "are", "can", "will", "not", "but", "its", "it's", "has", "have", "how", "what",
    "make", "made", "want", "need", "please", "simple", "sederhana",
];

fn tokens_of(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    lower
        .split(|c: char| !c.is_alphanumeric() && c != '-' && c != '.' && c != '+')
        .map(|s| s.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|t| t.len() >= 3 && !STOPWORDS.contains(&t.as_str()))
        .collect()
}

fn score_skill(skill: &Skill, query_tokens: &[String]) -> i32 {
    let hay_name = skill.name.to_lowercase();
    let hay_desc = skill.description.to_lowercase();
    let hay_cat = skill.category.to_lowercase();
    let mut score = 0;
    for token in query_tokens {
        let mut variants: Vec<String> = vec![token.clone()];
        for syn in synonyms(token) {
            variants.push(syn.to_string());
        }
        for v in variants {
            if v.len() < 3 {
                continue;
            }
            if hay_name.contains(&v) {
                score += 6;
            }
            if hay_desc.contains(&v) {
                score += 3;
            }
            if hay_cat.contains(&v) {
                score += 2;
            }
        }
    }
    score
}

fn looks_like_coding(query_tokens: &[String]) -> bool {
    const HINTS: &[&str] = &[
        "ngoding", "coding", "code", "kode", "program", "script", "website", "web", "app",
        "aplikasi", "vite", "vitejs", "react", "vue", "svelte", "next", "nextjs", "node",
        "npm", "bun", "deno", "rust", "cargo", "python", "html", "css", "javascript",
        "typescript", "tailwind", "frontend", "backend", "api", "database", "sql", "git",
        "component", "komponen", "fungsi", "function", "debug", "error", "refactor", "project",
        "proyek", "build", "deploy", "landing", "ui", "layout", "website",
    ];
    query_tokens.iter().any(|t| HINTS.contains(&t.as_str()))
}

/// Pilih skill paling relevan untuk pesan pengguna.
/// Mengembalikan maksimal `max` skill; untuk tugas ngoding ada fallback skill inti
/// agar model tetap memakai panduan kerja yang relevan meski kata kuncinya umum.
pub fn select_relevant(skills: &[Skill], query: &str, max: usize) -> Vec<Skill> {
    if skills.is_empty() || max == 0 {
        return Vec::new();
    }
    let query_tokens = tokens_of(query);
    if query_tokens.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(i32, &Skill)> = skills
        .iter()
        .map(|s| (score_skill(s, &query_tokens), s))
        .filter(|(sc, _)| *sc >= 3)
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    let mut out: Vec<Skill> = scored.into_iter().take(max).map(|(_, s)| s.clone()).collect();

    if out.is_empty() && looks_like_coding(&query_tokens) {
        const FALLBACKS: &[&str] = &[
            "no-ai-design-slop",
            "iterate-until-verified",
            "workflow-progress-screenshots",
        ];
        for fb in FALLBACKS {
            if out.len() >= max {
                break;
            }
            if let Some(s) = skills.iter().find(|s| s.name == *fb) {
                if !out.iter().any(|o| o.name == s.name) {
                    out.push(s.clone());
                }
            }
        }
    }
    // Hindari duplikat nama.
    let mut seen = HashSet::new();
    out.retain(|s| seen.insert(s.name.clone()));
    out
}

/// Ringkasan jumlah skill per kategori untuk system prompt.
pub fn category_summary(skills: &[Skill]) -> String {
    let mut map: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for s in skills {
        *map.entry(s.category.as_str()).or_insert(0) += 1;
    }
    map.into_iter()
        .map(|(k, v)| format!("{} ({})", k, v))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Bagian system prompt berisi skill relevan + instruksi membacanya.
pub fn prompt_section(dir: &str, skills: &[Skill], relevant: &[Skill]) -> String {
    if skills.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "\n\nSkills: tersedia {} skill di {} (kategori: {}).",
        skills.len(),
        dir,
        category_summary(skills)
    );
    if relevant.is_empty() {
        out.push_str(
            " Jika tugas pengguna cocok dengan skill yang ada, baca file SKILL.md-nya dengan fs_read_file sebelum mulai bekerja.",
        );
        return out;
    }
    out.push_str(
        "\nSkill yang relevan untuk pesan ini:\n",
    );
    for s in relevant {
        let desc: String = s.description.chars().take(320).collect();
        out.push_str(&format!(
            "- {} [{}]: {} — file: {}\n",
            s.name, s.category, desc, s.path
        ));
    }
    out.push_str(
        "WAJIB: sebelum menulis kode/desain atau menjawab tugas yang cocok, panggil fs_read_file untuk membaca file SKILL.md di atas, ikuti panduannya, lalu sebutkan singkat skill yang dipakai. Jangan mengklaim sudah membaca skill tanpa membacanya.",
    );
    out
}

pub fn list_text(dir: &str, skills: &[Skill]) -> String {
    if skills.is_empty() {
        return format!("Tidak ada skill ditemukan di {}.", dir);
    }
    let mut by_cat: std::collections::BTreeMap<&str, Vec<&Skill>> = std::collections::BTreeMap::new();
    for s in skills {
        by_cat.entry(s.category.as_str()).or_default().push(s);
    }
    let mut out = format!("{} skill di {}:", skills.len(), dir);
    for (cat, items) in by_cat {
        let names: Vec<&str> = items.iter().map(|s| s.name.as_str()).collect();
        out.push_str(&format!("\n{} ({}): {}", cat, items.len(), names.join(", ")));
    }
    out
}
