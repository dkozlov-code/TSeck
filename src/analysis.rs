//! LLM-driven analysis of a technical specification.
//!
//! The model evaluates every work direction separately and returns strict JSON
//! with hours, confidence, rationale, feature estimates, mismatches and risks.
//! The pipeline never substitutes heuristic hour estimates: if the configured
//! model fails or returns an invalid answer, the analysis fails with an error.

use serde::Deserialize;
use serde_json::Value;

use crate::db::now_iso;
use crate::document::{Requirement, extract_requirements, make_citation, truncate_chars};
use crate::llm::{LlmConnector, PromptSettings, build_connector, extract_json_object};
use crate::model::{
    AnalysisReport, Citation, ConnectorSettings, Direction, DirectionEstimate, DocumentRecord,
    MismatchItem, RequirementEstimate, RiskItem, RiskSeverity, TeamMember,
};

/// Progress report emitted while an analysis is running.
#[derive(Clone, Debug)]
pub struct AnalysisProgress {
    /// 1-based current stage (0 before stage planning completed).
    pub current: usize,
    pub total: usize,
    pub title: String,
    pub detail: String,
    pub steps: Vec<String>,
}

/// Run the configured LLM analysis. Any connector or model error is returned
/// to the caller; no offline/heuristic report is produced as a fallback.
pub fn analyze(
    document: &DocumentRecord,
    members: &[TeamMember],
    settings: &ConnectorSettings,
) -> Result<AnalysisReport, String> {
    analyze_with_progress(document, members, settings, |_| {})
}

/// Run the configured LLM analysis and report progress stages to `progress`.
pub fn analyze_with_progress(
    document: &DocumentRecord,
    members: &[TeamMember],
    settings: &ConnectorSettings,
    progress: impl Fn(AnalysisProgress) + Send,
) -> Result<AnalysisReport, String> {
    analyze_with_prompts(
        document,
        members,
        settings,
        &PromptSettings::default(),
        progress,
    )
}

/// Run the configured LLM analysis with user-editable direction prompts.
pub fn analyze_with_prompts(
    document: &DocumentRecord,
    members: &[TeamMember],
    settings: &ConnectorSettings,
    prompts: &PromptSettings,
    progress: impl Fn(AnalysisProgress) + Send,
) -> Result<AnalysisReport, String> {
    prompts.validate()?;
    let connector = build_connector(settings)?;
    let model = settings.active_model();
    analyze_connector_with_progress(
        document,
        members,
        connector.as_ref(),
        &model,
        prompts,
        &progress,
    )
}

/// Analysis with an explicitly supplied connector (used by tests and callers
/// that want to control the transport).
pub fn analyze_with_connector(
    document: &DocumentRecord,
    members: &[TeamMember],
    connector: &dyn LlmConnector,
) -> Result<AnalysisReport, String> {
    analyze_connector_with_progress(
        document,
        members,
        connector,
        connector.name(),
        &PromptSettings::default(),
        &|_| {},
    )
}

