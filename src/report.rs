use typst_as_lib::TypstEngine;

use crate::document::truncate_chars;
use crate::model::{AnalysisReport, Citation, Direction, RiskSeverity};

const FONT_REGULAR: &[u8] = include_bytes!("../assets/fonts/OpenMono-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/OpenMono-Bold.ttf");

/// Rendered PDF plus one vector preview per page (used by the in-app preview).
pub struct PdfPreview {
    pub pdf: Vec<u8>,
    pub page_svgs: Vec<String>,
}

/// Compile the report, generate its PDF and SVG previews for every page.
pub fn render_pdf_preview(report: &AnalysisReport) -> Result<PdfPreview, String> {
    let source = render_typst(report);
    let engine = TypstEngine::builder()
        .main_file(source)
        .fonts([FONT_REGULAR, FONT_BOLD])
        .build();
    let compiled = engine.compile::<typst_layout::PagedDocument>();
    let document = compiled.output.map_err(|error| {
        format!(
            "Не удалось собрать отчёт: {error}{}",
            if compiled.warnings.is_empty() {
                String::new()
            } else {
                format!(" (предупреждений: {})", compiled.warnings.len())
            }
        )
    })?;
    let pdf = typst_pdf::pdf(&document, &typst_pdf::PdfOptions::default())
        .map_err(|error| format!("Не удалось сохранить PDF: {error:?}"))?;
    let page_svgs = document
        .pages()
        .iter()
        .map(|page| typst_svg::svg(page, &typst_svg::SvgOptions::default()))
        .collect();
    Ok(PdfPreview { pdf, page_svgs })
}

/// Render the audit report to PDF bytes with Typst, fully offline.
pub fn render_pdf(report: &AnalysisReport) -> Result<Vec<u8>, String> {
    Ok(render_pdf_preview(report)?.pdf)
}

