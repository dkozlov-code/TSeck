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
use crate::model::{Block, BlockKind, Citation, ConnectorSettings, DocumentRecord};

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
    pub warning: Option<String>,
}

impl RagIndex {
    pub fn build(document: &DocumentRecord) -> Self {
        let mut chunks = Vec::new();
        for block in &document.blocks {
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

/// Ask a question about the document. Uses the configured LLM connector when
/// available; on any connector failure returns an extractive offline answer
/// with a warning instead of failing the request.
pub fn ask(document: &DocumentRecord, question: &str, settings: &ConnectorSettings) -> RagAnswer {
    let question = question.trim().to_string();
    if question.is_empty() {
        return RagAnswer {
            question,
            answer: "Введите вопрос по разобранному ТЗ.".to_string(),
            citations: Vec::new(),
            used_llm: false,
            provider: "Мини-RAG".to_string(),
            warning: None,
        };
    }
    let index = RagIndex::build(document);
    if index.is_empty() {
        return RagAnswer {
            question,
            answer: "В документе нет текстовых блоков для поиска.".to_string(),
            citations: Vec::new(),
            used_llm: false,
            provider: "Мини-RAG".to_string(),
            warning: None,
        };
    }
    let hits = index.retrieve(&question, TOP_K);
    if hits.is_empty() {
        return RagAnswer {
            question,
            answer: "В разобранном ТЗ не найдено фрагментов, относящихся к этому вопросу. Уточните формулировку или проверьте, что нужный раздел есть в документе.".to_string(),
            citations: Vec::new(),
            used_llm: false,
            provider: "Мини-RAG".to_string(),
            warning: None,
        };
    }

    let failure_warning;
    match build_connector(settings) {
        Ok(Some(connector)) => match ask_llm(connector.as_ref(), document, &question, &hits) {
            Ok((answer, citations)) => {
                return RagAnswer {
                    question,
                    answer,
                    citations,
                    used_llm: true,
                    provider: format!("Мини-RAG · {}", connector.name()),
                    warning: None,
                };
            }
            Err(error) => {
                failure_warning = Some(format!(
                    "LLM {} не ответил ({error}); показан локальный экстрактивный ответ.",
                    connector.name()
                ));
            }
        },
        Ok(None) => failure_warning = None,
        Err(error) => {
            failure_warning = Some(format!(
                "LLM-коннектор не настроен ({error}); показан локальный экстрактивный ответ."
            ));
        }
    }
    extractive_answer(document, question, &hits, failure_warning)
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
    let parsed: RagLlmAnswer =
        serde_json::from_value(value).map_err(|error| format!("схема ответа: {error}"))?;
    let answer = parsed.answer.trim().to_string();
    if answer.is_empty() {
        return Err("LLM вернул пустой ответ".to_string());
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

fn extractive_answer(
    _document: &DocumentRecord,
    question: String,
    hits: &[(f32, &RagChunk)],
    warning: Option<String>,
) -> RagAnswer {
    let query_tokens: HashSet<String> = tokenize(&question).into_iter().collect();
    let mut sentences: Vec<(usize, String, Citation)> = Vec::new();
    for (_, chunk) in hits.iter().take(3) {
        for sentence in split_sentences(&chunk.text) {
            let sentence_tokens: HashSet<String> = tokenize(&sentence).into_iter().collect();
            let overlap = sentence_tokens.intersection(&query_tokens).count();
            if overlap > 0 || sentences.is_empty() {
                sentences.push((overlap, sentence, chunk.citation.clone()));
            }
        }
    }
    sentences.sort_by_key(|item| std::cmp::Reverse(item.0));
    sentences.dedup_by(|a, b| a.1 == b.1);
    let chosen: Vec<(usize, String, Citation)> = sentences.into_iter().take(3).collect();
    let answer = if chosen.is_empty() {
        format!(
            "Наиболее релевантный фрагмент ТЗ: «{}».",
            truncate_chars(&hits[0].1.text, 400)
        )
    } else {
        let quotes: Vec<String> = chosen
            .iter()
            .map(|(_, sentence, _)| format!("«{}»", truncate_chars(sentence.trim(), 260)))
            .collect();
        format!(
            "По данным ТЗ: {}. Ответ собран локальным поиском по фрагментам (без LLM).",
            quotes.join("; ")
        )
    };
    let mut citations = Vec::new();
    for (_, _, citation) in chosen {
        if !citations
            .iter()
            .any(|existing: &Citation| existing.block_id == citation.block_id)
        {
            citations.push(citation);
        }
    }
    if citations.is_empty() {
        citations.push(hits[0].1.citation.clone());
    }
    RagAnswer {
        question,
        answer,
        citations,
        used_llm: false,
        provider: "Мини-RAG · BM25 (локально)".to_string(),
        warning,
    }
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

fn split_sentences(text: &str) -> Vec<String> {
    let mut sentences = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        current.push(ch);
        if matches!(ch, '.' | '!' | '?' | ';' | '\n') && current.trim().chars().count() >= 12 {
            sentences.push(current.trim().to_string());
            current.clear();
        }
    }
    if current.trim().chars().count() >= 4 {
        sentences.push(current.trim().to_string());
    }
    sentences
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
    use crate::model::LlmProvider;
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
    fn fallback_answer_contains_quote_and_citation() {
        let doc = document();
        let settings = ConnectorSettings {
            provider: LlmProvider::Heuristic,
            ..Default::default()
        };
        let answer = ask(&doc, "Какой срок реализации первого этапа?", &settings);
        assert!(!answer.used_llm);
        assert!(answer.answer.contains("30 дней"));
        assert!(!answer.citations.is_empty());
        assert_eq!(answer.citations[0].page, Some(1));
        assert!(answer.citations[0].line_start >= 1);
        assert!(answer.warning.is_none());
    }

    #[test]
    fn empty_question_and_unrelated_question_are_handled() {
        let doc = document();
        let settings = ConnectorSettings::default();
        let empty = ask(&doc, "   ", &settings);
        assert!(empty.answer.contains("Введите вопрос"));
        let unrelated = ask(&doc, "рецепт борща и космические корабли", &settings);
        assert!(unrelated.citations.is_empty() || !unrelated.used_llm);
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
