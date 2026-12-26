//! Mini-RAG over a parsed technical specification.
//!
//! A small in-memory BM25 index over semantic document chunks retrieves the
//! most relevant passages for a question. With an LLM connector the model
//! answers only from those passages and returns citation block ids; without
//! one (or when the connector fails) an extractive answer quotes the best
//! matching passages, so the feature works fully offline.

use std::collections::{HashMap, HashSet};

use rust_stemmers::{Algorithm, Stemmer};
use serde::Deserialize;

use crate::document::{make_citation, truncate_chars};
use crate::llm::{LlmConnector, build_connector, extract_json_object};
use crate::model::{AnalysisReport, Block, BlockKind, Citation, ConnectorSettings, DocumentRecord};

const MAX_CHUNK_CHARS: usize = 700;
const TOP_K: usize = 5;
const BM25_K1: f32 = 1.5;
const BM25_B: f32 = 0.75;

const STOP_WORDS: &[&str] = &[
    "и",
    "в",
    "во",
    "не",
    "что",
    "он",
    "на",
    "я",
    "с",
    "со",
    "как",
    "а",
    "то",
    "все",
    "она",
    "так",
    "его",
    "но",
    "да",
    "ты",
    "к",
    "у",
    "же",
    "вы",
    "за",
    "бы",
    "по",
    "только",
    "ее",
    "мне",
    "было",
    "вот",
    "от",
    "меня",
    "еще",
    "нет",
    "о",
    "из",
    "ему",
    "теперь",
    "когда",
    "даже",
    "ну",
    "вдруг",
    "ли",
    "если",
    "уже",
    "или",
    "ни",
    "быть",
    "был",
    "него",
    "до",
    "вас",
    "нибудь",
    "опять",
    "уж",
    "вам",
    "ведь",
    "там",
    "потом",
    "себя",
    "ничего",
    "ей",
    "может",
    "они",
    "тут",
    "где",
    "есть",
    "надо",
    "ней",
    "для",
    "мы",
    "тебя",
    "их",
    "чем",
    "была",
    "сам",
    "чтоб",
    "без",
    "будто",
    "чего",
    "раз",
    "тоже",
    "себе",
    "под",
    "будет",
    "ж",
    "тогда",
    "кто",
    "этот",
    "того",
    "потому",
    "этого",
    "какой",
    "совсем",
    "ним",
    "здесь",
    "этом",
    "один",
    "почти",
    "мой",
    "тем",
    "чтобы",
    "нее",
    "сейчас",
    "были",
    "куда",
    "зачем",
    "всех",
    "никогда",
    "можно",
    "при",
    "наконец",
    "два",
    "об",
    "другой",
    "хоть",
    "после",
    "над",
    "больше",
    "тот",
    "через",
    "эти",
    "нас",
    "про",
    "всего",
    "них",
    "какая",
    "много",
    "разве",
    "три",
    "эту",
    "моя",
    "впрочем",
    "хорошо",
    "свою",
    "этой",
    "перед",
    "иногда",
    "лучше",
    "чуть",
    "том",
    "нельзя",
    "такой",
    "им",
    "более",
    "всегда",
    "конечно",
    "всю",
    "между",
    "это",
    "the",
    "a",
    "an",
    "and",
    "or",
    "of",
    "to",
    "in",
    "on",
    "for",
    "with",
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "being",
    "it",
    "this",
    "that",
    "these",
    "those",
    "as",
    "by",
    "at",
    "from",
    "about",
    "into",
    "through",
    "during",
    "before",
    "after",
    "above",
    "below",
    "up",
    "down",
    "out",
    "off",
    "over",
    "under",
    "again",
    "further",
    "then",
    "once",
    "here",
    "there",
    "when",
    "where",
    "why",
    "how",
    "all",
    "any",
    "both",
    "each",
    "few",
    "more",
    "most",
    "other",
    "some",
    "such",
    "no",
    "nor",
    "not",
    "only",
    "own",
    "same",
    "so",
    "than",
    "too",
    "very",
    "can",
    "will",
    "just",
    "should",
    "now",
];

