use std::path::Path;

use docling::{DocumentConverter, SourceDocument};

use crate::model::{Block, BlockKind, Citation, DocumentRecord};

/// Marker inserted by Docling between pages. Each marker increments the page
/// number while building semantic blocks.
pub const PAGE_BREAK_MARKER: &str = "<!-- TSCEK_PAGE_BREAK -->";

const MODAL_KEYWORDS: &[&str] = &[
    "должен",
    "должна",
    "должно",
    "должны",
    "необходимо",
    "необходим",
    "требуется",
    "требован",
    "обеспечить",
    "обеспечивает",
    "включает",
    "включать",
    "поддерж",
    "реализ",
    "предостав",
    "допускает",
    "must ",
    "shall ",
    "should ",
    "required",
    "не более",
    "не менее",
    "срок",
];

/// Result of parsing one source file with Docling.
#[derive(Debug, Clone)]
pub struct ParsedDocument {
    pub name: String,
    pub source_path: String,
    pub format: String,
    pub markdown: String,
    pub blocks: Vec<Block>,
}

/// A requirement extracted from a parsed document block.
#[derive(Debug, Clone)]
pub struct Requirement {
    pub block_id: usize,
    pub text: String,
    pub heading_path: Vec<String>,
    pub citation: Citation,
}

/// Convert PDF/DOCX/Markdown/HTML/text with Docling and split the Markdown
/// output into anchored semantic blocks.
pub fn parse_file(path: &Path) -> Result<ParsedDocument, String> {
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("document")
        .to_string();
    let format = path
        .extension()
        .and_then(|value| value.to_str())
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_else(|| "txt".to_string());

    let source = SourceDocument::from_file(path).map_err(|error| {
        format!(
            "Не удалось прочитать «{name}»: {error}. \
             Поддерживаются PDF, DOCX, Markdown, HTML и обычный текст; \
             сканы и изображения пока не поддерживаются."
        )
    })?;
    let converter =
        DocumentConverter::new().page_break_placeholder(Some(PAGE_BREAK_MARKER.to_string()));
    let result = converter.convert(source).map_err(|error| {
        format!(
            "Не удалось разобрать «{name}»: {error}. \
             Сканы и изображения пока не поддерживаются."
        )
    })?;

    let paged = !result.pages.is_empty() || format == "pdf";
    let markdown = result.document.export_to_markdown();
    if markdown.trim().is_empty() {
        return Err(format!(
            "В документе «{name}» не найден текст (возможно, это скан или изображение)"
        ));
    }
    let blocks = split_markdown(&markdown, paged);
    if blocks.is_empty() {
        return Err(format!("В документе «{name}» не найден текст"));
    }

    Ok(ParsedDocument {
        name,
        source_path: path.display().to_string(),
        format,
        markdown,
        blocks,
    })
}

/// Split Docling Markdown into heading/paragraph/list/table blocks with
/// 1-based line numbers and optional page numbers.
fn flush_pending(
    pending: &mut Vec<(usize, String)>,
    blocks: &mut Vec<Block>,
    next_id: &mut usize,
    headings: &[(usize, String)],
    page: Option<usize>,
) {
    if pending.is_empty() {
        return;
    }
    let lines: Vec<&str> = pending.iter().map(|(_, line)| line.as_str()).collect();
    let text = lines.join("\n").trim().to_string();
    if !text.is_empty() {
        let first = lines
            .iter()
            .find(|line| !line.trim().is_empty())
            .copied()
            .unwrap_or("");
        let is_table = lines
            .iter()
            .filter(|line| !line.trim().is_empty())
            .all(|line| line.trim_start().starts_with('|'));
        let kind = if is_table {
            BlockKind::Table
        } else if starts_list_item(first) {
            BlockKind::ListItem
        } else {
            BlockKind::Paragraph
        };
        blocks.push(Block {
            id: *next_id,
            kind,
            heading_path: headings_text(headings),
            text,
            line_start: pending[0].0,
            line_end: pending[pending.len() - 1].0,
            page,
        });
        *next_id += 1;
    }
    pending.clear();
}

