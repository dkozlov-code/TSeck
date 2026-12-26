use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::document::truncate_chars;
use crate::model::{ConnectorSettings, Direction, LlmProvider};

const MAX_PROMPT_CHARS: usize = 60_000;

/// A transport that sends a system+user prompt and returns raw model output.
pub trait LlmConnector: Send + Sync {
    fn name(&self) -> &'static str;
    fn complete(&self, system: &str, user: &str) -> Result<String, String>;
}

/// Build the configured LLM connector. Misconfiguration is reported before
/// an analysis or onboarding step starts.
pub fn build_connector(settings: &ConnectorSettings) -> Result<Box<dyn LlmConnector>, String> {
    match settings.provider {
        LlmProvider::OpenAi => {
            let base_url = settings.openai_base_url.trim();
            let model = settings.openai_model.trim();
            if base_url.is_empty() {
                return Err("Укажите адрес сервиса (например, https://api.openai.com/v1)".into());
            }
            if model.is_empty() {
                return Err("Укажите модель".into());
            }
            let api_key = if settings.openai_api_key.trim().is_empty() {
                std::env::var("OPENAI_API_KEY").unwrap_or_default()
            } else {
                settings.openai_api_key.trim().to_string()
            };
            if base_url.contains("api.openai.com") && api_key.is_empty() {
                return Err(
                    "Для api.openai.com нужен ключ доступа (или укажите адрес локального сервиса)"
                        .into(),
                );
            }
            Ok(Box::new(OpenAiConnector {
                base_url: base_url.trim_end_matches('/').to_string(),
                model: model.to_string(),
                api_key,
                client: Client::builder()
                    .timeout(Duration::from_secs(180))
                    .build()
                    .map_err(|error| format!("Не удалось подготовить подключение: {error}"))?,
            }))
        }
        LlmProvider::OpenCode => {
            let program =
                std::env::var("TSCEK_OPENCODE_BIN").unwrap_or_else(|_| "opencode".to_string());
            let program = find_program(&program, "opencode")?;
            Ok(Box::new(OpenCodeConnector {
                program,
                model: settings.opencode_model.trim().to_string(),
            }))
        }
        LlmProvider::ChatGpt => {
            let program = std::env::var("TSCEK_CODEX_BIN").unwrap_or_else(|_| "codex".to_string());
            let program = find_program(&program, "codex")?;
            Ok(Box::new(ChatGptConnector {
                program,
                model: settings.chatgpt_model.trim().to_string(),
            }))
        }
    }
}

fn find_program(program: &str, name: &str) -> Result<String, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if program.contains('/') || program.contains('\\') {
        candidates.push(PathBuf::from(program));
    } else {
        if let Some(paths) = std::env::var_os("PATH") {
            candidates.extend(std::env::split_paths(&paths).map(|dir| dir.join(program)));
        }
        // GUI apps on macOS get a minimal PATH from launchd; also check the
        // usual user/tool install locations so CLI connectors work when the
        // app is launched from Finder.
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            let home = PathBuf::from(home);
            for sub in [
                ".local/bin",
                ".opencode/bin",
                ".bun/bin",
                ".cargo/bin",
                "bin",
            ] {
                candidates.push(home.join(sub).join(program));
            }
        }
        for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
            candidates.push(Path::new(dir).join(program));
        }
    }
    for candidate in candidates {
        if candidate.is_file() {
            return Ok(candidate.to_string_lossy().into_owned());
        }
        #[cfg(windows)]
        for ext in ["exe", "cmd", "bat"] {
            let with_ext = candidate.with_extension(ext);
            if with_ext.is_file() {
                return Ok(with_ext.to_string_lossy().into_owned());
            }
        }
    }
    Err(format!(
        "Не найдена программа `{name}`. Установите и авторизуйте её, затем повторите проверку."
    ))
}

/// Result of probing a local CLI connector: whether the program runs and
/// which models its CLI reports.
#[derive(Debug, Clone)]
pub struct CliProbe {
    pub available: bool,
    pub program: String,
    pub version: Option<String>,
    pub models: Vec<String>,
    pub error: Option<String>,
    pub models_error: Option<String>,
}

