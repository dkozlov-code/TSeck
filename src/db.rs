use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};

use crate::document::ParsedDocument;
use crate::llm::{PromptSettings, direction_system_prompt};
use crate::model::{
    AnalysisReport, ConnectorSettings, Direction, DocumentInfo, DocumentRecord, LlmProvider,
    TeamMember,
};
use crate::theme::ThemeId;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS members (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    role TEXT NOT NULL,
    stack TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS documents (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    source_path TEXT NOT NULL,
    format TEXT NOT NULL,
    markdown TEXT NOT NULL,
    blocks_json TEXT NOT NULL,
    block_count INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS analyses (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    document_id INTEGER NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    report_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_analyses_document ON analyses(document_id, id DESC);
"#;

/// SQLite-backed local storage. Connections are opened per operation so the
/// store can be shared between the GPUI thread and background workers.
#[derive(Debug, Clone)]
pub struct Store {
    path: PathBuf,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| {
                format!("не удалось создать каталог {}: {error}", parent.display())
            })?;
        }
        let store = Self { path };
        let conn = store.connect()?;
        conn.execute_batch(SCHEMA)
            .map_err(|error| format!("не удалось подготовить локальное хранилище: {error}"))?;
        Ok(store)
    }

    pub fn default_path() -> PathBuf {
        if let Some(path) = std::env::var_os("TSCEK_DB") {
            return PathBuf::from(path);
        }
        let base = if let Some(dir) = std::env::var_os("TSCEK_DATA_DIR") {
            PathBuf::from(dir)
        } else if cfg!(target_os = "macos") {
            home_dir()
                .join("Library")
                .join("Application Support")
                .join("TSeck")
        } else if cfg!(target_os = "windows") {
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home_dir().join("AppData").join("Roaming"))
                .join("TSeck")
        } else {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home_dir().join(".local").join("share"))
                .join("TSeck")
        };
        base.join("tseck.db")
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn connect(&self) -> Result<Connection, String> {
        let conn = Connection::open(&self.path)
            .map_err(|error| format!("не удалось открыть локальное хранилище: {error}"))?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|error| format!("не удалось настроить локальное хранилище: {error}"))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(|error| format!("не удалось настроить локальное хранилище: {error}"))?;
        Ok(conn)
    }

    // ------------------------------------------------------------------ team

    pub fn list_members(&self) -> Result<Vec<TeamMember>, String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare("SELECT id, role, stack FROM members ORDER BY id")
            .map_err(db_error)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(TeamMember {
                    id: row.get(0)?,
                    role: row.get(1)?,
                    stack: row.get(2)?,
                })
            })
            .map_err(db_error)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db_error)
    }

    pub fn add_member(&self, role: &str, stack: &str) -> Result<TeamMember, String> {
        let role = role.trim();
        let stack = stack.trim();
        if role.is_empty() {
            return Err("укажите должность участника команды".to_string());
        }
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO members (role, stack, created_at) VALUES (?1, ?2, ?3)",
            params![role, stack, now_iso()],
        )
        .map_err(db_error)?;
        Ok(TeamMember {
            id: conn.last_insert_rowid(),
            role: role.to_string(),
            stack: stack.to_string(),
        })
    }

    pub fn update_member(&self, id: i64, role: &str, stack: &str) -> Result<(), String> {
        let role = role.trim();
        let stack = stack.trim();
        if role.is_empty() {
            return Err("укажите должность участника команды".to_string());
        }
        let conn = self.connect()?;
        let changed = conn
            .execute(
                "UPDATE members SET role = ?1, stack = ?2 WHERE id = ?3",
                params![role, stack, id],
            )
            .map_err(db_error)?;
        if changed == 0 {
            return Err("участник команды не найден".to_string());
        }
        Ok(())
    }

    pub fn delete_member(&self, id: i64) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute("DELETE FROM members WHERE id = ?1", params![id])
            .map_err(db_error)?;
        Ok(())
    }

    // -------------------------------------------------------------- settings

    pub fn load_settings(&self) -> Result<ConnectorSettings, String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare("SELECT key, value FROM settings")
            .map_err(db_error)?;
        let mut settings = ConnectorSettings::default();
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(db_error)?;
        for row in rows {
            let (key, value) = row.map_err(db_error)?;
            match key.as_str() {
                "provider" => {
                    if let Some(provider) = LlmProvider::from_key(&value) {
                        settings.provider = provider;
                    }
                }
                "openai_base_url" => settings.openai_base_url = value,
                "openai_model" => settings.openai_model = value,
                "openai_api_key" => settings.openai_api_key = value,
                "opencode_model" => settings.opencode_model = value,
                "chatgpt_model" => settings.chatgpt_model = value,
                _ => {}
            }
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &ConnectorSettings) -> Result<(), String> {
        let mut conn = self.connect()?;
        let tx = conn.transaction().map_err(db_error)?;
        let entries = [
            ("provider", settings.provider.key().to_string()),
            (
                "openai_base_url",
                settings.openai_base_url.trim().to_string(),
            ),
            ("openai_model", settings.openai_model.trim().to_string()),
            ("openai_api_key", settings.openai_api_key.trim().to_string()),
            ("opencode_model", settings.opencode_model.trim().to_string()),
            ("chatgpt_model", settings.chatgpt_model.trim().to_string()),
        ];
        for (key, value) in entries {
            tx.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )
            .map_err(db_error)?;
        }
        tx.commit().map_err(db_error)
    }

    pub fn load_prompt_settings(&self) -> Result<PromptSettings, String> {
        let conn = self.connect()?;
        let mut prompts = PromptSettings::default();
        for direction in Direction::ALL {
            let key = format!("prompt_{}", direction.key());
            let value: Option<String> = conn
                .query_row(
                    "SELECT value FROM settings WHERE key = ?1",
                    params![key],
                    |row| row.get(0),
                )
                .optional()
                .map_err(db_error)?;
            if let Some(value) = value
                && !value.trim().is_empty()
            {
                prompts.set(direction, value);
            }
        }
        Ok(prompts)
    }

    pub fn save_prompt_settings(&self, prompts: &PromptSettings) -> Result<(), String> {
        prompts.validate()?;
        let mut conn = self.connect()?;
        let tx = conn.transaction().map_err(db_error)?;
        for direction in Direction::ALL {
            let key = format!("prompt_{}", direction.key());
            let value = prompts.get(direction);
            if value.trim() == direction_system_prompt(direction).trim() {
                tx.execute("DELETE FROM settings WHERE key = ?1", params![key])
                    .map_err(db_error)?;
            } else {
                tx.execute(
                    "INSERT INTO settings (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                    params![key, value],
                )
                .map_err(db_error)?;
            }
        }
        tx.commit().map_err(db_error)
    }

    /// Whether the user has completed the LLM onboarding at least once.
    pub fn load_llm_ready(&self) -> Result<bool, String> {
        let conn = self.connect()?;
        let value: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'llm_ready'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_error)?;
        Ok(value.as_deref() == Some("1"))
    }

    pub fn mark_llm_ready(&self) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('llm_ready', '1')
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [],
        )
        .map_err(db_error)?;
        Ok(())
    }

    pub fn load_theme(&self) -> Result<ThemeId, String> {
        let conn = self.connect()?;
        let value: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'theme'",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_error)?;
        Ok(value
            .as_deref()
            .and_then(ThemeId::from_key)
            .unwrap_or_default())
    }

    pub fn save_theme(&self, theme: ThemeId) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('theme', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![theme.key()],
        )
        .map_err(db_error)?;
        Ok(())
    }

    // -------------------------------------------------------------- documents

    pub fn insert_document(&self, parsed: &ParsedDocument) -> Result<DocumentRecord, String> {
        let blocks_json = serde_json::to_string(&parsed.blocks)
            .map_err(|error| format!("сериализация блоков: {error}"))?;
        let created_at = now_iso();
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO documents (name, source_path, format, markdown, blocks_json, block_count, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                parsed.name,
                parsed.source_path,
                parsed.format,
                parsed.markdown,
                blocks_json,
                parsed.blocks.len() as i64,
                created_at
            ],
        )
        .map_err(db_error)?;
        Ok(DocumentRecord {
            id: conn.last_insert_rowid(),
            name: parsed.name.clone(),
            source_path: parsed.source_path.clone(),
            format: parsed.format.clone(),
            markdown: parsed.markdown.clone(),
            blocks: parsed.blocks.clone(),
            created_at,
        })
    }

    pub fn list_documents(&self) -> Result<Vec<DocumentInfo>, String> {
        let conn = self.connect()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, name, source_path, format, block_count, created_at
                 FROM documents ORDER BY id DESC",
            )
            .map_err(db_error)?;
        let rows = stmt
            .query_map([], |row| {
                Ok(DocumentInfo {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    source_path: row.get(2)?,
                    format: row.get(3)?,
                    block_count: row.get::<_, i64>(4)? as usize,
                    created_at: row.get(5)?,
                })
            })
            .map_err(db_error)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db_error)
    }

    pub fn get_document(&self, id: i64) -> Result<Option<DocumentRecord>, String> {
        let conn = self.connect()?;
        let row = conn
            .query_row(
                "SELECT id, name, source_path, format, markdown, blocks_json, created_at
                 FROM documents WHERE id = ?1",
                params![id],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()
            .map_err(db_error)?;
        let Some((id, name, source_path, format, markdown, blocks_json, created_at)) = row else {
            return Ok(None);
        };
        let blocks = serde_json::from_str(&blocks_json)
            .map_err(|error| format!("не удалось прочитать блоки документа: {error}"))?;
        Ok(Some(DocumentRecord {
            id,
            name,
            source_path,
            format,
            markdown,
            blocks,
            created_at,
        }))
    }

    pub fn delete_document(&self, id: i64) -> Result<(), String> {
        let conn = self.connect()?;
        conn.execute("DELETE FROM documents WHERE id = ?1", params![id])
            .map_err(db_error)?;
        Ok(())
    }

    // --------------------------------------------------------------- analyses

    pub fn save_analysis(&self, report: &AnalysisReport) -> Result<i64, String> {
        let report_json = serde_json::to_string(report)
            .map_err(|error| format!("сериализация отчёта: {error}"))?;
        let conn = self.connect()?;
        conn.execute(
            "INSERT INTO analyses (document_id, report_json, created_at) VALUES (?1, ?2, ?3)",
            params![report.document_id, report_json, now_iso()],
        )
        .map_err(db_error)?;
        Ok(conn.last_insert_rowid())
    }

    pub fn latest_analysis(&self) -> Result<Option<AnalysisReport>, String> {
        let conn = self.connect()?;
        let json: Option<String> = conn
            .query_row(
                "SELECT report_json FROM analyses ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_error)?;
        parse_current_report(json)
    }

    pub fn latest_analysis_for_document(
        &self,
        document_id: i64,
    ) -> Result<Option<AnalysisReport>, String> {
        let conn = self.connect()?;
        let json: Option<String> = conn
            .query_row(
                "SELECT report_json FROM analyses WHERE document_id = ?1 ORDER BY id DESC LIMIT 1",
                params![document_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(db_error)?;
        parse_current_report(json)
    }
}

/// Decode a stored report, hiding legacy heuristic-only reports (`used_llm = false`)
/// so the UI never shows base estimates from the removed fallback mode.
fn parse_current_report(json: Option<String>) -> Result<Option<AnalysisReport>, String> {
    match json {
        Some(json) => {
            let report: AnalysisReport = serde_json::from_str(&json)
                .map_err(|error| format!("не удалось прочитать сохранённый отчёт: {error}"))?;
            if report.used_llm {
                Ok(Some(report))
            } else {
                Ok(None)
            }
        }
        None => Ok(None),
    }
}

pub fn now_iso() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_string())
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn db_error(error: rusqlite::Error) -> String {
    format!("ошибка локального хранилища: {error}")
}
