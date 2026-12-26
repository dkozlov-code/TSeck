use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use reqwest::blocking::Client;
use serde_json::{Value, json};

use crate::document::truncate_chars;
use crate::model::{ConnectorSettings, Direction, LlmProvider, UsageStats};

const MAX_PROMPT_CHARS: usize = 60_000;

/// Raw model output plus optional CLI-reported token/cost statistics.
#[derive(Debug, Clone)]
pub struct LlmResponse {
    pub text: String,
    pub usage: Option<UsageStats>,
}

/// A transport that sends a system+user prompt and returns raw model output.
pub trait LlmConnector: Send + Sync {
    fn name(&self) -> &'static str;
    fn complete(&self, system: &str, user: &str) -> Result<String, String>;

    /// Complete a prompt and return CLI usage statistics when available.
    fn complete_with_usage(&self, system: &str, user: &str) -> Result<LlmResponse, String> {
        self.complete(system, user)
            .map(|text| LlmResponse { text, usage: None })
    }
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
        self.complete_with_usage(system, user)
            .map(|response| response.text)
    }

    fn complete_with_usage(&self, system: &str, user: &str) -> Result<LlmResponse, String> {
        let prompt = combine_prompt(system, user);
        let mut command = Command::new(&self.program);
        // Provide an explicit session title: otherwise OpenCode asks an
        // auxiliary model to generate one, which looks like unexpected
        // requests to unrelated models (for example Luna) in provider logs.
        command
            .arg("run")
            .arg("--title")
            .arg("TSeck: оценка ТЗ")
            .arg("--format")
            .arg("json");
        if !self.model.is_empty() {
            command.arg("--model").arg(&self.model);
        }
        command.arg(&prompt);
        let output = run_cli(command, &self.program, "OpenCode")?;
        Ok(parse_opencode_json_output(&output))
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

fn parse_opencode_json_output(output: &str) -> LlmResponse {
    let mut current_text = String::new();
    let mut text = String::new();
    let mut usage = UsageStats::default();
    let mut saw_event = false;
    for line in output.lines() {
        let line = line.trim();
        if !line.starts_with('{') {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(kind) = value.get("type").and_then(Value::as_str) else {
            continue;
        };
        saw_event = true;
        match kind {
            "step_start" => current_text.clear(),
            "text" => {
                if let Some(chunk) = value
                    .get("part")
                    .and_then(|part| part.get("text"))
                    .and_then(Value::as_str)
                {
                    current_text.push_str(chunk);
                }
            }
            "step_finish" => {
                if !current_text.is_empty() {
                    text = std::mem::take(&mut current_text);
                }
                let part = &value["part"];
                let mut step = UsageStats {
                    requests: 1,
                    available: true,
                    ..UsageStats::default()
                };
                if let Some(cost) = part.get("cost").and_then(Value::as_f64) {
                    step.cost_usd = cost;
                }
                if let Some(tokens) = part.get("tokens") {
                    step.input_tokens = tokens.get("input").and_then(Value::as_u64).unwrap_or(0);
                    step.output_tokens = tokens.get("output").and_then(Value::as_u64).unwrap_or(0);
                    step.reasoning_tokens =
                        tokens.get("reasoning").and_then(Value::as_u64).unwrap_or(0);
                    if let Some(cache) = tokens.get("cache") {
                        step.cache_read_tokens =
                            cache.get("read").and_then(Value::as_u64).unwrap_or(0);
                        step.cache_write_tokens =
                            cache.get("write").and_then(Value::as_u64).unwrap_or(0);
                    }
                }
                usage.add(&step);
            }
            _ => {}
        }
    }
    if !current_text.is_empty() {
        text = current_text;
    }
    if !saw_event || (text.is_empty() && usage.requests == 0) {
        return LlmResponse {
            text: output.to_string(),
            usage: None,
        };
    }
    LlmResponse {
        text: if text.is_empty() {
            output.to_string()
        } else {
            text
        },
        usage: (usage.requests > 0).then_some(usage),
    }
}

fn combine_prompt(system: &str, user: &str) -> String {
    let combined = format!(
        "{}\n\n{}\n\nВАЖНО: Не вызывай инструменты, не читай файлы и не выполняй команды. \
         Используй только текст этого запроса и верни только требуемый ответ.",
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

/// System prompt for the first analysis stage: classify every document group
/// as existing-system context, new executor work, obligation or ignore.
pub fn scope_classifier_system_prompt() -> &'static str {
    "Ты — эксперт по техническим заданиям на модернизацию IT-систем. Твоя задача —\
     отделить описание уже существующей системы и общий контекст от работ, которые\
     должен выполнить исполнитель.\n\
     Классифицируй каждый предложенный раздел/группу блоков:\n\
     - context — описание существующей системы, её модулей, целей, задач, характеристик,\
     терминов и общих сведений; это НЕ работы исполнителя;\n\
     - new_work — конкретные работы по модернизации, доработке, развитию или внедрению:\
     что нужно создать, изменить, интегрировать или настроить;\n\
     - obligation — обязанности исполнителя: документирование, передача результатов,\
     приёмка, гарантийная поддержка, интеллектуальная собственность и т.п.;\n\
     - ignore — титул, сокращения, служебные или пустые разделы.\n\
     Правила:\n\
     - Заголовки важны, но смотри и на содержимое: если раздел называется «Модернизация»,\
     это new_work/obligation; если раздел описывает уже работающую систему — context.\n\
     - Типичная структура ТЗ на модернизацию: «Общие сведения», «Характеристики системы»\
     и описание существующих модулей — context; раздел «Модернизация системы», «Состав работ»\
     и подразделы о реализуемых изменениях — new_work; «Документирование», «Интеллектуальная\
     собственность», «Передача результатов», «Порядок приёмки», «Гарантийная поддержка»,\
     «Дополнительные требования» — obligation.\n\
     - Не относи к new_work повторное описание существующих функций.\n\
     - Если раздел смешанный, выбирай категорию по основной цели; сомнительные\
     описательные пункты — context.\n\
     - В reason кратко объясни решение.\n\
     Верни СТРОГО один JSON-объект без Markdown:\n\
     {\"groups\":[{\"id\":целое число,\"category\":\"context|new_work|obligation|ignore\",\"reason\":\"кратко\"}]}\n\
     Верни решение для КАЖДОГО id из списка."
}

/// System prompt for the post-estimation verification stage: reject features
/// that actually describe the existing system instead of executor work.
pub fn scope_verifier_system_prompt() -> &'static str {
    "Ты — контролёр качества анализа технического задания на модернизацию.\
     Проверь список фич, которые модель выделила как работы исполнителя.\n\
     Отклони фичу, если она относится к описанию уже существующей системы, её текущим\
     функциям, характеристикам или целям, либо не является работой исполнителя по новому объёму.\n\
     Оставь фичи, которые прямо описывают новые или изменяемые работы исполнителя\
     (модернизация, доработка, внедрение, а также документация/приёмка/гарантия как\
     обязанности исполнителя). Не отклоняй фичу только потому, что она кажется мелкой.\n\
     Верни СТРОГО один JSON-объект без Markdown:\n\
     {\"rejected\":[{\"block_id\":целое число,\"reason\":\"кратко\"}]}\n\
     Если все фичи относятся к работам исполнителя, верни {\"rejected\":[]}."
}

/// System prompt for one work direction. The response format and citation
/// invariants are fixed in code; users cannot edit prompts.
pub fn direction_system_prompt(direction: Direction) -> String {
    let role = match direction {
        Direction::Frontend => "ведущий frontend-архитектор и оценщик IT-проектов",
        Direction::Backend => "ведущий backend-архитектор и оценщик IT-проектов",
        Direction::DevOps => "ведущий DevOps/SRE-инженер и оценщик инфраструктурных работ",
        Direction::Qa => "ведущий QA-лид и специалист по тестированию и приёмке",
        Direction::Analytics => "ведущий системный и бизнес-аналитик",
    };
    format!(
        "Ты — {role}. Ты оцениваешь техническое задание (ТЗ) только по направлению «{title}» для конкретной команды из профиля.\n\
         \n\
         Как отделить новый объём от описания существующей системы:\n\
         - В ТЗ может быть большое описание уже работающей системы: архитектура, модули, текущие процессы, определения и глоссарий. Это контекст и ограничения, а НЕ список работ.\n\
         - Сначала найди границу нового объёма: разделы и пункты о модернизации, доработке, развитии, внедрении или изменении («Модернизация», «Что нужно сделать», «Требования к изменениям» и т.п.). Если есть отдельный раздел или пункт «Модернизация» (например, пункт 3), граница нового объёма начинается с него — всё, что до него, считай описанием существующей системы и контекстом. Оценивай только работы из этого нового объёма.\n\
         - Не включай в hours и estimates уже существующие функции, пересказ текущей системы, глоссарий и общие определения. Формулировки «в системе реализовано/функционирует/включает/обеспечивает» в описании существующей системы — контекст, пока прямо не указано, что это нужно создать, изменить или внедрить.\n\
         - Описание существующей системы используй как контекст: бери из него зависимости, интеграции и ограничения для новых работ, но не создавай из него отдельные фичи.\n\
         - Если явной границы нет, считай новым объёмом только требования, которые прямо говорят о необходимости добавить, изменить, модернизировать, внедрить или обеспечить что-то новое; сомнительные описательные пункты не включай.\n\
         - В rationale кратко укажи, какие разделы или пункты приняты за новый объём.\n\
         \n\
         Правила оценки:\n\
         - Оценивай реальные трудозатраты конкретной команды из профиля. Смежные специалисты могут закрывать задачи друг друга (backend — инфраструктуру и DevOps, ML — обработку данных и ДЗЗ, аналитик и backend — приёмочные проверки). Если отдельной роли или технологии нет в профиле, но задача посильна смежному специалисту, включай её в часы направления и НЕ считай несоответствием. Несоответствие указывай только для действительно редкой или критичной экспертизы, которую команда объективно не покрывает; сомневаешься — не указывай.\n\
         - Учитывай только новые работы направления «{title}»; если новых требований направления нет — верни hours: 0.\n\
         - Если в ТЗ не хватает деталей (объёмы, НФТ, точность, перечень форм, дизайн-система, матрица устройств и т.п.), делай разумные допущения и закладывай запас 15% в часы затронутых новых работ, но НЕ превращай это в риск и не занижай из-за этого confidence.\n\
         - confidence: если новые требования понятны и команда покрывает стек, держи уверенность в диапазоне 0.75–0.90; снижай её только при реальной неопределённости объёма новых работ или нехватке критичной компетенции.\n\
         - estimates должны перечислять ВСЕ самостоятельные новые работы/функции направления из переданных блоков, а не только ключевые: одна фича — одна конкретная работа; не сворачивай список до нескольких пунктов и не пропускай отдельные требования; сумма оценок может отличаться от hours. В estimates не включай блоки, описывающие существующую систему.\n\
         - risks — рабочие риски, предположения и пункты для уточнения, подтверждённые цитатой: противоречия между требованиями ТЗ, неясные или неполные детали (объёмы, НФТ, точность, источники данных, приёмка), нереалистичные сроки, зависимости от внешних систем, критичные пробелы в безопасности/метриках. Риск — это предположение о возможной проблеме, а НЕ вывод о невозможности выполнить ТЗ; если противоречие или пробел решается уточнением, так и напиши в detail. Не дублируй один и тот же риск; обычно 1–3 риска на направление; пустой список допустим только если действительно нет ни явных угроз, ни существенных допущений.\n\
         - mismatches — только нехватка критичной компетенции для новых работ; смежный специалист может закрыть задачу, поэтому несоответствие — это повод уточнить состав команды или объём, а не отказ от выполнения; сомневаешься — не указывай.\n\
         - severity: high — только если проблема реально блокирует сдачу или прямо противоречит требованиям ТЗ; medium — заметно влияет на сроки/объём или требует уточнения, но решается в рабочем порядке; low — предположение или некритичное уточнение; сомневаешься между medium и high — выбирай medium.\n\
         - rationale — краткое обоснование на русском (1–3 предложения); при необходимости укажи принятые допущения и запас.\n\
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    #[test]
    fn opencode_json_output_extracts_text_tokens_and_cost() {
        let output = concat!(
            "{\"type\":\"step_start\"}\n",
            "{\"type\":\"text\",\"part\":{\"text\":\"{\\\"hours\\\": 8}\"}}\n",
            "{\"type\":\"step_finish\",\"part\":{\"cost\":0.0125,\"tokens\":{\"input\":100,\"output\":20,\"reasoning\":5,\"cache\":{\"read\":50,\"write\":10}}}}\n"
        );
        let response = parse_opencode_json_output(output);
        assert_eq!(response.text, "{\"hours\": 8}");
        let usage = response.usage.expect("usage");
        assert_eq!(usage.requests, 1);
        assert_eq!(usage.input_tokens, 100);
        assert_eq!(usage.output_tokens, 20);
        assert_eq!(usage.reasoning_tokens, 5);
        assert_eq!(usage.cache_read_tokens, 50);
        assert_eq!(usage.cache_write_tokens, 10);
        assert!((usage.cost_usd - 0.0125).abs() < 1e-9);
        assert!(usage.available);
    }

    #[test]
    fn default_prompt_separates_existing_system_from_modernization_scope() {
        for direction in Direction::ALL {
            let prompt = direction_system_prompt(direction);
            assert!(prompt.contains(direction.title()));
            assert!(prompt.contains("описание уже работающей системы"));
            assert!(prompt.contains("Оценивай только работы из этого нового объёма"));
            assert!(prompt.contains("граница нового объёма начинается с него"));
            assert!(prompt.contains("не включай блоки, описывающие существующую систему"));
            assert!(prompt.contains("запас 15%"));
            assert!(prompt.contains("0.75–0.90"));
            assert!(prompt.contains("предположение о возможной проблеме"));
            assert!(prompt.contains("Требования к формату ответа (не изменяются)"));
            assert!(prompt.contains("\"hours\": число часов направления"));
            assert!(prompt.contains("block_id бери только из переданных блоков"));
            assert!(prompt.contains("не выдумывай цитаты, block_id и факты"));
        }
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
        assert!(
            opencode_log
                .contains("run --title TSeck: оценка ТЗ --format json --model provider/model sys"),
            "unexpected OpenCode args: {opencode_log}"
        );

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