/// Probe the configured CLI for the selected provider: execute `--version`
/// and ask the CLI for its model list (`opencode models`; Codex tries
/// `codex models` when the installed version supports it).
pub fn probe_cli(provider: LlmProvider) -> CliProbe {
    let (env_key, default_program, label) = match provider {
        LlmProvider::OpenCode => ("TSCEK_OPENCODE_BIN", "opencode", "opencode"),
        LlmProvider::ChatGpt => ("TSCEK_CODEX_BIN", "codex", "codex"),
        LlmProvider::OpenAi => {
            return CliProbe {
                available: false,
                program: String::new(),
                version: None,
                models: Vec::new(),
                error: Some("для этого способа подключения проверка не требуется".to_string()),
                models_error: None,
            };
        }
    };
    let configured = std::env::var(env_key).unwrap_or_else(|_| default_program.to_string());
    let program = match find_program(&configured, label) {
        Ok(program) => program,
        Err(error) => {
            return CliProbe {
                available: false,
                program: configured,
                version: None,
                models: Vec::new(),
                error: Some(error),
                models_error: None,
            };
        }
    };

    let version_result = run_cli_raw(&program, &["--version"]);
    let mut available = false;
    let mut version = None;
    let mut error = None;
    match version_result {
        Ok(output) => {
            available = true;
            version = output
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .map(str::to_string);
        }
        Err(error_text) => error = Some(format!("не удалось запустить `{label}`: {error_text}")),
    }

    let models_result = match provider {
        LlmProvider::OpenCode => {
            run_cli_raw(&program, &["models"]).map(|output| parse_model_lines(&output))
        }
        LlmProvider::ChatGpt => {
            run_cli_raw(&program, &["models"]).map(|output| parse_codex_models(&output))
        }
        LlmProvider::OpenAi => unreachable!(),
    };
    let mut models = Vec::new();
    let mut models_error = None;
    match models_result {
        Ok(list) => {
            available = true;
            models = list;
        }
        Err(models_error_text) => {
            if available {
                models_error = Some(format!(
                    "список моделей недоступен ({models_error_text}); используется модель по умолчанию"
                ));
            } else {
                let base = error.take().unwrap_or_default();
                error = Some(if base.is_empty() {
                    models_error_text
                } else {
                    format!("{base}; {models_error_text}")
                });
            }
        }
    }
    if available {
        error = None;
    }
    CliProbe {
        available,
        program,
        version,
        models,
        error,
        models_error,
    }
}

fn run_cli_raw(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("NO_COLOR", "1")
        .output()
        .map_err(|error| format!("{error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() {
        let detail = if stderr.is_empty() { stdout } else { stderr };
        let stripped = strip_ansi(&detail);
        let detail = truncate_chars(&stripped, 300);
        return Err(if detail.is_empty() {
            format!("код выхода {:?}", output.status.code())
        } else {
            detail
        });
    }
    Ok(strip_ansi(&stdout))
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else if ch != '\r' {
            out.push(ch);
        }
    }
    out
}

fn parse_model_lines(output: &str) -> Vec<String> {
    let output = strip_ansi(output);
    let mut models = Vec::new();
    for line in output.lines() {
        let line = line.trim().trim_start_matches(['-', '*', '•', ' ']);
        if line.is_empty() {
            continue;
        }
        let token = line.split_whitespace().next().unwrap_or("");
        let token = token.trim_matches(|ch: char| ch == ',' || ch == ';');
        if !token.is_empty() && !models.iter().any(|existing| existing == token) {
            models.push(token.to_string());
        }
    }
    models
}

