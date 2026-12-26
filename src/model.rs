use serde::{Deserialize, Serialize};

/// Work direction used for hours aggregation and routing to system prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Frontend,
    Backend,
    DevOps,
    Qa,
    Analytics,
}

impl Direction {
    pub const ALL: [Direction; 5] = [
        Direction::Frontend,
        Direction::Backend,
        Direction::DevOps,
        Direction::Qa,
        Direction::Analytics,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Direction::Frontend => "frontend",
            Direction::Backend => "backend",
            Direction::DevOps => "devops",
            Direction::Qa => "qa",
            Direction::Analytics => "analytics",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Direction::Frontend => "Frontend",
            Direction::Backend => "Backend",
            Direction::DevOps => "DevOps",
            Direction::Qa => "QA",
            Direction::Analytics => "Аналитика",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|direction| direction.key() == key)
    }

    /// Keywords that identify requirements for this direction.
    pub fn requirement_keywords(self) -> &'static [&'static str] {
        match self {
            Direction::Frontend => &[
                "frontend",
                "front-end",
                "фронтенд",
                "интерфейс",
                "верстк",
                "вёрстк",
                "react",
                "vue",
                "angular",
                "typescript",
                "javascript",
                "css",
                "html",
                "ui",
                "ux",
                "клиентск",
                "браузер",
                "android",
                "ios",
                "мобильн",
                "figma",
                "доступност",
                "адаптивн",
            ],
            Direction::Backend => &[
                "backend",
                "back-end",
                "бэкенд",
                "сервер",
                "api",
                "rest",
                "graphql",
                "база данных",
                "базы данных",
                "бд",
                "sql",
                "postgres",
                "микросервис",
                "python",
                "java",
                "golang",
                " rust",
                "node.js",
                "очеред",
                "kafka",
                "интеграц",
                "авторизац",
                "аутентификац",
                "хранени",
                "обработк",
            ],
            Direction::DevOps => &[
                "devops",
                "ci/cd",
                "docker",
                "контейнер",
                "kubernetes",
                "k8s",
                "облак",
                "инфраструктур",
                "мониторинг",
                "логирован",
                "sre",
                "развертыван",
                "развёртыван",
                "кластер",
                "terraform",
                "ansible",
                "helm",
                "резервн",
                "балансировк",
                "отказоустойчив",
                "безопасност",
                "шифрован",
            ],
            Direction::Qa => &[
                "тестирован",
                "тестировщ",
                "qa",
                "автотест",
                "тест-кейс",
                "приемочн",
                "приёмочн",
                "pytest",
                "selenium",
                "playwright",
                "junit",
                "нагрузочн",
                "регресс",
                "дефект",
                "качество",
                "приемк",
                "приёмк",
            ],
            Direction::Analytics => &[
                "аналитик",
                "анализ",
                "требован",
                "bpm",
                "прототип",
                "ux-исслед",
                "метрик",
                "отчетност",
                "отчётност",
                "дашборд",
                " bi",
                "etl",
                "визуализац",
                "пользовательск",
                "сценари",
                "бизнес-процесс",
                "интервью",
                "опрос",
            ],
        }
    }

    /// Keywords that should be present in a matching team profile.
    pub fn profile_keywords(self) -> &'static [&'static str] {
        match self {
            Direction::Frontend => &[
                "frontend",
                "front-end",
                "фронтенд",
                "react",
                "vue",
                "angular",
                "typescript",
                "javascript",
                "верстк",
                "вёрстк",
                "html",
                "css",
                "ui",
                "ux",
                "android",
                "ios",
                "мобильн",
            ],
            Direction::Backend => &[
                "backend",
                "back-end",
                "бэкенд",
                "python",
                "java",
                "golang",
                "go ",
                "rust",
                "node",
                "api",
                "sql",
                "postgres",
                "микросервис",
                "kafka",
                "spring",
                "django",
                "fastapi",
            ],
            Direction::DevOps => &[
                "devops",
                "docker",
                "kubernetes",
                "k8s",
                "ci/cd",
                "terraform",
                "ansible",
                "helm",
                "linux",
                "облак",
                "мониторинг",
                "sre",
                "nginx",
            ],
            Direction::Qa => &[
                "qa",
                "тестировщ",
                "тестирован",
                "автотест",
                "pytest",
                "selenium",
                "playwright",
                "junit",
                "postman",
                "нагрузочн",
            ],
            Direction::Analytics => &[
                "аналитик",
                "bpm",
                "ux",
                "метрик",
                "bi",
                "sql",
                "дашборд",
                "требован",
                "прототип",
                "системн",
            ],
        }
    }
}