/// A retrievable part of a document block.
#[derive(Debug, Clone)]
pub struct RagChunk {
    pub index: usize,
    pub block_id: usize,
    pub text: String,
    pub heading: String,
    pub citation: Citation,
    pub tokens: Vec<String>,
}

/// In-memory BM25 index over document chunks.
pub struct RagIndex {
    chunks: Vec<RagChunk>,
    document_frequency: HashMap<String, usize>,
    average_length: f32,
    length_by_chunk: Vec<usize>,
}

/// Answer to a question about the document.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RagAnswer {
    pub question: String,
    pub answer: String,
    pub citations: Vec<Citation>,
    pub used_llm: bool,
    pub provider: String,
}

impl RagIndex {
    pub fn build(document: &DocumentRecord) -> Self {
        Self::build_from_blocks(&document.blocks)
    }

    pub fn build_from_blocks(blocks: &[Block]) -> Self {
        let mut chunks = Vec::new();
        for block in blocks {
            if block.kind == BlockKind::Heading {
                continue;
            }
            for text in split_block(block) {
                let heading = block.heading_path.join(" / ");
                let searchable = format!("{heading} {text}");
                let tokens = tokenize(&searchable);
                let citation = Citation {
                    quote: truncate_chars(text.trim(), 220),
                    ..make_citation(block)
                };
                chunks.push(RagChunk {
                    index: chunks.len(),
                    block_id: block.id,
                    text,
                    heading: heading.clone(),
                    citation,
                    tokens,
                });
            }
        }
        let mut document_frequency: HashMap<String, usize> = HashMap::new();
        let mut length_by_chunk = Vec::with_capacity(chunks.len());
        for chunk in &chunks {
            length_by_chunk.push(chunk.tokens.len());
            let unique: HashSet<&String> = chunk.tokens.iter().collect();
            for token in unique {
                *document_frequency.entry(token.clone()).or_insert(0) += 1;
            }
        }
        let average_length = if chunks.is_empty() {
            0.0
        } else {
            length_by_chunk.iter().sum::<usize>() as f32 / chunks.len() as f32
        };
        Self {
            chunks,
            document_frequency,
            average_length,
            length_by_chunk,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    /// Return up to `limit` chunks ordered by BM25 relevance.
    pub fn retrieve(&self, question: &str, limit: usize) -> Vec<(f32, &RagChunk)> {
        let query_tokens = tokenize(question);
        if query_tokens.is_empty() || self.chunks.is_empty() || limit == 0 {
            return Vec::new();
        }
        let query_unique: HashSet<&String> = query_tokens.iter().collect();
        let total = self.chunks.len() as f32;
        let mut scored: Vec<(f32, usize)> = Vec::new();
        for (chunk_index, chunk) in self.chunks.iter().enumerate() {
            let mut term_frequency: HashMap<&str, usize> = HashMap::new();
            for token in &chunk.tokens {
                *term_frequency.entry(token.as_str()).or_insert(0) += 1;
            }
            let doc_len = self.length_by_chunk[chunk_index].max(1) as f32;
            let mut score = 0.0f32;
            for query_token in &query_unique {
                let Some(&tf) = term_frequency.get(query_token.as_str()) else {
                    continue;
                };
                let df = self
                    .document_frequency
                    .get(query_token.as_str())
                    .copied()
                    .unwrap_or(0) as f32;
                let idf = (1.0 + (total - df + 0.5) / (df + 0.5)).ln();
                let tf = tf as f32;
                let norm = tf * (BM25_K1 + 1.0)
                    / (tf
                        + BM25_K1
                            * (1.0 - BM25_B + BM25_B * doc_len / self.average_length.max(1.0)));
                score += idf * norm;
            }
            if score > 0.0 {
                scored.push((score, chunk_index));
            }
        }
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.1.cmp(&b.1))
        });
        scored
            .into_iter()
            .take(limit)
            .map(|(score, index)| (score, &self.chunks[index]))
            .collect()
    }
}