fn parse_codex_models(output: &str) -> Vec<String> {
    let output = strip_ansi(output);
    let trimmed = output.trim();
    if (trimmed.starts_with('{') || trimmed.starts_with('['))
        && let Ok(value) = serde_json::from_str::<Value>(trimmed)
    {
        let mut models = Vec::new();
        let items = value
            .get("models")
            .and_then(Value::as_array)
            .or_else(|| value.as_array());
        if let Some(items) = items {
            for item in items {
                let candidate = item.as_str().map(str::to_string).or_else(|| {
                    item.get("slug")
                        .or_else(|| item.get("id"))
                        .or_else(|| item.get("model"))
                        .or_else(|| item.get("name"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
                if let Some(model) = candidate
                    && !model.trim().is_empty()
                    && !models.iter().any(|existing| existing == &model)
                {
                    models.push(model);
                }
            }
        }
        if !models.is_empty() {
            return models;
        }
    }
    let mut models = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_lowercase();
        if lower.starts_with("model ") || lower.starts_with("model\t") {
            continue;
        }
        let token = line.split_whitespace().next().unwrap_or("");
        let token = token.trim_matches(|ch: char| ch == ',' || ch == ';');
        if token.is_empty()
            || token.eq_ignore_ascii_case("model")
            || token.eq_ignore_ascii_case("models")
        {
            continue;
        }
        if !models.iter().any(|existing| existing == token) {
            models.push(token.to_string());
        }
    }
    models
}

/// OpenAI-compatible `/chat/completions` connector. The base URL is
/// configurable, so it works with OpenAI, corporate gateways and local
/// servers exposing an OpenAI-compatible API.
pub struct OpenAiConnector {
    base_url: String,
    model: String,
    api_key: String,
    client: Client,
}

impl OpenAiConnector {
    fn endpoint(&self) -> String {
        if self.base_url.ends_with("/chat/completions") {
            self.base_url.clone()
        } else {
            format!("{}/chat/completions", self.base_url)
        }
    }

    fn send(
        &self,
        system: &str,
        user: &str,
        json_mode: bool,
    ) -> Result<reqwest::blocking::Response, String> {
        let mut body = json!({
            "model": self.model,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user}
            ],
            "temperature": 0.1
        });
        if json_mode {
            body["response_format"] = json!({"type": "json_object"});
        }
        let mut request = self.client.post(self.endpoint()).json(&body);
        if !self.api_key.is_empty() {
            request = request.bearer_auth(&self.api_key);
        }
        request
            .send()
            .map_err(|error| format!("Не удалось связаться с сервисом: {error}"))
    }
}

impl LlmConnector for OpenAiConnector {
    fn name(&self) -> &'static str {
        "OpenAI API"
    }

    fn complete(&self, system: &str, user: &str) -> Result<String, String> {
        let system = truncate_chars(system, MAX_PROMPT_CHARS / 3);
        let user = truncate_chars(user, MAX_PROMPT_CHARS);
        let mut response = self.send(&system, &user, true)?;
        if response.status().as_u16() == 400 {
            // Some local OpenAI-compatible servers do not implement
            // `response_format`; retry once without it.
            response = self.send(&system, &user, false)?;
        }
        let status = response.status();
        if !status.is_success() {
            let detail = response.text().unwrap_or_default();
            return Err(format!(
                "Сервис вернул ошибку {}: {}",
                status.as_u16(),
                truncate_chars(detail.trim(), 400)
            ));
        }
        let payload: Value = response
            .json()
            .map_err(|error| format!("Сервис вернул ответ в неожиданном формате: {error}"))?;
        payload
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .map(str::to_string)
            .filter(|content| !content.trim().is_empty())
            .ok_or_else(|| "Сервис вернул пустой ответ".to_string())
    }
}

/// Connector that delegates to the local `opencode run` CLI, using the user's
/// already authenticated opencode providers and models.
pub struct OpenCodeConnector {
    program: String,
    model: String,
}

impl LlmConnector for OpenCodeConnector {
    fn name(&self) -> &'static str {
        "opencode CLI"
    }

    fn complete(&self, system: &str, user: &str) -> Result<String, String> {
        let prompt = combine_prompt(system, user);
        let mut command = Command::new(&self.program);
        command.arg("run");
        if !self.model.is_empty() {
            command.arg("--model").arg(&self.model);
        }
        command.arg(&prompt);
        run_cli(command, &self.program, "OpenCode")
    }
}