/// A member of the team: position plus stack/experience description.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMember {
    pub id: i64,
    pub role: String,
    pub stack: String,
}

impl TeamMember {
    pub fn profile_text(&self) -> String {
        format!("{}: {}", self.role, self.stack)
    }
}

/// Which LLM transport the backend should use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmProvider {
    /// OpenAI-compatible `/chat/completions` API with configurable base URL.
    OpenAi,
    /// Local `opencode run` CLI using the user's authenticated opencode setup.
    OpenCode,
    /// Local `codex exec` CLI using ChatGPT subscription authentication.
    ChatGpt,
}

impl LlmProvider {
    pub fn key(self) -> &'static str {
        match self {
            LlmProvider::OpenAi => "openai",
            LlmProvider::OpenCode => "opencode",
            LlmProvider::ChatGpt => "chatgpt",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            LlmProvider::OpenAi => "OpenAI-совместимый API",
            LlmProvider::OpenCode => "OpenCode CLI",
            LlmProvider::ChatGpt => "ChatGPT (Codex CLI)",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "openai" => Some(LlmProvider::OpenAi),
            "opencode" => Some(LlmProvider::OpenCode),
            "chatgpt" => Some(LlmProvider::ChatGpt),
            _ => None,
        }
    }
}

impl LlmProvider {
    /// Friendly connection name for onboarding and settings (header keeps `title`).
    pub fn connection_title(self) -> &'static str {
        match self {
            LlmProvider::OpenAi => "OpenAI и совместимые",
            LlmProvider::OpenCode => "OpenCode",
            LlmProvider::ChatGpt => "ChatGPT (Codex)",
        }
    }
}

impl ConnectorSettings {
    /// Selected model for the active provider (or a readable default label).
    pub fn active_model(&self) -> String {
        let model = match self.provider {
            LlmProvider::OpenAi => self.openai_model.trim(),
            LlmProvider::OpenCode => self.opencode_model.trim(),
            LlmProvider::ChatGpt => self.chatgpt_model.trim(),
        };
        if model.is_empty() {
            "модель по умолчанию".to_string()
        } else {
            model.to_string()
        }
    }

    /// Human-readable connector + selected model for the header and status.
    pub fn display_label(&self) -> String {
        format!("{} · {}", self.provider.title(), self.active_model())
    }
}

/// Settings for LLM connectors. Stored locally in SQLite.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectorSettings {
    pub provider: LlmProvider,
    pub openai_base_url: String,
    pub openai_model: String,
    pub openai_api_key: String,
    pub opencode_model: String,
    pub chatgpt_model: String,
}

impl Default for ConnectorSettings {
    fn default() -> Self {
        Self {
            provider: LlmProvider::OpenAi,
            openai_base_url: std::env::var("OPENAI_BASE_URL")
                .unwrap_or_else(|_| "https://api.openai.com/v1".to_string()),
            openai_model: std::env::var("OPENAI_MODEL")
                .unwrap_or_else(|_| "gpt-4.1-mini".to_string()),
            openai_api_key: String::new(),
            opencode_model: std::env::var("OPENCODE_MODEL").unwrap_or_default(),
            chatgpt_model: std::env::var("CODEX_MODEL").unwrap_or_default(),
        }
    }
}

/// Kind of a parsed document block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    Heading,
    Paragraph,
    ListItem,
    Table,
}

/// A semantic block extracted from a document, with line/page anchors.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Block {
    pub id: usize,
    pub kind: BlockKind,
    pub heading_path: Vec<String>,
    pub text: String,
    pub line_start: usize,
    pub line_end: usize,
    pub page: Option<usize>,
}

/// A stored Team Specification document ready for analysis.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentRecord {
    pub id: i64,
    pub name: String,
    pub source_path: String,
    pub format: String,
    pub markdown: String,
    pub blocks: Vec<Block>,
    pub created_at: String,
}