fn analyze_connector_with_progress(
    document: &DocumentRecord,
    members: &[TeamMember],
    connector: &dyn LlmConnector,
    model_label: &str,
    prompts: &PromptSettings,
    progress: &dyn Fn(AnalysisProgress),
) -> Result<AnalysisReport, String> {
    let candidates = extract_requirements(document);
    if candidates.is_empty() {
        return Err("В документе не найдено требований для анализа".to_string());
    }

    // Keyword-based direction routing only decides which candidate block list
    // is sent to each direction prompt. All hours, confidence values, feature
    // estimates, risks and mismatches come from the model response.
    let candidate_directions: Vec<Direction> = candidates
        .iter()
        .map(|requirement| {
            let combined = format!(
                "{} {}",
                requirement.heading_path.join(" "),
                requirement.text
            );
            detect_direction(&combined).0
        })
        .collect();

    let plan: Vec<(Direction, Vec<usize>)> = Direction::ALL
        .into_iter()
        .map(|direction| {
            let relevant: Vec<usize> = candidates
                .iter()
                .enumerate()
                .filter(|(index, _)| candidate_directions[*index] == direction)
                .map(|(index, _)| index)
                .collect();
            (direction, relevant)
        })
        .collect();
    let mut steps = vec!["Подготовка требований".to_string()];
    for (direction, relevant) in &plan {
        if !relevant.is_empty() {
            steps.push(format!("Оценка направления «{}»", direction.title()));
        }
    }
    steps.push("Сборка отчёта".to_string());
    let total_steps = steps.len();
    progress(AnalysisProgress {
        current: 1,
        total: total_steps,
        title: steps[0].clone(),
        detail: format!(
            "Извлечено требований: {} · активных направлений: {}",
            candidates.len(),
            plan.iter()
                .filter(|(_, relevant)| !relevant.is_empty())
                .count()
        ),
        steps: steps.clone(),
    });

    let mut requirements: Vec<RequirementEstimate> = Vec::new();
    let mut directions: Vec<DirectionEstimate> = Vec::new();
    let mut risks: Vec<RiskItem> = Vec::new();
    let mut mismatches: Vec<MismatchItem> = Vec::new();
    let mut current_step = 1usize;

    for (direction, relevant) in plan {
        if relevant.is_empty() {
            directions.push(DirectionEstimate {
                direction,
                hours: 0.0,
                confidence: 0.0,
                requirement_count: 0,
                rationale: "Нет требований по этому направлению".to_string(),
            });
            continue;
        }
        current_step += 1;
        progress(AnalysisProgress {
            current: current_step,
            total: total_steps,
            title: steps[current_step - 1].clone(),
            detail: format!("{model_label} оценивает работы, часы, риски и несоответствия"),
            steps: steps.clone(),
        });

        let user_prompt =
            build_direction_user_prompt(document, direction, members, &candidates, &relevant);
        let raw = connector
            .complete(&prompts.system_prompt(direction), &user_prompt)
            .map_err(|error| format!("Направление «{}»: {error}", direction.title()))?;
        let answer = parse_direction_answer(&raw).map_err(|error| {
            format!(
                "Направление «{}»: некорректный ответ: {error}",
                direction.title()
            )
        })?;
        if !answer.hours.is_finite() || answer.hours < 0.0 {
            return Err(format!(
                "Направление «{}»: некорректная оценка часов",
                direction.title()
            ));
        }

        let LlmDirectionAnswer {
            hours: answer_hours,
            confidence: answer_confidence,
            rationale,
            estimates,
            mismatches: answer_mismatches,
            risks: answer_risks,
        } = answer;

        let mut dir_features: Vec<RequirementEstimate> = Vec::new();
        for item in estimates {
            if !item.hours.is_finite() || item.hours <= 0.0 {
                continue;
            }
            let Some(index) = relevant
                .iter()
                .copied()
                .find(|&index| candidates[index].block_id == item.block_id)
            else {
                continue;
            };
            let candidate = &candidates[index];
            if dir_features
                .iter()
                .any(|feature| feature.block_id == candidate.block_id)
            {
                continue;
            }
            dir_features.push(RequirementEstimate {
                id: String::new(),
                block_id: candidate.block_id,
                text: candidate.text.clone(),
                direction,
                hours: round_half(item.hours.clamp(0.5, 10_000.0)),
                confidence: clamp_confidence(item.confidence),
                citation: candidate.citation.clone(),
            });
        }

        let feature_sum: f32 = dir_features.iter().map(|feature| feature.hours).sum();
        let hours = if answer_hours > 0.0 {
            round_half(answer_hours.clamp(0.5, 100_000.0))
        } else {
            round_half(feature_sum)
        };
        if hours > 0.0 && dir_features.is_empty() {
            return Err(format!(
                "Оценка направления «{}» получена без списка фич",
                direction.title()
            ));
        }

        let confidence = if answer_confidence.is_finite() && answer_confidence > 0.0 {
            clamp_confidence(answer_confidence)
        } else if !dir_features.is_empty() {
            weighted_confidence(&dir_features)
        } else {
            0.0
        };
        let rationale = if rationale.trim().is_empty() {
            "Обоснование не указано".to_string()
        } else {
            truncate_chars(rationale.trim(), 500)
        };

        for mismatch in answer_mismatches {
            let missing: Vec<String> = mismatch
                .missing
                .into_iter()
                .map(|value| truncate_chars(value.trim(), 80))
                .filter(|value| !value.is_empty())
                .take(8)
                .collect();
            if missing.is_empty() {
                continue;
            }
            let Some(block) = document
                .blocks
                .iter()
                .find(|block| block.id == mismatch.block_id)
            else {
                return Err(format!(
                    "Направление «{}»: несоответствие ссылается на несуществующий блок {}",
                    direction.title(),
                    mismatch.block_id
                ));
            };
            let item = MismatchItem {
                title: format!("Несоответствие профилю · {}", direction.title()),
                detail: format!("В профиле команды не указано: {}.", missing.join(", ")),
                missing_skills: missing,
                citations: vec![make_citation(block)],
            };
            if !mismatches.iter().any(|existing| {
                existing.title.eq_ignore_ascii_case(&item.title)
                    && existing.missing_skills == item.missing_skills
            }) {
                mismatches.push(item);
            }
        }

        for risk in answer_risks {
            let mut citations: Vec<Citation> = Vec::new();
            for block_id in risk.block_ids {
                if let Some(block) = document.blocks.iter().find(|block| block.id == block_id)
                    && !citations
                        .iter()
                        .any(|citation: &Citation| citation.block_id == block_id)
                {
                    citations.push(make_citation(block));
                }
            }
            if citations.is_empty() {
                return Err(format!(
                    "Направление «{}»: риск без корректной ссылки на блок ТЗ",
                    direction.title()
                ));
            }
            let title = if risk.title.trim().is_empty() {
                "Риск по ТЗ".to_string()
            } else {
                truncate_chars(risk.title.trim(), 120)
            };
            let item = RiskItem {
                title,
                detail: truncate_chars(risk.detail.trim(), 700),
                severity: parse_severity(&risk.severity),
                citations,
            };
            if !risks
                .iter()
                .any(|existing| existing.title.eq_ignore_ascii_case(&item.title))
            {
                risks.push(item);
            }
        }

        let count = dir_features.len();
        requirements.extend(dir_features);
        directions.push(DirectionEstimate {
            direction,
            hours,
            confidence: clamp_confidence(confidence),
            requirement_count: count,
            rationale,
        });
    }

    for (index, requirement) in requirements.iter_mut().enumerate() {
        requirement.id = format!("R-{:03}", index + 1);
    }

    current_step += 1;
    progress(AnalysisProgress {
        current: current_step.min(total_steps),
        total: total_steps,
        title: steps.last().cloned().unwrap_or_default(),
        detail: "Считаю вероятность, уверенность и собираю отчёт".to_string(),
        steps: steps.clone(),
    });

    let total_hours = round1(directions.iter().map(|item| item.hours).sum::<f32>());
    if total_hours <= 0.0 {
        return Err("Не удалось оценить трудозатраты (0 часов)".to_string());
    }

    let summary = String::new();
    let probability_formula = String::new();
    let mut report = AnalysisReport {
        document_id: document.id,
        document_name: document.name.clone(),
        generated_at: now_iso(),
        provider: connector.name().to_string(),
        used_llm: true,
        summary,
        total_hours,
        probability: 0.0,
        coverage: 0.0,
        confidence: 0.0,
        risk_score: 0.0,
        probability_formula,
        directions,
        requirements,
        mismatches,
        risks,
        warnings: Vec::new(),
    };
    refresh_report_metrics(&mut report, document, members);
    Ok(report)
}