/// Connector that delegates to the local `codex exec` CLI, which signs in with
/// a ChatGPT subscription account.
pub struct ChatGptConnector {
    program: String,
    model: String,
}

impl LlmConnector for ChatGptConnector {
    fn name(&self) -> &'static str {
        "ChatGPT (codex CLI)"
    }

    fn complete(&self, system: &str, user: &str) -> Result<String, String> {
        let prompt = combine_prompt(system, user);
        let mut command = Command::new(&self.program);
        command.arg("exec").arg("--skip-git-repo-check");
        if !self.model.is_empty() {
            command.arg("--model").arg(&self.model);
        }
        command.arg(&prompt);
        run_cli(command, &self.program, "Codex")
    }
}

fn combine_prompt(system: &str, user: &str) -> String {
    let combined = format!(
        "{}\n\n{}",
        truncate_chars(system, MAX_PROMPT_CHARS / 3),
        truncate_chars(user, MAX_PROMPT_CHARS)
    );
    truncate_chars(&combined, MAX_PROMPT_CHARS)
}

fn run_cli(mut command: Command, program: &str, label: &str) -> Result<String, String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("NO_COLOR", "1")
        .spawn()
        .map_err(|error| {
            format!(
                "Не удалось запустить `{program}`: {error}. Проверьте, что программа установлена и доступна."
            )
        })?;
    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| format!("{label} не вернула данные"))?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| format!("{label} не вернула данные"))?;
    let stdout_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stdout_pipe, &mut buffer);
        buffer
    });
    let stderr_reader = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = std::io::Read::read_to_end(&mut stderr_pipe, &mut buffer);
        buffer
    });
    let deadline = Instant::now() + Duration::from_secs(300);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stdout_reader.join();
                    let _ = stderr_reader.join();
                    return Err(format!("{label} не ответила за 300 секунд"));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(format!("{label}: {error}")),
        }
    };
    let stdout_bytes = stdout_reader.join().unwrap_or_default();
    let stderr_bytes = stderr_reader.join().unwrap_or_default();
    if !status.success() {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        return Err(format!(
            "{label} завершила работу с ошибкой ({:?}): {}",
            status.code(),
            truncate_chars(stderr.trim(), 500)
        ));
    }
    let stdout = String::from_utf8_lossy(&stdout_bytes).trim().to_string();
    if stdout.is_empty() {
        let stderr = String::from_utf8_lossy(&stderr_bytes);
        return Err(format!(
            "{label} вернула пустой ответ: {}",
            truncate_chars(stderr.trim(), 500)
        ));
    }
    Ok(stdout)
}

/// Extract a JSON object from raw model output (tolerates code fences and
/// explanatory text around the object).
pub fn extract_json_object(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    let without_fence = if let Some(start) = trimmed.find("```") {
        let after = &trimmed[start + 3..];
        let after = after
            .strip_prefix("json")
            .or_else(|| after.strip_prefix("JSON"))
            .unwrap_or(after);
        let after = after.trim_start_matches(['\r', '\n']);
        match after.rfind("```") {
            Some(end) => &after[..end],
            None => after,
        }
    } else {
        trimmed
    };
    let start = without_fence
        .find('{')
        .ok_or_else(|| "ответ не содержит данных ожидаемого формата".to_string())?;
    let end = without_fence
        .rfind('}')
        .ok_or_else(|| "ответ имеет неожиданный формат".to_string())?;
    if end <= start {
        return Err("не удалось разобрать ответ".to_string());
    }
    let value: Value = serde_json::from_str(&without_fence[start..=end])
        .map_err(|error| format!("не удалось разобрать ответ: {error}"))?;
    if !value.is_object() {
        return Err("неожиданный формат ответа".to_string());
    }
    Ok(value)
}