/// Ask a question about the document using the configured LLM connector.
/// Retrieval failures or a missing/invalid model answer are returned as an
/// error; no extractive/heuristic fallback answer is produced.
pub fn ask(
    document: &DocumentRecord,
    question: &str,
    settings: &ConnectorSettings,
) -> Result<RagAnswer, String> {
    let question = question.trim().to_string();
    if question.is_empty() {
        return Ok(RagAnswer {
            question,
            answer: "Введите вопрос по разобранному ТЗ.".to_string(),
            citations: Vec::new(),
            used_llm: false,
            provider: "Мини-RAG".to_string(),
        });
    }
    let index = RagIndex::build(document);
    if index.is_empty() {
        return Ok(RagAnswer {
            question,
            answer: "В документе нет текста для поиска.".to_string(),
            citations: Vec::new(),
            used_llm: false,
            provider: "Мини-RAG".to_string(),
        });
    }
    let hits = index.retrieve(&question, TOP_K);
    if hits.is_empty() {
        return Ok(RagAnswer {
            question,
            answer: "В разобранном ТЗ не найдено фрагментов, относящихся к этому вопросу. Уточните формулировку или проверьте, что нужный раздел есть в документе.".to_string(),
            citations: Vec::new(),
            used_llm: false,
            provider: "Мини-RAG".to_string(),
        });
    }

    let connector = build_connector(settings)?;
    let (answer, citations) = ask_llm(connector.as_ref(), document, &question, &hits)?;
    Ok(RagAnswer {
        question,
        answer,
        citations,
        used_llm: true,
        provider: connector.name().to_string(),
    })
}

/// Result of a streamed chat answer with source excerpts from the document.
#[derive(Debug, Clone)]
pub struct ChatStreamResult {
    pub answer: String,
    pub citations: Vec<Citation>,
}

fn push_budget(out: &mut String, line: &str, limit: usize) -> bool {
    if out.chars().count() + line.chars().count() > limit {
        return false;
    }
    out.push_str(line);
    true
}

fn format_analysis_context(report: &AnalysisReport) -> String {
    const LIMIT: usize = 18_000;
    let mut out = String::new();
    push_budget(&mut out, "Результаты выполненного анализа:\n", LIMIT);
    push_budget(&mut out, &format!("Сводка: {}\n", report.summary), LIMIT);
    if !report.scope_sections.is_empty() {
        push_budget(
            &mut out,
            &format!("Разделы анализа: {}\n", report.scope_sections.join(", ")),
            LIMIT,
        );
    }
    push_budget(&mut out, "Оценка по направлениям:\n", LIMIT);
    for direction in &report.directions {
        push_budget(
            &mut out,
            &format!(
                "- {}: {:.1} ч, уверенность {:.0}%, фич {}. {}\n",
                direction.direction.title(),
                direction.hours,
                direction.confidence * 100.0,
                direction.requirement_count,
                truncate_chars(&direction.rationale, 240)
            ),
            LIMIT,
        );
    }
    if !report.requirements.is_empty() {
        push_budget(&mut out, "Список фич и оценок:\n", LIMIT);
        for feature in report.requirements.iter().take(100) {
            let line = format!(
                "- [{}] {} — {:.1} ч, уверенность {:.0}%: {}\n",
                feature.id,
                feature.direction.title(),
                feature.hours,
                feature.confidence * 100.0,
                truncate_chars(&feature.text.replace('\n', " "), 180)
            );
            if !push_budget(&mut out, &line, LIMIT) {
                break;
            }
        }
    }
    if !report.risks.is_empty() {
        push_budget(&mut out, "Риски и допущения:\n", LIMIT);
        for risk in report.risks.iter().take(30) {
            let line = format!(
                "- [{}] {}: {}\n",
                risk.severity.title(),
                risk.title,
                truncate_chars(&risk.detail.replace('\n', " "), 220)
            );
            if !push_budget(&mut out, &line, LIMIT) {
                break;
            }
        }
    }
    if !report.mismatches.is_empty() {
        push_budget(&mut out, "Несоответствия профилю команды:\n", LIMIT);
        for mismatch in report.mismatches.iter().take(20) {
            let line = format!(
                "- {}: {}\n",
                mismatch.title,
                truncate_chars(&mismatch.detail.replace('\n', " "), 200)
            );
            if !push_budget(&mut out, &line, LIMIT) {
                break;
            }
        }
    }
    push_budget(
        &mut out,
        &format!(
            "Статистика анализа: запросов {}, токенов {}.\n",
            report.usage.total.requests,
            report.usage.total.total_tokens()
        ),
        LIMIT,
    );
    out
}

