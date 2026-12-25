use typst_as_lib::TypstEngine;

use crate::document::truncate_chars;
use crate::model::{AnalysisReport, Citation, Direction, RiskSeverity};
use crate::theme;

const FONT_REGULAR: &[u8] = include_bytes!("../assets/fonts/OpenMono-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/OpenMono-Bold.ttf");

/// Render the audit report to PDF bytes with Typst, fully offline.
pub fn render_pdf(report: &AnalysisReport) -> Result<Vec<u8>, String> {
    let source = render_typst(report);
    let engine = TypstEngine::builder()
        .main_file(source)
        .fonts([FONT_REGULAR, FONT_BOLD])
        .build();
    let compiled = engine.compile::<typst_layout::PagedDocument>();
    let document = compiled.output.map_err(|error| {
        format!(
            "Typst не смог собрать отчёт: {error}{}",
            if compiled.warnings.is_empty() {
                String::new()
            } else {
                format!(" (предупреждений: {})", compiled.warnings.len())
            }
        )
    })?;
    typst_pdf::pdf(&document, &typst_pdf::PdfOptions::default())
        .map_err(|error| format!("Typst PDF: {error:?}"))
}

/// Build the Typst source for a report. One Dark Pro palette + OpenMono.
pub fn render_typst(report: &AnalysisReport) -> String {
    let mut out = String::new();
    out.push_str(
        r##"#set page(paper: "a4", margin: (x: 1.7cm, y: 1.6cm), fill: rgb("#282c34"))
#set text(font: "OpenMono", size: 9pt, lang: "ru", fill: rgb("#abb2bf"))
#set par(leading: 0.72em, spacing: 1em)
#set heading(numbering: none)
#let accent = rgb("#61afef")
#let muted = rgb("#5c6370")
#let hairline = rgb("#3b4048")
#let surface = rgb("#2c313a")
#let paper = rgb("#21252b")
#let bright = rgb("#d7dae0")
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
         #text(size: 8.5pt, fill: muted)[{} · сформирован {} · оценщик: {}]\n\
         #v(10pt)\n",
        escape(&report.document_name),
        escape(&human_date(&report.generated_at)),
        escape(&report.provider)
    ));

    // KPI cards.
    out.push_str(&format!(
        "#grid(columns: (1fr, 1fr, 1fr, 1fr), column-gutter: 9pt,\n\
         card(\"Трудозатраты\", \"{:.1} ч\", \"по {} направлениям\"),\n\
         card(\"Вероятность выполнения\", \"{:.0}%\", \"покрытие × уверенность × риски\"),\n\
         card(\"Уверенность\", \"{:.0}%\", \"покрытие требований {:.0}%\"),\n\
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
        "#v(10pt)\n#block(fill: paper, stroke: 0.7pt + hairline, radius: 5pt, inset: 10pt, width: 100%)[#text(fill: bright)[{}]]\n\
         #v(3pt)\n#text(size: 7.5pt, fill: muted)[Формула: {}]\n",
        escape(&report.summary),
        escape(&report.probability_formula)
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
            format!("rgb(\"#{:06x}\")", theme::direction_color(direction))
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

    // Requirements table (limited for readability).
    if !report.requirements.is_empty() {
        section_title(&mut out, "Оценка требований");
        out.push_str(
            "#table(columns: (1.2cm, 2.1cm, 1.15cm, 1.25cm, 1fr), inset: 5pt, stroke: 0.4pt + hairline,\n\
             table.header([#text(size: 7pt, fill: muted)[ID]], [#text(size: 7pt, fill: muted)[Направление]], \
             [#text(size: 7pt, fill: muted)[Часы]], [#text(size: 7pt, fill: muted)[Увер.]], \
             [#text(size: 7pt, fill: muted)[Источник и цитата]]),\n",
        );
        for requirement in report.requirements.iter().take(45) {
            out.push_str(&format!(
                "[{}], [{}], [{:.1}], [{:.0}%], [#text(size: 7.5pt)[{} \\ #text(size: 7pt, fill: muted)[{}]]],\n",
                escape(&requirement.id),
                escape(requirement.direction.title()),
                requirement.hours,
                requirement.confidence * 100.0,
                escape(&truncate_chars(&requirement.text, 150)),
                escape(&requirement.citation.anchor_label())
            ));
        }
        out.push_str(")\n");
        if report.requirements.len() > 45 {
            out.push_str(&format!(
                "#v(4pt)\n#text(size: 7.5pt, fill: muted)[В таблицу включены первые 45 из {} требований; полный список хранится в приложении.]\n",
                report.requirements.len()
            ));
        }
    }

    section_title(&mut out, "Риски и противоречия");
    if report.risks.is_empty() {
        out.push_str("#text(fill: muted)[Явных рисков и противоречий не найдено.]\n");
    } else {
        for risk in &report.risks {
            let color = severity_color(risk.severity);
            out.push_str(&format!(
                "#block(width: 100%, fill: surface, stroke: (left: 2pt + {}), radius: 4pt, inset: (left: 10pt, right: 9pt, y: 8pt), above: 8pt, below: 8pt)[\n\
                 #text(weight: \"bold\", fill: bright)[{}] #text(size: 7.5pt, fill: {})[· риск {}]\n\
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
        "Оценка часов по направлениям и риски сформированы на основе текста технического задания; \
         каждая оценка и каждый риск привязаны к цитате с номером строки и, для PDF, страницы.\n\
         #v(4pt)\n\
         Покрытие: {:.2} · уверенность: {:.2} · риск: {:.2} · вероятность: {:.3}.\n",
        report.coverage, report.confidence, report.risk_score, report.probability
    ));
    out.push_str(
        "Оценка прозрачна: если модель недоступна, используется расчёт по объёму и ключевым словам, \
         а причина указывается в предупреждениях. Оценка не заменяет договорную экспертизу и служит \
         для раннего выявления рисков.\n",
    );
    if !report.warnings.is_empty() {
        out.push_str("#v(5pt)\n#text(size: 8pt, fill: muted)[Предупреждения:]\n");
        for warning in &report.warnings {
            out.push_str(&format!(
                "#text(size: 8pt, fill: muted)[• {}]\n",
                escape(warning)
            ));
        }
    }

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
            "#text(size: 7.5pt, fill: muted)[«{}» — {}]\n",
            escape(&truncate_chars(&citation.quote, 180)),
            escape(&citation.anchor_label())
        ));
    }
    out
}

fn severity_color(severity: RiskSeverity) -> &'static str {
    match severity {
        RiskSeverity::High => "rgb(\"#e06c75\")",
        RiskSeverity::Medium => "rgb(\"#e5c07b\")",
        RiskSeverity::Low => "rgb(\"#98c379\")",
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
        crate::analysis::analyze_with_connector(
            &document,
            &members,
            &crate::model::ConnectorSettings::default(),
            None,
        )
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
        assert!(source.contains("Часы по направлениям"));
        assert!(source.contains("Риски и противоречия"));
        assert!(source.contains("Несоответствия профилю команды"));
        assert!(source.contains("ТЗ \\[пилот\\] \\#1.txt"));
        assert!(source.contains("OpenMono"));
        assert!(source.contains("#282c34"));
    }

    #[test]
    fn typst_renders_pdf_with_cyrillic() {
        let report = sample_report();
        let pdf = render_pdf(&report).expect("PDF must render");
        assert!(pdf.starts_with(b"%PDF-"));
        assert!(pdf.len() > 5_000);
    }
}
