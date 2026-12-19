use rusqlite::{Connection, params, Result};
use std::path::Path;

/// Database SQLite untuk sesi dan memori jangka panjang
pub struct Database {
    conn: Connection,
}

#[derive(Debug, Clone)]
pub struct SessionRow {
    pub id: i64,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub messages: String, // JSON array of messages
}

#[derive(Debug, Clone)]
pub struct MemoryFact {
    pub id: i64,
    pub fact: String,
    pub relevance: f32,
    pub created_at: String,
    pub last_used: String,
}

impl Database {
    pub fn new(path: &Path) -> Self {
        let conn = Connection::open(path).expect("Gagal membuka database");
        let db = Self { conn };
        db.init().expect("Gagal inisialisasi database");
        db
    }

    fn init(&self) -> Result<()> {
        // Tabel sesi
        self.conn.execute(
            "CREATE TABLE IF NOT EXISTS sessions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                messages TEXT NOT NULL DEFAULT '[]'
            )",
            [],
        )?;

        // Tabel memori jangka panjang
        self.conn.execute(
            "CREATE TABLE IF NOT EXISTS memory_facts (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                fact TEXT NOT NULL,
                relevance REAL NOT NULL DEFAULT 0.0,
                created_at TEXT NOT NULL,
                last_used TEXT NOT NULL
            )",
            [],
        )?;

        // Tabel statistik token
        self.conn.execute(
            "CREATE TABLE IF NOT EXISTS token_stats (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id INTEGER,
                input_tokens INTEGER NOT NULL DEFAULT 0,
                output_tokens INTEGER NOT NULL DEFAULT 0,
                cache_tokens INTEGER NOT NULL DEFAULT 0,
                call_count INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            )",
            [],
        )?;

        Ok(())
    }

    /// Simpan sesi (update bila nama sudah ada, agar tidak menumpuk duplikat).
    pub fn save_session(&self, name: &str, messages: &str) -> Result<i64> {
        if let Some(existing) = self.load_session(name)? {
            self.update_session(existing.id, messages)?;
            return Ok(existing.id);
        }
        let now = chrono_now();
        self.conn.execute(
            "INSERT INTO sessions (name, created_at, updated_at, messages) VALUES (?1, ?2, ?3, ?4)",
            params![name, now, now, messages],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Update sesi
    pub fn update_session(&self, id: i64, messages: &str) -> Result<()> {
        let now = chrono_now();
        self.conn.execute(
            "UPDATE sessions SET messages = ?1, updated_at = ?2 WHERE id = ?3",
            params![messages, now, id],
        )?;
        Ok(())
    }

    /// Muat sesi berdasarkan nama
    pub fn load_session(&self, name: &str) -> Result<Option<SessionRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, created_at, updated_at, messages FROM sessions WHERE name = ?1 ORDER BY updated_at DESC LIMIT 1",
        )?;
        let row = stmt.query_row(params![name], |row| {
            Ok(SessionRow {
                id: row.get(0)?,
                name: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
                messages: row.get(4)?,
            })
        });
        match row {
            Ok(s) => Ok(Some(s)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// List semua sesi
    pub fn list_sessions(&self) -> Result<Vec<SessionRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, created_at, updated_at, messages FROM sessions ORDER BY updated_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(SessionRow {
                id: row.get(0)?,
                name: row.get(1)?,
                created_at: row.get(2)?,
                updated_at: row.get(3)?,
                messages: row.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// Simpan fakta ke memori jangka panjang
    pub fn save_fact(&self, fact: &str, relevance: f32) -> Result<i64> {
        let now = chrono_now();
        self.conn.execute(
            "INSERT INTO memory_facts (fact, relevance, created_at, last_used) VALUES (?1, ?2, ?3, ?4)",
            params![fact, relevance, now, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Ambil top-k fakta relevan (sederhana berdasarkan relevance)
    pub fn get_relevant_facts(&self, limit: usize) -> Result<Vec<MemoryFact>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, fact, relevance, created_at, last_used FROM memory_facts ORDER BY relevance DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(MemoryFact {
                id: row.get(0)?,
                fact: row.get(1)?,
                relevance: row.get(2)?,
                created_at: row.get(3)?,
                last_used: row.get(4)?,
            })
        })?;
        rows.collect()
    }

    /// Simpan statistik token
    pub fn save_token_stats(
        &self,
        session_id: Option<i64>,
        input: u64,
        output: u64,
        cache: u64,
        calls: u64,
    ) -> Result<()> {
        let now = chrono_now();
        self.conn.execute(
            "INSERT INTO token_stats (session_id, input_tokens, output_tokens, cache_tokens, call_count, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![session_id, input as i64, output as i64, cache as i64, calls as i64, now],
        )?;
        Ok(())
    }
}

/// Timestamp sederhana (tanpa dependency chrono penuh)
fn chrono_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{}", secs)
}