/// Structured, safe settings for a direction system prompt. The JSON response
/// contract and citation rules are never derived from these fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskMode {
    Explicit,
    Balanced,
    Cautious,
}

impl RiskMode {
    pub const ALL: [RiskMode; 3] = [RiskMode::Explicit, RiskMode::Balanced, RiskMode::Cautious];

    pub fn title(self) -> &'static str {
        match self {
            RiskMode::Explicit => "Только явные",
            RiskMode::Balanced => "Сбалансированно",
            RiskMode::Cautious => "Осторожно",
        }
    }

    fn instruction(self) -> &'static str {
        match self {
            RiskMode::Explicit => {
                "только явные угрозы, подтверждённые цитатой: противоречия между требованиями, нереалистичные или взаимоисключающие сроки, прямое отсутствие обязательных для сдачи условий приёмки/безопасности/метрик, либо блокирующая неопределённость, из-за которой нельзя оценить объём. Обычные пробелы в деталях (не указаны объёмы, точность, перечень форм, дизайн-система, матрица устройств, RPO/RTO и т.п.) риском НЕ считай — делай допущение и закладывай запас в часы. Не дублируй один и тот же риск; обычно 0–1 риск на направление, а при отсутствии явных угроз верни пустой список"
            }
            RiskMode::Balanced => {
                "только существенные риски, подтверждённые цитатой: противоречия между требованиями, нереалистичные или взаимоисключающие сроки, критичные пробелы в приёмке/безопасности/метриках и заметные неопределённости, способные повлиять на сроки или объём. Мелкие уточнения и стандартные интеграции риском не считай. Не дублируй один и тот же риск; обычно 0–2 риска на направление"
            }
            RiskMode::Cautious => {
                "риски, подтверждённые цитатой: противоречия между требованиями, нереалистичные сроки, пробелы в приёмке/безопасности/метриках и существенные неопределённости объёма или деталей. Не дублируй один и тот же риск; обычно 1–3 риска на направление. severity high ставь только для реально блокирующих сдачу проблем"
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfidenceMode {
    Conservative,
    Balanced,
    High,
}

impl ConfidenceMode {
    pub const ALL: [ConfidenceMode; 3] = [
        ConfidenceMode::Conservative,
        ConfidenceMode::Balanced,
        ConfidenceMode::High,
    ];

    pub fn title(self) -> &'static str {
        match self {
            ConfidenceMode::Conservative => "55–75%",
            ConfidenceMode::Balanced => "65–85%",
            ConfidenceMode::High => "75–90%",
        }
    }

    fn range(self) -> (f32, f32) {
        match self {
            ConfidenceMode::Conservative => (0.55, 0.75),
            ConfidenceMode::Balanced => (0.65, 0.85),
            ConfidenceMode::High => (0.75, 0.9),
        }
    }
}

/// User-tunable parameters for one work direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DirectionPromptConfig {
    /// Reserve for unspecified details, in percent (0..=40, step 5).
    pub buffer_percent: u8,
    pub risk_mode: RiskMode,
    pub confidence_mode: ConfidenceMode,
}

impl Default for DirectionPromptConfig {
    fn default() -> Self {
        Self {
            buffer_percent: 15,
            risk_mode: RiskMode::Explicit,
            confidence_mode: ConfidenceMode::High,
        }
    }
}

/// User-tunable prompt parameters for all five analysis directions. The
/// technical response format and citation invariants remain hard-coded.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PromptSettings {
    values: [DirectionPromptConfig; 5],
}

impl PromptSettings {
    fn index(direction: Direction) -> usize {
        match direction {
            Direction::Frontend => 0,
            Direction::Backend => 1,
            Direction::DevOps => 2,
            Direction::Qa => 3,
            Direction::Analytics => 4,
        }
    }

    pub fn config(&self, direction: Direction) -> DirectionPromptConfig {
        self.values[Self::index(direction)]
    }

    pub fn config_mut(&mut self, direction: Direction) -> &mut DirectionPromptConfig {
        &mut self.values[Self::index(direction)]
    }