fn format_chat_history(history: &[(bool, String)]) -> String {
    let start = history.len().saturating_sub(8);
    let mut out = String::new();
    for (from_user, text) in &history[start..] {
        let role = if *from_user {
            "Пользователь"
        } else {
            "Ассистент"
        };
        out.push_str(&format!("{}: {}\n", role, truncate_chars(text.trim(), 900)));
    }
    out
}

/// Stream a natural-language answer using the document, retrieved fragments,
/// previous chat turns and the completed analysis as context.
pub fn stream_chat(
    document: &DocumentRecord,
    report: Option<&AnalysisReport>,
    history: &[(bool, String)],
    question: &str,
    settings: &ConnectorSettings,
    on_status: &mut dyn FnMut(&str),
    on_delta: &mut dyn FnMut(&str),
) -> Result<ChatStreamResult, String> {
    let connector = build_connector(settings)?;
    stream_chat_with_connector(
        document,
        report,
        history,
        question,
        connector.as_ref(),
        on_status,
        on_delta,
    )
}

pub fn stream_chat_with_connector(
    document: &DocumentRecord,
    report: Option<&AnalysisReport>,
    history: &[(bool, String)],
    question: &str,
    connector: &dyn LlmConnector,
    on_status: &mut dyn FnMut(&str),
    on_delta: &mut dyn FnMut(&str),
) -> Result<ChatStreamResult, String> {
    on_status("Ищет ответы в ТЗ…");
    let question = question.trim();
    let index = RagIndex::build(document);
    let hits = index.retrieve(question, 7);
    let mut citations: Vec<Citation> = Vec::new();
    for (_, chunk) in &hits {
        if citations
            .iter()
            .any(|citation| citation.block_id == chunk.block_id)
        {
            continue;
        }
        citations.push(chunk.citation.clone());
        if citations.len() >= 4 {
            break;
        }
    }
    let analysis_context = report.map(format_analysis_context).unwrap_or_default();
    if hits.is_empty() && analysis_context.is_empty() {
        let answer = "В разобранном ТЗ не найдено фрагментов, относящихся к этому вопросу, и анализ ещё не выполнен.".to_string();
        on_status("Печатает ответ…");
        stream_text_chunks(&answer, on_delta);
        return Ok(ChatStreamResult { answer, citations });
    }
    let mut fragments = String::new();
    for (rank, (score, chunk)) in hits.iter().take(6).enumerate() {
        fragments.push_str(&format!(
            "[Фрагмент {} | {} | релевантность {:.2} | {}]\n{}\n\n",
            rank + 1,
            chunk.heading,
            score,
            chunk.citation.anchor_label(),
            truncate_chars(&chunk.text, 1100)
        ));
    }
    if fragments.is_empty() {
        fragments.push_str("Подходящих фрагментов ТЗ не найдено.\n");
    }
    let history_text = if history.is_empty() {
        "История чата пуста.\n".to_string()
    } else {
        format_chat_history(history)
    };
    let system = "Ты — ассистент по техническому заданию (ТЗ) и результатам его анализа. \
        Отвечай на русском языке, кратко и по делу, используй только текст ТЗ, результаты \
        выполненного анализа и историю чата. Если данных недостаточно, честно скажи: \
        «В ТЗ это не указано». Не выдумывай факты, цифры, сроки и цитаты. Не вызывай инструменты. \
        Верни обычный текст ответа без JSON и без Markdown-разметки.";
    let user = format!(
        "Документ: {}\n\n{}         Фрагменты ТЗ, найденные по вопросу:\n{}\n         История чата:\n{}\n         Вопрос пользователя: {}\n\nОтветь текстом по-русски.",
        document.name, analysis_context, fragments, history_text, question
    );
    on_status("Думает…");
    let response = connector.complete_with_usage(system, &user)?;
    let answer = response.text.trim().to_string();
    if answer.is_empty() {
        return Err("Сервис вернул пустой ответ".to_string());
    }
    on_status("Печатает ответ…");
    stream_text_chunks(&answer, on_delta);
    Ok(ChatStreamResult { answer, citations })
}