/// Recalculate probability, coverage and summary from the report contents.
/// Used after analysis and when loading older saved reports so their forecast
/// reflects the current calculation rules.
pub fn refresh_report_metrics(
    report: &mut AnalysisReport,
    document: &DocumentRecord,
    members: &[TeamMember],
) {
    let total_hours = report.total_hours.max(0.1);
    let confidence = report
        .directions
        .iter()
        .map(|item| item.confidence * item.hours)
        .sum::<f32>()
        / total_hours;

    let candidate_blocks = extract_requirements(document);
    let mut expected_blocks: Vec<usize> = Vec::new();
    for candidate in &candidate_blocks {
        if !expected_blocks.contains(&candidate.block_id) {
            expected_blocks.push(candidate.block_id);
        }
    }
    let mut assessed_blocks: Vec<usize> = Vec::new();
    for requirement in &report.requirements {
        if expected_blocks.contains(&requirement.block_id)
            && !assessed_blocks.contains(&requirement.block_id)
        {
            assessed_blocks.push(requirement.block_id);
        }
    }
    let coverage = if expected_blocks.is_empty() {
        0.0
    } else {
        (assessed_blocks.len() as f32 / expected_blocks.len() as f32).clamp(0.0, 1.0)
    };
    let coverage = (coverage * 100.0).round() / 100.0;

    let mut risk_score = 0.0f32;
    for risk in &report.risks {
        risk_score += match risk.severity {
            RiskSeverity::High => 0.04,
            RiskSeverity::Medium => 0.02,
            RiskSeverity::Low => 0.01,
        };
    }
    risk_score += report.mismatches.len().min(6) as f32 * 0.015;
    if members.is_empty() {
        risk_score += 0.2;
    }
    let risk_score = (risk_score.clamp(0.0, 0.2) * 100.0).round() / 100.0;

    let team_factor = if members.is_empty() { 0.8 } else { 1.0 };
    let coverage_factor = 0.8 + 0.2 * coverage;
    let confidence_factor = 0.65 + 0.35 * confidence;
    let probability = ((coverage_factor * confidence_factor * (1.0 - risk_score) * team_factor)
        .clamp(0.0, 1.0)
        * 1000.0)
        .round()
        / 1000.0;

    report.coverage = coverage;
    report.confidence = clamp_confidence(confidence);
    report.risk_score = risk_score;
    report.probability = probability;
    report.summary = format!(
        "Оценка: {:.1} ч, вероятность выполнения {:.0}%, уверенность {:.0}%, покрытие {:.0}%. \
         Рисков: {}, несоответствий профилю: {}.",
        report.total_hours,
        probability * 100.0,
        report.confidence * 100.0,
        coverage * 100.0,
        report.risks.len(),
        report.mismatches.len()
    );
    report.probability_formula = format!(
        "вероятность = (0.8 + 0.2 × покрытие ({coverage:.2})) × (0.65 + 0.35 × уверенность ({confidence:.2})) \
         × (1 − риск ({risk_score:.2})) × командный коэффициент ({team_factor:.2}) = {probability:.3}"
    );
}