    pub fn reset(&mut self, direction: Direction) {
        self.values[Self::index(direction)] = DirectionPromptConfig::default();
    }

    pub fn reset_all(&mut self) {
        *self = Self::default();
    }

    pub fn is_custom(&self, direction: Direction) -> bool {
        self.config(direction) != DirectionPromptConfig::default()
    }

    pub fn any_custom(&self) -> bool {
        Direction::ALL
            .into_iter()
            .any(|direction| self.is_custom(direction))
    }

    pub fn validate(&self) -> Result<(), String> {
        for direction in Direction::ALL {
            let config = self.config(direction);
            if config.buffer_percent > 40 || !config.buffer_percent.is_multiple_of(5) {
                return Err(format!(
                    "Запас для направления «{}» должен быть от 0 до 40% с шагом 5%",
                    direction.title()
                ));
            }
        }
        Ok(())
    }

    /// Human-readable methodology preview without the locked response format.
    pub fn rules_prompt(&self, direction: Direction) -> String {
        build_rules_prompt(direction, self.config(direction))
    }

    /// Full system prompt sent to the model: editable methodology parameters
    /// followed by the locked technical response contract.
    pub fn system_prompt(&self, direction: Direction) -> String {
        build_direction_prompt(direction, self.config(direction))
    }
}

fn direction_role(direction: Direction) -> &'static str {
    match direction {
        Direction::Frontend => "ведущий frontend-архитектор и оценщик IT-проектов",
        Direction::Backend => "ведущий backend-архитектор и оценщик IT-проектов",
        Direction::DevOps => "ведущий DevOps/SRE-инженер и оценщик инфраструктурных работ",
        Direction::Qa => "ведущий QA-лид и специалист по тестированию и приёмке",
        Direction::Analytics => "ведущий системный и бизнес-аналитик",
    }
}

fn build_rules_prompt(direction: Direction, config: DirectionPromptConfig) -> String {
    let (confidence_min, confidence_max) = config.confidence_mode.range();
    let buffer_clause = if config.buffer_percent == 0 {
        "не добавляй отдельный запас сверх базовой оценки".to_string()
    } else {
        format!(
            "закладывай запас {}% в часы затронутых работ",
            config.buffer_percent
        )
    };
    format!(
        "Правила оценки:\n\
         - Оценивай реальные трудозатраты конкретной команды из профиля. Смежные специалисты могут закрывать задачи друг друга (backend — инфраструктуру и DevOps, ML — обработку данных и ДЗЗ, аналитик и backend — приёмочные проверки). Если отдельной роли или технологии нет в профиле, но задача посильна смежному специалисту, включай её в часы направления и НЕ считай несоответствием. Несоответствие указывай только для действительно редкой или критичной экспертизы, которую команда объективно не покрывает; сомневаешься — не указывай.\n\
         - Оценивай только требования направления «{title}»; если требований направления нет — верни hours: 0.\n\
         - Если в ТЗ не хватает деталей (объёмы, НФТ, точность, перечень форм, дизайн-система, матрица устройств и т.п.), делай разумные допущения и {buffer_clause}, но НЕ превращай это в риск и не занижай из-за этого confidence.\n\
         - confidence: держи уверенность в диапазоне {confidence_min:.2}–{confidence_max:.2}; снижай её только при реальной неопределённости объёма или нехватке критичной компетенции.\n\
         - estimates должны покрывать ключевые требования направления; сумма оценок может отличаться от hours.\n\
         - risks: {risk_instruction}.\n\
         - severity: high — только если проблема блокирует сдачу, делает ТЗ невыполнимым или прямо противоречит другим требованиям; medium — заметно влияет на сроки или объём, но решается в рабочем порядке; low — некритичное уточнение; сомневаешься между medium и high — выбирай medium; сомневаешься, указывать ли риск — не указывай.\n\
         - rationale — краткое обоснование на русском (1–3 предложения); при необходимости укажи принятые допущения и запас.",
        title = direction.title(),
        risk_instruction = config.risk_mode.instruction()
    )
}