fn stream_text_chunks(answer: &str, on_delta: &mut dyn FnMut(&str)) {
    let chars: Vec<char> = answer.chars().collect();
    for chunk in chars.chunks(14) {
        let piece: String = chunk.iter().collect();
        on_delta(&piece);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

fn ask_llm(
    connector: &dyn LlmConnector,
    document: &DocumentRecord,
    question: &str,
    hits: &[(f32, &RagChunk)],
) -> Result<(String, Vec<Citation>), String> {
    let system = "Ты — ассистент по техническому заданию (ТЗ). Отвечай на вопрос пользователя \
        ТОЛЬКО по переданным фрагментам ТЗ. Не выдумывай факты. Если во фрагментах нет ответа, \
        так и напиши: «В ТЗ это не указано». Верни строго один JSON-объект без Markdown:\n\
        {\"answer\": \"краткий ответ на русском\", \"citations\": [целые block_id из фрагментов]}\n\
        В citations указывай block_id фрагментов, на которые опирается ответ.";
    let mut context = String::new();
    for (rank, (score, chunk)) in hits.iter().enumerate() {
        context.push_str(&format!(
            "[block_id={} | фрагмент {} | релевантность {:.2} | {}]\n{}\n\n",
            chunk.block_id,
            rank + 1,
            score,
            chunk.citation.anchor_label(),
            truncate_chars(&chunk.text, 1200)
        ));
    }
    let user = format!(
        "Документ: {}\nВопрос: {}\n\nФрагменты ТЗ:\n{}",
        document.name, question, context
    );
    let raw = connector.complete(system, &user)?;
    let value = extract_json_object(&raw)?;
    let parsed: RagLlmAnswer = serde_json::from_value(value)
        .map_err(|error| format!("не удалось разобрать ответ: {error}"))?;
    let answer = parsed.answer.trim().to_string();
    if answer.is_empty() {
        return Err("Сервис вернул пустой ответ".to_string());
    }
    let mut citations = Vec::new();
    for block_id in parsed.citations {
        if let Some(block) = document.blocks.iter().find(|block| block.id == block_id) {
            let citation = make_citation(block);
            if !citations
                .iter()
                .any(|existing: &Citation| existing.block_id == citation.block_id)
            {
                citations.push(citation);
            }
        }
        if citations.len() >= 5 {
            break;
        }
    }
    // If the model omitted citations but the answer is grounded in supplied
    // chunks, attach the best retrieved chunk so every answer stays auditable.
    if citations.is_empty() && !answer.to_lowercase().contains("не указано") {
        citations.push(hits[0].1.citation.clone());
    }
    Ok((answer, citations))
}

fn split_block(block: &Block) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for line in block.text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.chars().count() > MAX_CHUNK_CHARS {
            if !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            let mut rest = line;
            while rest.chars().count() > MAX_CHUNK_CHARS {
                let cut = char_boundary(rest, MAX_CHUNK_CHARS);
                chunks.push(rest[..cut].trim().to_string());
                rest = rest[cut..].trim_start();
            }
            if !rest.is_empty() {
                current.push_str(rest);
            }
            continue;
        }
        if !current.is_empty()
            && current.chars().count() + line.chars().count() + 1 > MAX_CHUNK_CHARS
        {
            chunks.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push('\n');
        }
        current.push_str(line);
    }
    if !current.trim().is_empty() {
        chunks.push(current);
    }
    if chunks.is_empty() && !block.text.trim().is_empty() {
        chunks.push(block.text.trim().to_string());
    }
    chunks
}