fn weighted_confidence(features: &[RequirementEstimate]) -> f32 {
    let weight: f32 = features.iter().map(|item| item.hours.max(0.5)).sum();
    if weight <= 0.0 {
        0.0
    } else {
        features
            .iter()
            .map(|item| item.confidence * item.hours.max(0.5))
            .sum::<f32>()
            / weight
    }
}

fn detect_direction(text: &str) -> (Direction, usize) {
    let lower = text.to_lowercase();
    let mut best = (Direction::Backend, 0usize);
    for direction in Direction::ALL {
        let matches = direction
            .requirement_keywords()
            .iter()
            .filter(|keyword| mention(&lower, keyword))
            .count();
        if matches > best.1 {
            best = (direction, matches);
        }
    }
    best
}

fn build_direction_user_prompt(
    document: &DocumentRecord,
    direction: Direction,
    members: &[TeamMember],
    candidates: &[Requirement],
    relevant: &[usize],
) -> String {
    let profile = if members.is_empty() {
        "Профиль команды не заполнен.".to_string()
    } else {
        members
            .iter()
            .map(|member| format!("- {}: {}", member.role, member.stack))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut blocks = String::new();
    for index in relevant {
        let requirement = &candidates[*index];
        blocks.push_str(&format!(
            "[block_id={} | {} | требование {}]\n{}\n\n",
            requirement.block_id,
            requirement.citation.anchor_label(),
            index + 1,
            truncate_chars(&requirement.text, 1200)
        ));
    }
    format!(
        "Документ: {}\nНаправление: {}\n\nПрофиль команды:\n{}\n\nТребования и блоки для оценки:\n{}\n\
         Оцени только направление «{}» и верни JSON по заданной схеме. В estimates перечисли все фичи, \
         которые ты оценил, с их block_id и часами; если требований по направлению нет — верни hours: 0 \
         и пустые массивы.",
        document.name,
        direction.title(),
        profile,
        blocks,
        direction.title()
    )
}

#[derive(Debug, Deserialize, Default)]
struct LlmDirectionAnswer {
    #[serde(default)]
    hours: f32,
    #[serde(default)]
    confidence: f32,
    #[serde(default)]
    rationale: String,
    #[serde(default)]
    estimates: Vec<LlmEstimate>,
    #[serde(default)]
    mismatches: Vec<LlmMismatch>,
    #[serde(default)]
    risks: Vec<LlmRisk>,
}

#[derive(Debug, Deserialize)]
struct LlmEstimate {
    block_id: usize,
    #[serde(default)]
    hours: f32,
    #[serde(default)]
    confidence: f32,
}

#[derive(Debug, Deserialize)]
struct LlmMismatch {
    block_id: usize,
    #[serde(default)]
    missing: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct LlmRisk {
    #[serde(default)]
    block_ids: Vec<usize>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    detail: String,
    #[serde(default)]
    severity: String,
}

fn parse_direction_answer(raw: &str) -> Result<LlmDirectionAnswer, String> {
    let value: Value = extract_json_object(raw)?;
    serde_json::from_value(value).map_err(|error| format!("схема ответа: {error}"))
}

fn parse_severity(value: &str) -> RiskSeverity {
    match value.trim().to_lowercase().as_str() {
        "high" | "высокий" | "критический" => RiskSeverity::High,
        "low" | "низкий" => RiskSeverity::Low,
        _ => RiskSeverity::Medium,
    }
}

fn mention(haystack_lower: &str, keyword: &str) -> bool {
    let keyword = keyword.trim().to_lowercase();
    if keyword.is_empty() {
        return false;
    }
    if keyword.chars().count() <= 3 && keyword.chars().all(|ch| ch.is_ascii_alphanumeric()) {
        haystack_lower
            .split(|ch: char| !ch.is_alphanumeric())
            .any(|token| token == keyword)
    } else {
        haystack_lower.contains(&keyword)
    }
}

fn clamp_confidence(value: f32) -> f32 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 100.0).round() / 100.0
    } else {
        0.0
    }
}