fn build_direction_prompt(direction: Direction, config: DirectionPromptConfig) -> String {
    let role = direction_role(direction);
    let rules = build_rules_prompt(direction, config);
    format!(
        "Ты — {role}. Ты оцениваешь техническое задание (ТЗ) только по направлению «{title}» для конкретной команды из профиля.\n\
         \n\
         {rules}\n\
         \n\
         Требования к формату ответа (не изменяются):\n\
         Верни СТРОГО один JSON-объект без Markdown и пояснений вокруг:\n\
         {{\n\
           \"hours\": число часов направления (>= 0),\n\
           \"confidence\": уверенность 0..1,\n\
           \"rationale\": краткое обоснование на русском (1–3 предложения),\n\
           \"estimates\": [{{\"block_id\": целое число из входных блоков, \"hours\": число, \"confidence\": 0..1}}],\n\
           \"mismatches\": [{{\"block_id\": целое число, \"missing\": [\"чего не хватает в профиле команды\"]}}],\n\
           \"risks\": [{{\"block_ids\": [целые числа], \"title\": \"кратко\", \"detail\": \"что не так и почему это риск\", \"severity\": \"low|medium|high\"}}]\n\
         }}\n\
         - block_id бери только из переданных блоков;\n\
         - не выдумывай цитаты, block_id и факты, которых нет во входных данных;\n\
         - все строки на русском языке;\n\
         - ответ должен быть валидным JSON-объектом только с указанными полями.",
        title = direction.title()
    )
}