/// Lightweight document row for lists in UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentInfo {
    pub id: i64,
    pub name: String,
    pub source_path: String,
    pub format: String,
    pub block_count: usize,
    pub created_at: String,
}

/// A quote with its location in the parsed document.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Citation {
    pub block_id: usize,
    pub line_start: usize,
    pub line_end: usize,
    pub page: Option<usize>,
    pub quote: String,
}

impl Citation {
    /// Human-readable anchor such as «стр. 2, строки 15–18».
    pub fn anchor_label(&self) -> String {
        let lines = if self.line_start == self.line_end {
            format!("строка {}", self.line_start)
        } else {
            format!("строки {}–{}", self.line_start, self.line_end)
        };
        match self.page {
            Some(page) => format!("стр. {page}, {lines}"),
            None => lines,
        }
    }
}

/// Severity of a detected risk or inconsistency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskSeverity {
    Low,
    Medium,
    High,
}

impl RiskSeverity {
    pub fn title(self) -> &'static str {
        match self {
            RiskSeverity::Low => "низкий",
            RiskSeverity::Medium => "средний",
            RiskSeverity::High => "высокий",
        }
    }
}

/// Per-requirement estimate with a citation to the source block.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequirementEstimate {
    pub id: String,
    pub block_id: usize,
    pub text: String,
    pub direction: Direction,
    pub hours: f32,
    pub confidence: f32,
    pub citation: Citation,
}

/// Hours estimate for one direction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectionEstimate {
    pub direction: Direction,
    pub hours: f32,
    pub confidence: f32,
    pub requirement_count: usize,
    pub rationale: String,
}

/// A detected inconsistency or project risk with source citations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RiskItem {
    pub title: String,
    pub detail: String,
    pub severity: RiskSeverity,
    pub citations: Vec<Citation>,
}

/// A requirement that the team profile does not cover.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MismatchItem {
    pub title: String,
    pub detail: String,
    pub missing_skills: Vec<String>,
    pub citations: Vec<Citation>,
}

/// Final aggregated audit report.
/// Token and cost statistics reported by a CLI connector for one LLM call.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct UsageStats {
    pub requests: u32,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cost_usd: f64,
    /// Whether token/cost numbers were actually provided by the CLI.
    #[serde(default)]
    pub available: bool,
}

impl UsageStats {
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens
            + self.output_tokens
            + self.reasoning_tokens
            + self.cache_read_tokens
            + self.cache_write_tokens
    }

    pub fn add(&mut self, other: &UsageStats) {
        self.requests += other.requests;
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.reasoning_tokens += other.reasoning_tokens;
        self.cache_read_tokens += other.cache_read_tokens;
        self.cache_write_tokens += other.cache_write_tokens;
        self.cost_usd += other.cost_usd;
        self.available |= other.available;
    }
}

/// Usage for one named stage of the analysis (scope, direction, verification).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UsageStage {
    pub title: String,
    #[serde(flatten)]
    pub stats: UsageStats,
}

/// Aggregate request/token/cost usage of one complete analysis run.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AnalysisUsage {
    #[serde(flatten)]
    pub total: UsageStats,
    #[serde(default)]
    pub stages: Vec<UsageStage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalysisReport {
    pub document_id: i64,
    pub document_name: String,
    pub generated_at: String,
    pub provider: String,
    pub used_llm: bool,
    pub summary: String,
    pub total_hours: f32,
    pub probability: f32,
    pub coverage: f32,
    pub confidence: f32,
    pub risk_score: f32,
    pub probability_formula: String,
    pub directions: Vec<DirectionEstimate>,
    pub requirements: Vec<RequirementEstimate>,
    pub mismatches: Vec<MismatchItem>,
    pub risks: Vec<RiskItem>,
    pub warnings: Vec<String>,
    /// Titles of the user-selected top-level document sections.
    #[serde(default)]
    pub scope_sections: Vec<String>,
    /// Block ids classified as executor work (new work or obligations).
    #[serde(default)]
    pub scope_blocks: Vec<usize>,
    #[serde(default)]
    pub usage: AnalysisUsage,
}