fn round_half(value: f32) -> f32 {
    (value * 2.0).round() / 2.0
}

fn round1(value: f32) -> f32 {
    (value * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Block, BlockKind, Citation, ConnectorSettings, LlmProvider};
    use std::sync::Mutex;

    fn document() -> DocumentRecord {
        let markdown = "\
# Техническое задание

## Требования к системе
- Система должна поддерживать авторизацию пользователей и роли доступа.
- Время отклика API не более 200 мс при нагрузке 100 RPS.
- Срок реализации первого этапа — 30 дней.
- Срок запуска продукта — 90 дней.

## Тестирование и приёмка
- Необходимо провести автотесты критичных сценариев и приёмочное тестирование.
";
        let blocks = crate::document::split_markdown(markdown, false);
        DocumentRecord {
            id: 1,
            name: "ТЗ.txt".to_string(),
            source_path: "/tmp/ТЗ.txt".to_string(),
            format: "txt".to_string(),
            markdown: markdown.to_string(),
            blocks,
            created_at: "2026-01-01T00:00:00Z".to_string(),
        }
    }

    fn members() -> Vec<TeamMember> {
        vec![
            TeamMember {
                id: 1,
                role: "Frontend-разработчик".to_string(),
                stack: "React, TypeScript, HTML, CSS; опыт 4 года".to_string(),
            },
            TeamMember {
                id: 2,
                role: "Backend-разработчик".to_string(),
                stack: "Python, FastAPI, PostgreSQL, Docker; опыт 6 лет".to_string(),
            },
        ]
    }

    struct MockConnector {
        calls: Mutex<Vec<String>>,
    }

    impl MockConnector {
        fn new() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl LlmConnector for MockConnector {
        fn name(&self) -> &'static str {
            "Mock LLM"
        }

        fn complete(&self, _system: &str, user: &str) -> Result<String, String> {
            self.calls.lock().unwrap().push(user.to_string());
            let block_id = user
                .split("block_id=")
                .nth(1)
                .and_then(|rest| rest.split(' ').next())
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            Ok(format!(
                "```json\n{{\"hours\": 24, \"confidence\": 0.8, \"rationale\": \"Mock оценка\", \"estimates\": [{{\"block_id\": {block_id}, \"hours\": 10, \"confidence\": 0.85}}], \"mismatches\": [{{\"block_id\": {block_id}, \"missing\": [\"Kubernetes\"]}}], \"risks\": [{{\"block_ids\": [{block_id}], \"title\": \"Mock риск\", \"detail\": \"Проверить интеграцию\", \"severity\": \"high\"}}]}}\n```"
            ))
        }
    }

    #[test]
    fn llm_analysis_produces_directions_features_risks_and_mismatches() {
        let mock = MockConnector::new();
        let report = analyze_with_connector(&document(), &members(), &mock).expect("analysis");
        assert!(report.used_llm);
        assert_eq!(report.provider, "Mock LLM");
        assert!(report.warnings.is_empty());
        assert!(!mock.calls.lock().unwrap().is_empty());
        assert!(report.total_hours > 0.0);
        assert!(report.probability >= 0.0 && report.probability <= 1.0);
        assert!(report.probability_formula.contains("покрытие"));
        assert!(!report.requirements.is_empty());
        assert!(report.requirements.iter().all(|item| {
            item.id.starts_with('R') && item.citation.line_start >= 1 && item.hours > 0.0
        }));
        assert!(
            report
                .directions
                .iter()
                .any(|direction| direction.hours == 24.0 && direction.rationale == "Mock оценка")
        );
        let risk = report
            .risks
            .iter()
            .find(|risk| risk.title == "Mock риск")
            .expect("mock risk");
        assert_eq!(risk.severity, RiskSeverity::High);
        assert_eq!(risk.citations.len(), 1);
        assert!(risk.citations[0].line_start >= 1);
        assert!(report.mismatches.iter().any(|item| {
            item.missing_skills == vec!["Kubernetes".to_string()] && item.citations.len() == 1
        }));
    }

    #[test]
    fn custom_direction_prompt_is_passed_to_connector() {
        struct Capture {
            systems: Mutex<Vec<String>>,
        }
        impl LlmConnector for Capture {
            fn name(&self) -> &'static str {
                "Capture LLM"
            }
            fn complete(&self, system: &str, user: &str) -> Result<String, String> {
                self.systems.lock().unwrap().push(system.to_string());
                let block_id = user
                    .split("block_id=")
                    .nth(1)
                    .and_then(|rest| rest.split(' ').next())
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(0);
                Ok(format!(
                    r#"{{"hours": 8, "confidence": 0.8, "estimates": [{{"block_id": {block_id}, "hours": 8, "confidence": 0.8}}], "mismatches": [], "risks": []}}"#
                ))
            }
        }
        let mut prompts = PromptSettings::default();
        prompts.config_mut(Direction::Backend).buffer_percent = 35;
        let capture = Capture {
            systems: Mutex::new(Vec::new()),
        };
        let report = analyze_connector_with_progress(
            &document(),
            &members(),
            &capture,
            "capture-model",
            &prompts,
            &|_| {},
        )
        .expect("analysis");
        assert!(report.used_llm);
        let systems = capture.systems.lock().unwrap();
        assert!(systems.iter().any(|system| {
            system == &prompts.system_prompt(Direction::Backend) && system.contains("запас 35%")
        }));
        assert!(systems.iter().any(|system| {
            Direction::ALL
                .into_iter()
                .any(|direction| system == &crate::llm::direction_system_prompt(direction))
        }));
    }

    #[test]
    fn refresh_metrics_keeps_probability_realistic_with_many_risks() {
        let mock = MockConnector::new();
        let mut report = analyze_with_connector(&document(), &members(), &mock).expect("analysis");
        let base_risk = report.risks[0].clone();
        for index in 0..12 {
            let mut risk = base_risk.clone();
            risk.title = format!("Риск {index}");
            risk.severity = RiskSeverity::High;
            report.risks.push(risk);
        }
        let base_mismatch = report.mismatches[0].clone();
        for index in 0..8 {
            let mut mismatch = base_mismatch.clone();
            mismatch.missing_skills = vec![format!("Навык {index}")];
            report.mismatches.push(mismatch);
        }
        report.probability = 0.01;
        report.coverage = 0.13;
        report.risk_score = 0.9;
        refresh_report_metrics(&mut report, &document(), &members());
        assert!(report.coverage > 0.4, "coverage was {}", report.coverage);
        assert!(report.risk_score <= 0.2, "risk was {}", report.risk_score);
        assert!(
            report.probability > 0.4 && report.probability < 0.8,
            "probability was {}",
            report.probability
        );
        assert!(report.probability_formula.contains("0.8 + 0.2"));
        assert!(report.summary.contains("покрытие"));
    }

    #[test]
    fn model_error_fails_analysis_without_fallback_report() {
        struct Broken;
        impl LlmConnector for Broken {
            fn name(&self) -> &'static str {
                "Broken LLM"
            }
            fn complete(&self, _: &str, _: &str) -> Result<String, String> {
                Err("сеть недоступна".to_string())
            }
        }
        let error = analyze_with_connector(&document(), &members(), &Broken).unwrap_err();
        assert!(
            error.contains("сеть недоступна"),
            "unexpected error: {error}"
        );
        assert!(!error.contains("базовая оценка"));
    }

    #[test]
    fn invalid_json_fails_analysis() {
        struct Invalid;
        impl LlmConnector for Invalid {
            fn name(&self) -> &'static str {
                "Invalid LLM"
            }
            fn complete(&self, _: &str, _: &str) -> Result<String, String> {
                Ok("не json".to_string())
            }
        }
        let error = analyze_with_connector(&document(), &members(), &Invalid).unwrap_err();
        assert!(
            error.contains("некорректный ответ"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn hours_without_feature_estimates_fails_analysis() {
        struct EmptyFeatures;
        impl LlmConnector for EmptyFeatures {
            fn name(&self) -> &'static str {
                "Empty features LLM"
            }
            fn complete(&self, _: &str, _: &str) -> Result<String, String> {
                Ok(r#"{"hours": 12, "confidence": 0.7, "estimates": [], "mismatches": [], "risks": []}"#.to_string())
            }
        }
        let error = analyze_with_connector(&document(), &members(), &EmptyFeatures).unwrap_err();
        assert!(
            error.contains("без списка фич"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn risk_without_valid_citation_fails_analysis() {
        struct RiskWithoutBlock;
        impl LlmConnector for RiskWithoutBlock {
            fn name(&self) -> &'static str {
                "Risk LLM"
            }
            fn complete(&self, _: &str, user: &str) -> Result<String, String> {
                let block_id = user
                    .split("block_id=")
                    .nth(1)
                    .and_then(|rest| rest.split(' ').next())
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(0);
                Ok(format!(
                    r#"{{"hours": 8, "confidence": 0.6, "estimates": [{{"block_id": {block_id}, "hours": 8, "confidence": 0.6}}], "risks": [{{"block_ids": [999999], "title": "x", "detail": "y", "severity": "high"}}]}}"#
                ))
            }
        }
        let error = analyze_with_connector(&document(), &members(), &RiskWithoutBlock).unwrap_err();
        assert!(
            error.contains("без корректной ссылки"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn missing_contractor_key_fails_before_analysis() {
        let settings = ConnectorSettings {
            provider: LlmProvider::OpenAi,
            openai_base_url: "https://api.openai.com/v1".to_string(),
            openai_api_key: String::new(),
            ..ConnectorSettings::default()
        };
        let error = analyze(&document(), &members(), &settings).unwrap_err();
        assert!(error.contains("ключ доступа"), "unexpected error: {error}");
    }

    #[test]
    fn progress_reports_ordered_stages() {
        let mock = MockConnector::new();
        let updates = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let collected = updates.clone();
        let report = analyze_connector_with_progress(
            &document(),
            &members(),
            &mock,
            "mock-model",
            &PromptSettings::default(),
            &move |progress: AnalysisProgress| {
                collected.lock().unwrap().push(progress);
            },
        )
        .expect("analysis");
        assert!(report.used_llm);
        let updates = updates.lock().unwrap();
        assert!(updates.len() >= 3);
        let first = &updates[0];
        let last = updates.last().unwrap();
        assert_eq!(first.current, 1);
        assert_eq!(last.current, last.total);
        assert_eq!(last.title, "Сборка отчёта");
        assert_eq!(first.steps.len(), first.total);
        assert!(
            updates
                .windows(2)
                .all(|pair| pair[1].current >= pair[0].current)
        );
        assert!(
            updates
                .iter()
                .any(|update| update.title.contains("Оценка направления"))
        );
    }

    #[test]
    fn report_serialization_roundtrip() {
        let mock = MockConnector::new();
        let report = analyze_with_connector(&document(), &members(), &mock).expect("analysis");
        let json = serde_json::to_string(&report).unwrap();
        let restored: AnalysisReport = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.total_hours, report.total_hours);
        assert_eq!(restored.risks.len(), report.risks.len());
        assert_eq!(restored.requirements.len(), report.requirements.len());
        let _ = (
            Block {
                id: 0,
                kind: BlockKind::Paragraph,
                heading_path: Vec::new(),
                text: String::new(),
                line_start: 1,
                line_end: 1,
                page: None,
            },
            Citation {
                block_id: 0,
                line_start: 1,
                line_end: 1,
                page: None,
                quote: String::new(),
            },
        );
    }
}