/// Default system prompt for one work direction.
pub fn direction_system_prompt(direction: Direction) -> String {
    build_direction_prompt(direction, DirectionPromptConfig::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    #[test]
    fn prompt_settings_keep_locked_format_and_apply_safe_parameters() {
        let mut prompts = PromptSettings::default();
        for direction in Direction::ALL {
            let config = prompts.config(direction);
            assert_eq!(config.buffer_percent, 15);
            assert_eq!(config.risk_mode, RiskMode::Explicit);
            assert_eq!(config.confidence_mode, ConfidenceMode::High);
            let prompt = prompts.system_prompt(direction);
            assert!(prompt.contains(direction.title()));
            assert!(prompt.contains("запас 15%"));
            assert!(prompt.contains("0.75–0.90"));
            assert!(prompt.contains("Требования к формату ответа (не изменяются)"));
            assert!(prompt.contains("\"hours\": число часов направления"));
            assert!(prompt.contains("block_id бери только из переданных блоков"));
            assert!(
                !prompts
                    .rules_prompt(direction)
                    .contains("Требования к формату")
            );
            assert!(!prompts.is_custom(direction));
        }
        assert!(!prompts.any_custom());

        let config = prompts.config_mut(Direction::Backend);
        config.buffer_percent = 30;
        config.risk_mode = RiskMode::Balanced;
        config.confidence_mode = ConfidenceMode::Conservative;
        assert!(prompts.is_custom(Direction::Backend));
        assert!(prompts.any_custom());
        assert!(prompts.validate().is_ok());
        let custom_prompt = prompts.system_prompt(Direction::Backend);
        assert!(custom_prompt.contains("запас 30%"));
        assert!(custom_prompt.contains("0.55–0.75"));
        assert!(custom_prompt.contains("0–2 риска"));
        assert!(custom_prompt.contains("Требования к формату ответа (не изменяются)"));

        prompts.reset(Direction::Backend);
        assert!(!prompts.any_custom());
        prompts.config_mut(Direction::Qa).buffer_percent = 37;
        assert!(prompts.validate().is_err());
        prompts.reset_all();
        assert!(!prompts.any_custom());
        assert!(prompts.validate().is_ok());
    }

    #[test]
    fn extract_json_handles_fences_and_noise() {
        let value = extract_json_object(
            "Вот результат:\n```json\n{\"hours\": 12, \"confidence\": 0.8}\n```\nГотово",
        )
        .expect("json");
        assert_eq!(value["hours"], 12);
        assert!(extract_json_object("без json").is_err());
    }

    #[test]
    fn openai_compatible_connector_sends_expected_request() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().unwrap();
        let captured = Arc::new(Mutex::new(String::new()));
        let captured_clone = captured.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut buffer = [0u8; 8192];
            let mut request = Vec::new();
            loop {
                let read = stream.read(&mut buffer).unwrap_or(0);
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&request);
                if let Some(header_end) = text.find("\r\n\r\n") {
                    let content_length = text[..header_end]
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if request.len() >= header_end + 4 + content_length {
                        break;
                    }
                }
            }
            *captured_clone.lock().unwrap() = String::from_utf8_lossy(&request).to_string();
            let body =
                r#"{"choices":[{"message":{"content":"{\"hours\":8,\"confidence\":0.7}"}}]}"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        });

        let connector = OpenAiConnector {
            base_url: format!("http://{address}/v1"),
            model: "local-model".to_string(),
            api_key: "test-key".to_string(),
            client: Client::builder()
                .timeout(Duration::from_secs(5))
                .build()
                .unwrap(),
        };
        let answer = connector
            .complete("system prompt", "user prompt")
            .expect("completion");
        assert!(answer.contains("\"hours\":8"));
        server.join().expect("server thread");
        let request = captured.lock().unwrap().clone();
        assert!(request.starts_with("POST /v1/chat/completions HTTP/1.1"));
        assert!(
            request
                .to_ascii_lowercase()
                .contains("authorization: bearer test-key")
        );
        assert!(request.contains("\"model\":\"local-model\""));
        assert!(request.contains("response_format"));
        assert!(request.contains("system prompt"));
    }

    #[cfg(unix)]
    #[test]
    fn cli_connectors_run_configured_program_and_extract_json() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("tseck-cli-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("fake-cli");
        let log = dir.join("args.log");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nprintf 'prefix {{\"hours\": 4, \"confidence\": 0.6}} suffix'\n",
            log.display()
        );
        std::fs::write(&program, script).unwrap();
        let mut permissions = std::fs::metadata(&program).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&program, permissions).unwrap();

        let opencode = OpenCodeConnector {
            program: program.display().to_string(),
            model: "provider/model".to_string(),
        };
        let output = opencode.complete("sys", "user").unwrap();
        let parsed = extract_json_object(&output).unwrap();
        assert_eq!(parsed["hours"], 4);
        let opencode_log = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(opencode_log.contains("run --model provider/model sys"));

        let codex = ChatGptConnector {
            program: program.display().to_string(),
            model: String::new(),
        };
        let output = codex.complete("sys", "user").unwrap();
        assert!(extract_json_object(&output).is_ok());
        let both = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(both.contains("exec --skip-git-repo-check sys"));
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn model_list_parsers_handle_cli_output() {
        let opencode = "openai/gpt-5.6-luna\nopenai/gpt-6-astra\nopenai/gpt-5.6-luna\n";
        assert_eq!(
            parse_model_lines(opencode),
            vec![
                "openai/gpt-5.6-luna".to_string(),
                "openai/gpt-6-astra".to_string()
            ]
        );
        let json = r#"{"models":[{"slug":"gpt-5.4"},{"id":"gpt-5.5"},"gpt-5.6"]}"#;
        assert_eq!(
            parse_codex_models(json),
            vec![
                "gpt-5.4".to_string(),
                "gpt-5.5".to_string(),
                "gpt-5.6".to_string()
            ]
        );
        let table = "MODEL PROVIDER DEFAULT\ngpt-5.4 openai yes\ngpt-5.5 openai no\n";
        assert_eq!(
            parse_codex_models(table),
            vec!["gpt-5.4".to_string(), "gpt-5.5".to_string()]
        );
        assert_eq!(
            parse_model_lines("\u{1b}[32mopenai/gpt-5\u{1b}[0m\n"),
            vec!["openai/gpt-5"]
        );
    }
}