pub fn split_markdown(markdown: &str, paged: bool) -> Vec<Block> {
    let mut blocks: Vec<Block> = Vec::new();
    let mut headings: Vec<(usize, String)> = Vec::new();
    let mut pending: Vec<(usize, String)> = Vec::new();
    let mut page = if paged { Some(1usize) } else { None };
    let mut next_id = 0usize;

    for (index, raw_line) in markdown.lines().enumerate() {
        let line_no = index + 1;
        let line = raw_line.trim_end();
        if line.trim() == PAGE_BREAK_MARKER {
            flush_pending(&mut pending, &mut blocks, &mut next_id, &headings, page);
            if let Some(current) = page {
                page = Some(current + 1);
            }
            continue;
        }
        if line.trim().is_empty() {
            flush_pending(&mut pending, &mut blocks, &mut next_id, &headings, page);
            continue;
        }
        if let Some((level, title)) = parse_heading(line) {
            flush_pending(&mut pending, &mut blocks, &mut next_id, &headings, page);
            while headings
                .last()
                .is_some_and(|(heading_level, _)| *heading_level >= level)
            {
                headings.pop();
            }
            headings.push((level, title.clone()));
            blocks.push(Block {
                id: next_id,
                kind: BlockKind::Heading,
                heading_path: headings_text(&headings),
                text: title,
                line_start: line_no,
                line_end: line_no,
                page,
            });
            next_id += 1;
            continue;
        }
        if starts_list_item(line) {
            // Each bullet/numbered item is its own semantic requirement.
            flush_pending(&mut pending, &mut blocks, &mut next_id, &headings, page);
            pending.push((line_no, line.to_string()));
            flush_pending(&mut pending, &mut blocks, &mut next_id, &headings, page);
            continue;
        }
        let line_is_table = line.trim_start().starts_with('|');
        let pending_is_table = pending
            .last()
            .is_some_and(|(_, pending_line)| pending_line.trim_start().starts_with('|'));
        if line_is_table != pending_is_table && !pending.is_empty() {
            flush_pending(&mut pending, &mut blocks, &mut next_id, &headings, page);
        }
        pending.push((line_no, line.to_string()));
    }
    flush_pending(&mut pending, &mut blocks, &mut next_id, &headings, page);
    blocks
}

/// Top-level document section used by the pre-analysis scope selector.
#[derive(Debug, Clone)]
pub struct TopLevelSection {
    pub key: String,
    pub title: String,
    pub line_start: usize,
    pub line_end: usize,
    pub block_count: usize,
}

/// Group document blocks into top-level sections by the first heading path
/// element. Blocks before the first heading form the preamble section.
pub fn top_level_sections(document: &DocumentRecord) -> Vec<TopLevelSection> {
    let mut sections: Vec<TopLevelSection> = Vec::new();
    for block in &document.blocks {
        let key = block
            .heading_path
            .first()
            .cloned()
            .unwrap_or_else(|| "__preamble__".to_string());
        if let Some(section) = sections.iter_mut().find(|section| section.key == key) {
            section.line_start = section.line_start.min(block.line_start);
            section.line_end = section.line_end.max(block.line_end);
            section.block_count += 1;
        } else {
            let title = if key == "__preamble__" {
                "Вступление и сокращения".to_string()
            } else {
                key.clone()
            };
            sections.push(TopLevelSection {
                key,
                title,
                line_start: block.line_start,
                line_end: block.line_end,
                block_count: 1,
            });
        }
    }
    sections
}

/// Extract requirement-like blocks in document order.
pub fn extract_requirements(document: &DocumentRecord) -> Vec<Requirement> {
    let mut scored: Vec<(usize, &Block)> = Vec::new();
    let mut fallback: Vec<(usize, &Block)> = Vec::new();
    for (index, block) in document.blocks.iter().enumerate() {
        if block.kind == BlockKind::Heading {
            continue;
        }
        let text = block.text.trim();
        if text.chars().count() < 12 {
            continue;
        }
        if is_table_separator(text) {
            continue;
        }
        fallback.push((index, block));
        let lower = text.to_lowercase();
        let modal_hits = MODAL_KEYWORDS
            .iter()
            .filter(|keyword| lower.contains(**keyword))
            .count();
        let mut score = modal_hits * 3;
        if block.kind == BlockKind::ListItem {
            score += 2;
        }
        if block.kind == BlockKind::Table {
            score += 1;
        }
        if text.chars().any(|ch| ch.is_ascii_digit()) {
            score += 1;
        }
        if lower.contains("срок") || lower.contains("этап") || lower.contains("модул")
        {
            score += 1;
        }
        if score >= 2 {
            scored.push((index, block));
        }
    }
    let mut selected = if scored.is_empty() { fallback } else { scored };
    selected.sort_by_key(|(index, _)| *index);
    selected.truncate(120);
    selected
        .into_iter()
        .map(|(_, block)| Requirement {
            block_id: block.id,
            text: truncate_chars(block.text.trim(), 1500),
            heading_path: block.heading_path.clone(),
            citation: make_citation(block),
        })
        .collect()
}