/// Build the Typst source for a report. Light print palette (One Light-like) + OpenMono.
pub fn render_typst(report: &AnalysisReport) -> String {
    let mut out = String::new();
    out.push_str(
        r##"#set page(paper: "a4", margin: (x: 1.7cm, y: 1.6cm), fill: rgb("#ffffff"))
#set text(font: "OpenMono", size: 9pt, lang: "ru", fill: rgb("#24292f"))
#set par(leading: 0.72em, spacing: 1em)
#set heading(numbering: none)
#let accent = rgb("#0969da")
#let muted = rgb("#57606a")
#let hairline = rgb("#d0d7de")
#let surface = rgb("#f6f8fa")
#let paper = rgb("#f6f8fa")
#let bright = rgb("#1f2328")
#let card(title, value, note) = block(width: 100%, fill: surface, stroke: 0.7pt + hairline, radius: 5pt, inset: 9pt)[
  #text(size: 7.5pt, fill: muted)[#title] \
  #v(3pt)
  #text(size: 17pt, weight: "bold", fill: bright)[#value] \
  #v(2pt)
  #text(size: 7.5pt, fill: muted)[#note]
]
#set table(stroke: none)
"##,
    );

    out.push_str(&format!(
        "#text(size: 8pt, fill: accent, weight: \"bold\")[TSeck · АУДИТ ТЕХНИЧЕСКОГО ЗАДАНИЯ]\n\
         #v(5pt)\n\
         #text(size: 19pt, weight: \"bold\", fill: bright)[Отчёт о выполнимости ТЗ]\n\
         #v(4pt)\n\
         #text(size: 8.5pt, fill: muted)[{} · сформирован {}]\n\
         #v(10pt)\n",
        escape(&report.document_name),
        escape(&human_date(&report.generated_at))
    ));

    // KPI cards.
    out.push_str(&format!(
        "#grid(columns: (1fr, 1fr, 1fr, 1fr), column-gutter: 9pt,\n\
         card(\"Трудозатраты\", \"{:.1} ч\", \"по {} направлениям\"),\n\
         card(\"Вероятность выполнения\", \"{:.0}%\", \"с учётом рисков и уверенности\"),\n\
         card(\"Уверенность\", \"{:.0}%\", \"покрытие объёма {:.0}%\"),\n\
         card(\"Риски и несоответствия\", \"{}\", \"{} риск. · {} несоответ.\"),\n\
         )\n",
        report.total_hours,
        report
            .directions
            .iter()
            .filter(|item| item.hours > 0.0)
            .count(),
        report.probability * 100.0,
        report.confidence * 100.0,
        report.coverage * 100.0,
        report.risks.len() + report.mismatches.len(),
        report.risks.len(),
        report.mismatches.len()
    ));

    out.push_str(&format!(
        "#v(10pt)\n#block(fill: paper, stroke: 0.7pt + hairline, radius: 5pt, inset: 10pt, width: 100%)[#text(fill: bright)[{}]]\n",
        escape(&report.summary)
    ));

    section_title(&mut out, "Часы по направлениям");
    let max_hours = report
        .directions
        .iter()
        .map(|item| item.hours)
        .fold(0.0f32, f32::max)
        .max(0.1);
    out.push_str(
        "#block(width: 100%, fill: surface, stroke: 0.7pt + hairline, radius: 5pt, inset: 10pt)[\n",
    );
    for direction in Direction::ALL {
        let item = report
            .directions
            .iter()
            .find(|item| item.direction == direction);
        let (hours, confidence, count, rationale) = item
            .map(|item| {
                (
                    item.hours,
                    item.confidence,
                    item.requirement_count,
                    item.rationale.clone(),
                )
            })
            .unwrap_or((0.0, 0.0, 0, "Нет данных".to_string()));
        let pct = if hours > 0.0 {
            ((hours / max_hours) * 100.0).clamp(1.0, 100.0)
        } else {
            0.0
        };
        let fill = if hours > 0.0 {
            format!("rgb(\"#{}\")", print_direction_color(direction))
        } else {
            "hairline".to_string()
        };
        out.push_str(&format!(
            "#grid(columns: (3.2cm, 1fr, 1.8cm), column-gutter: 9pt, align: (left + horizon, left + horizon, right + horizon),\n\
             [#text(weight: \"bold\", fill: bright)[{}] \\ #text(size: 7pt, fill: muted)[{} тр. · {:.0}%]] ,\n\
             [#box(width: {:.1}%, height: 8pt, fill: {}, radius: 1.5pt)],\n\
             [#text(weight: \"bold\", fill: bright)[{:.1} ч] \\ #text(size: 7pt, fill: muted)[{:.0}%]],\n\
             )\n\
             #text(size: 7pt, fill: muted)[{}]\n\
             #v(7pt)\n",
            escape(direction.title()),
            count,
            confidence * 100.0,
            pct,
            fill,
            hours,
            confidence * 100.0,
            escape(&rationale)
        ));
    }
    out.push_str("]\n");

    // Feature list grouped by direction: every model-estimated feature with
    // approximate hours and confidence. The feature text itself is the excerpt
    // from the specification; line references are intentionally omitted in PDF.
    if !report.requirements.is_empty() {
        section_title(&mut out, "Список фич и оценка времени");
        for direction in Direction::ALL {
            let items: Vec<&crate::model::RequirementEstimate> = report
                .requirements
                .iter()
                .filter(|item| item.direction == direction)
                .collect();
            if items.is_empty() {
                continue;
            }
            let dir_hours = report
                .directions
                .iter()
                .find(|item| item.direction == direction)
                .map(|item| item.hours)
                .unwrap_or(0.0);
            out.push_str(&format!(
                "#text(size: 10pt, weight: \"bold\", fill: bright)[{} · {:.1} ч]\n#v(2pt)\n",
                escape(direction.title()),
                dir_hours
            ));
            out.push_str(
                "#table(columns: (1fr, 1.5cm, 1.25cm), inset: 4pt, stroke: 0.35pt + hairline,\n\
                 table.header([#text(size: 7pt, fill: muted)[Фича]], [#text(size: 7pt, fill: muted)[Часы]], \
                 [#text(size: 7pt, fill: muted)[Увер.]]),\n",
            );
            for requirement in items.iter().take(60) {
                out.push_str(&format!(
                    "[#text(size: 7.5pt)[{} \\ #text(size: 7pt, fill: muted)[{}]]], [{:.1}], [{:.0}%],\n",
                    escape(&truncate_chars(&requirement.text, 180)),
                    escape(&requirement.id),
                    requirement.hours,
                    requirement.confidence * 100.0,
                ));
            }
            out.push_str(")\n#v(6pt)\n");
            if items.len() > 60 {
                out.push_str(&format!(
                    "#text(size: 7pt, fill: muted)[В блок включены первые 60 из {} фич направления.]\n",
                    items.len()
                ));
            }
        }
    }

    section_title(&mut out, "Риски и противоречия");
    out.push_str("#text(size: 7.5pt, fill: muted)[Риски — это предположения и пункты для уточнения, а не вывод о невыполнимости ТЗ.]\n#v(3pt)\n");
    if report.risks.is_empty() {
        out.push_str("#text(fill: muted)[Явных рисков и противоречий не найдено.]\n");
    } else {
        for risk in &report.risks {
            let color = severity_color(risk.severity);
            out.push_str(&format!(
                "#block(width: 100%, fill: surface, stroke: (left: 2pt + {}), radius: 4pt, inset: (left: 10pt, right: 9pt, y: 8pt), above: 8pt, below: 8pt)[\n\
                 #text(weight: \"bold\", fill: bright)[{}] #text(size: 7.5pt, fill: {})[· {} риск]\n\
                 #v(3pt)\n{}\n{}\
                 ]\n",
                color,
                escape(&risk.title),
                color,
                escape(risk.severity.title()),
                escape(&risk.detail),
                citations_markup(&risk.citations)
            ));
        }
    }

    section_title(&mut out, "Несоответствия профилю команды");
    out.push_str("#text(size: 7.5pt, fill: muted)[Несоответствие — повод уточнить объём или усилить команду, а не блокировка выполнения.]\n#v(3pt)\n");
    if report.mismatches.is_empty() {
        out.push_str("#text(fill: muted)[Профиль команды покрывает найденные требования.]\n");
    } else {
        for mismatch in &report.mismatches {
            out.push_str(&format!(
                "#block(width: 100%, fill: surface, stroke: 0.6pt + hairline, radius: 4pt, inset: 9pt, above: 7pt, below: 7pt)[\n\
                 #text(weight: \"bold\", fill: bright)[{}]\n\
                 #v(3pt)\n{}\n",
                escape(&mismatch.title),
                escape(&mismatch.detail)
            ));
            if !mismatch.missing_skills.is_empty() {
                out.push_str(&format!(
                    "#v(2pt)\n#text(size: 8pt)[Не указано в профиле: #text(weight: \"bold\", fill: bright)[{}]]\n",
                    escape(&mismatch.missing_skills.join(", "))
                ));
            }
            out.push_str(&format!("{}\n]\n", citations_markup(&mismatch.citations)));
        }
    }

    section_title(&mut out, "Методика и ограничения");
    out.push_str(&format!(
        "Оценка часов по направлениям, список работ, риски и несоответствия подготовлены по тексту \
         технического задания и профилю команды. Каждая оценка и каждый риск сопровождаются \
         выдержкой из текста ТЗ.\n\
         #v(4pt)\n\
         Покрытие требований: {:.0}% · уверенность оценки: {:.0}% · вероятность выполнения: {:.0}%.\n",
        report.coverage * 100.0,
        report.confidence * 100.0,
        report.probability * 100.0
    ));
    out.push_str(
        "Оценка носит рекомендательный характер, помогает заранее увидеть риски и не заменяет \
         договорную экспертизу.\n",
    );
    out
}