fn char_boundary(text: &str, max_chars: usize) -> usize {
    text.char_indices()
        .nth(max_chars)
        .map(|(index, _)| index)
        .unwrap_or(text.len())
}

fn tokenize(text: &str) -> Vec<String> {
    let russian = Stemmer::create(Algorithm::Russian);
    let english = Stemmer::create(Algorithm::English);
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| word.chars().count() >= 2)
        .filter_map(|word| {
            let lower = word.to_lowercase().replace('ё', "е");
            if STOP_WORDS.contains(&lower.as_str()) {
                return None;
            }
            let has_cyrillic = lower.chars().any(|ch| ('а'..='я').contains(&ch));
            let stemmed = if has_cyrillic {
                russian.stem(&lower).into_owned()
            } else {
                english.stem(&lower).into_owned()
            };
            if stemmed.is_empty() {
                None
            } else {
                Some(stemmed)
            }
        })
        .collect()
}

#[derive(Debug, Deserialize)]
struct RagLlmAnswer {
    #[serde(default)]
    answer: String,
    #[serde(default)]
    citations: Vec<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::split_markdown;
    use serde_json::json;

    fn document() -> DocumentRecord {
        let markdown = "\
# Техническое задание

## Общие требования
- Система должна поддерживать авторизацию пользователей и роли доступа.
- Время отклика API не более 300 мс при нагрузке 100 RPS.
- Срок реализации первого этапа — 30 дней.

## Безопасность
- Передача данных должна выполняться по TLS 1.3, журналы аудита хранятся 1 год.

## Тестирование
- Нужно провести автотесты критичных сценариев в Playwright.
";
        DocumentRecord {
            id: 1,
            name: "ТЗ.md".to_string(),
            source_path: "/tmp/ТЗ.md".to_string(),
            format: "md".to_string(),
            markdown: markdown.to_string(),
            blocks: split_markdown(markdown, true),
            created_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn stream_chat_emits_statuses_and_streams_answer_chunks() {
        struct ChatMock {
            seen: std::sync::Mutex<String>,
        }
        impl LlmConnector for ChatMock {
            fn name(&self) -> &'static str {
                "Chat mock"
            }
            fn complete(&self, _system: &str, user: &str) -> Result<String, String> {
                *self.seen.lock().unwrap() = user.to_string();
                Ok("Срок первого этапа — 30 дней.".to_string())
            }
        }
        let doc = document();
        let mock = ChatMock {
            seen: std::sync::Mutex::new(String::new()),
        };
        let mut statuses = Vec::new();
        let mut streamed = String::new();
        let history = vec![
            (true, "Какой срок?".to_string()),
            (false, "Срок — 30 дней.".to_string()),
        ];
        let result = stream_chat_with_connector(
            &doc,
            None,
            &history,
            "Уточни срок первого этапа",
            &mock,
            &mut |status| statuses.push(status.to_string()),
            &mut |delta| streamed.push_str(delta),
        )
        .expect("chat");
        assert_eq!(result.answer, "Срок первого этапа — 30 дней.");
        assert_eq!(streamed, result.answer);
        assert!(statuses.iter().any(|status| status == "Ищет ответы в ТЗ…"));
        assert!(statuses.iter().any(|status| status == "Думает…"));
        assert!(statuses.iter().any(|status| status == "Печатает ответ…"));
        let seen = mock.seen.lock().unwrap();
        assert!(seen.contains("История чата"));
        assert!(seen.contains("Уточни срок первого этапа"));
        assert!(seen.contains("Фрагменты ТЗ"));
    }

    #[test]
    fn bm25_retrieves_the_passage_about_response_time() {
        let doc = document();
        let index = RagIndex::build(&doc);
        assert!(!index.is_empty());
        let hits = index.retrieve("Какое требование к времени отклика API?", 3);
        assert!(!hits.is_empty());
        assert!(hits[0].1.text.contains("300 мс"));
        assert!(hits[0].1.text.contains("отклика"));
    }

    #[test]
    fn russian_morphology_is_stemmed_for_auth_queries() {
        let doc = document();
        let index = RagIndex::build(&doc);
        let hits = index.retrieve("авторизация пользователей", 3);
        assert!(!hits.is_empty());
        assert!(hits[0].1.text.to_lowercase().contains("авторизац"));
    }

    #[test]
    fn empty_and_unrelated_questions_are_handled_without_calling_model() {
        let doc = document();
        let settings = ConnectorSettings::default();
        let empty = ask(&doc, "   ", &settings).expect("empty question");
        assert!(empty.answer.contains("Введите вопрос"));
        let unrelated =
            ask(&doc, "рецепт борща и космические корабли", &settings).expect("no relevant chunks");
        assert!(unrelated.citations.is_empty());
        assert!(!unrelated.used_llm);
    }

    #[test]
    fn llm_error_is_returned_instead_of_extractive_fallback() {
        struct Broken;
        impl LlmConnector for Broken {
            fn name(&self) -> &'static str {
                "Broken RAG LLM"
            }
            fn complete(&self, _: &str, _: &str) -> Result<String, String> {
                Err("сеть недоступна".to_string())
            }
        }
        let doc = document();
        let index = RagIndex::build(&doc);
        let hits = index.retrieve("время отклика API", TOP_K);
        let error = ask_llm(&Broken, &doc, "время отклика?", &hits).unwrap_err();
        assert!(error.contains("сеть недоступна"));
    }