/// Build a citation with a short quote for a block.
pub fn make_citation(block: &Block) -> Citation {
    Citation {
        block_id: block.id,
        line_start: block.line_start,
        line_end: block.line_end,
        page: block.page,
        quote: truncate_chars(block.text.trim(), 220),
    }
}

pub fn truncate_chars(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    let mut result: String = value.chars().take(max_chars.saturating_sub(1)).collect();
    result.push('…');
    result
}

fn parse_heading(line: &str) -> Option<(usize, String)> {
    let trimmed = line.trim_start();
    let level = trimmed.chars().take_while(|ch| *ch == '#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &trimmed[level..];
    if !rest.starts_with(' ') {
        return None;
    }
    let title = rest.trim();
    if title.is_empty() {
        return None;
    }
    Some((level, title.to_string()))
}

fn headings_text(headings: &[(usize, String)]) -> Vec<String> {
    headings.iter().map(|(_, title)| title.clone()).collect()
}

fn starts_list_item(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
        return true;
    }
    let mut chars = trimmed.chars().peekable();
    let mut digits = 0;
    while let Some(ch) = chars.peek() {
        if ch.is_ascii_digit() {
            digits += 1;
            chars.next();
        } else {
            break;
        }
    }
    digits > 0
        && matches!(chars.peek(), Some('.') | Some(')'))
        && chars.clone().nth(1).is_some_and(|ch| ch.is_whitespace())
}

fn is_table_separator(text: &str) -> bool {
    let trimmed = text.trim();
    trimmed.starts_with('|')
        && trimmed
            .chars()
            .all(|ch| matches!(ch, '|' | '-' | ':' | ' ' | '\n'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_markdown_tracks_headings_lines_and_pages() {
        let markdown = "\
# Техническое задание

Введение в проект.

<!-- TSCEK_PAGE_BREAK -->
## Требования
- Система должна поддерживать авторизацию пользователей.
- Время отклика API не более 300 мс.

| Параметр | Значение |
| --- | --- |
| Доступность | 99,9% |
";
        let blocks = split_markdown(markdown, true);
        assert_eq!(blocks[0].kind, BlockKind::Heading);
        assert_eq!(blocks[0].line_start, 1);
        assert_eq!(blocks[0].page, Some(1));
        let requirements = blocks
            .iter()
            .find(|block| block.kind == BlockKind::ListItem)
            .expect("list item");
        assert_eq!(requirements.page, Some(2));
        assert_eq!(requirements.line_start, 7);
        assert_eq!(
            requirements.heading_path,
            vec!["Техническое задание", "Требования"]
        );
        let table = blocks
            .iter()
            .find(|block| block.kind == BlockKind::Table)
            .expect("table");
        assert_eq!(table.line_start, 10);
        assert_eq!(table.line_end, 12);
        let list_items: Vec<&Block> = blocks
            .iter()
            .filter(|block| block.kind == BlockKind::ListItem)
            .collect();
        assert_eq!(list_items.len(), 2);
        assert_eq!(list_items[1].line_start, 8);
    }

    #[test]
    fn split_markdown_without_pages_keeps_page_none() {
        let blocks = split_markdown("# Заголовок\n\nПервый абзац документа.", false);
        assert!(blocks.iter().all(|block| block.page.is_none()));
        assert_eq!(blocks.len(), 2);
    }

    #[test]
    fn truncate_chars_is_utf8_safe() {
        assert_eq!(truncate_chars("абвгд", 3), "аб…");
        assert_eq!(truncate_chars("abc", 3), "abc");
    }
}