fn section_title(out: &mut String, title: &str) {
    out.push_str(&format!(
        "#v(12pt)\n#text(size: 13pt, weight: \"bold\", fill: bright)[{}]\n\
         #v(3pt)\n#line(length: 100%, stroke: 0.7pt + hairline)\n#v(6pt)\n",
        escape(title)
    ));
}

fn citations_markup(citations: &[Citation]) -> String {
    if citations.is_empty() {
        return String::new();
    }
    let mut out = String::from("#v(4pt)\n");
    for citation in citations.iter().take(4) {
        out.push_str(&format!(
            "#text(size: 7.5pt, fill: muted)[«{}»]\n",
            escape(&truncate_chars(&citation.quote, 180))
        ));
    }
    out
}

fn severity_color(severity: RiskSeverity) -> &'static str {
    match severity {
        RiskSeverity::High => "rgb(\"#cf222e\")",
        RiskSeverity::Medium => "rgb(\"#9a6700\")",
        RiskSeverity::Low => "rgb(\"#1a7f37\")",
    }
}

fn print_direction_color(direction: Direction) -> &'static str {
    match direction {
        Direction::Frontend => "0969da",
        Direction::Backend => "1a7f37",
        Direction::DevOps => "8250df",
        Direction::Qa => "9a6700",
        Direction::Analytics => "1b7c83",
    }
}