    struct MockLlm;

    impl LlmConnector for MockLlm {
        fn name(&self) -> &'static str {
            "Mock RAG LLM"
        }
        fn complete(&self, _system: &str, user: &str) -> Result<String, String> {
            let block_id = user
                .split("block_id=")
                .nth(1)
                .and_then(|rest| rest.split(' ').next())
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            Ok(format!(
                "{{\"answer\": \"Отклик API — не более 300 мс.\", \"citations\": [{block_id}, 99999]}}"
            ))
        }
    }

    #[test]
    fn llm_answer_uses_returned_citations_and_drops_unknown_blocks() {
        let doc = document();
        let index = RagIndex::build(&doc);
        let hits = index.retrieve("время отклика API", TOP_K);
        let (answer, citations) = ask_llm(&MockLlm, &doc, "время отклика?", &hits).unwrap();
        assert!(answer.contains("300 мс"));
        assert_eq!(citations.len(), 1);
        let block = doc
            .blocks
            .iter()
            .find(|b| b.id == citations[0].block_id)
            .unwrap();
        assert!(block.text.contains("300 мс"));
        // The JSON shape used by the real `.complete()` path is valid.
        let raw = format!(
            "```json\n{}\n```",
            json!({"answer": "ok", "citations": [citations[0].block_id]})
        );
        let value = extract_json_object(&raw).unwrap();
        let parsed: RagLlmAnswer = serde_json::from_value(value).unwrap();
        assert_eq!(parsed.citations, vec![citations[0].block_id]);
    }
}