fn human_date(iso: &str) -> String {
    iso.get(..10).unwrap_or(iso).to_string()
}

/// Escape user/document text for Typst markup.
pub fn escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        match ch {
            '\\' | '#' | '*' | '_' | '$' | '[' | ']' | '@' | '<' | '>' | '~' | '`' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' | '\r' | '\t' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_report() -> AnalysisReport {
        let markdown = "\
# ТЗ
- Система должна поддерживать авторизацию.
- Время отклика не более 200 мс.
- Срок реализации — 30 дней.
- Срок запуска — 90 дней.
- Нужны автотесты и приёмка.
";
        let blocks = crate::document::split_markdown(markdown, true);
        let document = crate::model::DocumentRecord {
            id: 7,
            name: "ТЗ [пилот] #1.txt".to_string(),
            source_path: "/tmp/тз.txt".to_string(),
            format: "txt".to_string(),
            markdown: markdown.to_string(),
            blocks,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        };
        let members = vec![crate::model::TeamMember {
            id: 1,
            role: "Backend-разработчик".to_string(),
            stack: "Python, API, PostgreSQL".to_string(),
        }];
        struct MockLlm;
        impl crate::llm::LlmConnector for MockLlm {
            fn name(&self) -> &'static str {
                "Mock LLM"
            }
            fn complete(&self, system: &str, user: &str) -> Result<String, String> {
                if system == crate::llm::scope_classifier_system_prompt() {
                    let groups: Vec<String> = user
                        .split("[id=")
                        .skip(1)
                        .filter_map(|part| part.split(' ').next())
                        .filter_map(|value| value.parse::<usize>().ok())
                        .map(|id| {
                            format!(
                                "{{\"id\": {id}, \"category\": \"new_work\", \"reason\": \"mock\"}}"
                            )
                        })
                        .collect();
                    return Ok(format!("{{\"groups\": [{}]}}", groups.join(",")));
                }
                if system == crate::llm::scope_verifier_system_prompt() {
                    return Ok("{\"rejected\": []}".to_string());
                }
                let block_id = user
                    .split("block_id=")
                    .nth(1)
                    .and_then(|rest| rest.split(' ').next())
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(0);
                Ok(format!(
                    r#"{{"hours": 12, "confidence": 0.8, "rationale": "Mock оценка", "estimates": [{{"block_id": {block_id}, "hours": 10, "confidence": 0.8}}], "mismatches": [], "risks": [{{"block_ids": [{block_id}], "title": "Mock риск", "detail": "Проверить интеграцию", "severity": "medium"}}]}}"#
                ))
            }
        }
        crate::analysis::analyze_with_connector(&document, &members, &MockLlm)
            .expect("mock analysis")
    }

    #[test]
    fn typst_escape_neutralizes_markup() {
        assert_eq!(escape("a#b[c]*d_e"), "a\\#b\\[c\\]\\*d\\_e");
        assert_eq!(escape("line1\nline2"), "line1 line2");
    }

    #[test]
    fn typst_source_contains_all_sections_and_escaped_data() {
        let report = sample_report();
        let source = render_typst(&report);
        assert!(source.contains("Отчёт о выполнимости ТЗ"));
        assert!(!source.contains("оценщик"));
        assert!(source.contains("Часы по направлениям"));
        assert!(source.contains("Риски и противоречия"));
        assert!(source.contains("Несоответствия профилю команды"));
        assert!(source.contains("Список фич и оценка времени"));
        assert!(!source.contains("Источник"));
        assert!(!source.contains("с номером строки"));
        assert!(!source.contains("строки "));
        assert!(source.contains("«"));
        assert!(source.contains("Система должна"));
        assert!(source.contains("ТЗ \\[пилот\\] \\#1.txt"));
        assert!(source.contains("OpenMono"));
        assert!(source.contains("#ffffff"));
        assert!(source.contains("#24292f"));
        assert!(!source.contains("#282c34"));
    }

    #[test]
    fn typst_renders_pdf_with_cyrillic_and_svg_preview() {
        let report = sample_report();
        let preview = render_pdf_preview(&report).expect("PDF preview must render");
        assert!(preview.pdf.starts_with(b"%PDF-"));
        assert!(preview.pdf.len() > 5_000);
        assert!(!preview.page_svgs.is_empty());
        assert!(preview.page_svgs.iter().all(|svg| svg.contains("<svg")));
    }
}
