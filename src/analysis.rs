use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use serde_json::Value;

use crate::db::now_iso;
use crate::document::{Requirement, extract_requirements, make_citation, truncate_chars};
use crate::llm::{LlmConnector, build_connector, direction_system_prompt, extract_json_object};
use crate::model::{
    AnalysisReport, Citation, ConnectorSettings, Direction, DirectionEstimate, DocumentRecord,
    MismatchItem, RequirementEstimate, RiskItem, RiskSeverity, TeamMember,
};

const COMPLEXITY_KEYWORDS: &[&str] = &[
    "интеграц",
    "микросервис",
    "миграц",
    "высоконагруж",
    "безопасност",
    "шифрован",
    "отказоустойчив",
    "24/7",
    "sso",
    "алгоритм",
    "машинн",
    "искусственн",
    "нейросет",
    "аналитик",
    "реалтайм",
    "реальное время",
    "геолокац",
    "платеж",
    "платёж",
    "эквайринг",
    "маркировк",
    "импорт",
    "экспорт",
    "уведомлен",
    "ролев",
    "аудит",
];

const MODAL_WORDS: &[&str] = &[
    "должен",
    "должна",
    "должно",
    "должны",
    "необходимо",
    "требуется",
    "обеспечить",
    "must",
    "shall",
    "required",
];

/// Run the configured analysis pipeline (heuristic + optional LLM).
pub fn analyze(
    document: &DocumentRecord,
    members: &[TeamMember],
    settings: &ConnectorSettings,
) -> AnalysisReport {
    let mut warnings = Vec::new();
    let connector = match build_connector(settings) {
        Ok(connector) => connector,
        Err(error) => {
            warnings.push(format!("Модель не использована: {error}"));
            None
        }
    };
    let mut report = analyze_with_connector(document, members, settings, connector.as_deref());
    warnings.extend(report.warnings);
    report.warnings = warnings;
    report
}

/// Analysis with an explicitly supplied connector (used by tests and callers
/// that want to control the transport).
pub fn analyze_with_connector(
    document: &DocumentRecord,
    members: &[TeamMember],
    _settings: &ConnectorSettings,
    connector: Option<&dyn LlmConnector>,
) -> AnalysisReport {
    let requirements = extract_requirements(document);
    let mut warnings = Vec::new();
    let profile_lower = members
        .iter()
        .map(|member| format!("{} {}", member.role, member.stack))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();

    let mut estimates: Vec<RequirementEstimate> = requirements
        .iter()
        .enumerate()
        .map(|(index, requirement)| {
            let combined = format!(
                "{} {}",
                requirement.heading_path.join(" "),
                requirement.text
            );
            let (direction, matches) = detect_direction(&combined);
            let (hours, confidence) = heuristic_hours(&requirement.text, matches);
            RequirementEstimate {
                id: format!("R-{:03}", index + 1),
                block_id: requirement.block_id,
                text: requirement.text.clone(),
                direction,
                hours,
                confidence,
                citation: requirement.citation.clone(),
            }
        })
        .collect();

    let mut llm_overrides: HashMap<Direction, LlmDirectionOverride> = HashMap::new();
    let mut llm_risks: Vec<RiskItem> = Vec::new();
    let mut llm_mismatches: Vec<MismatchItem> = Vec::new();
    let mut used_llm = false;

    if let Some(connector) = connector {
        for direction in Direction::ALL {
            let relevant: Vec<usize> = estimates
                .iter()
                .enumerate()
                .filter(|(_, estimate)| estimate.direction == direction)
                .map(|(index, _)| index)
                .collect();
            if relevant.is_empty() {
                continue;
            }
            let user_prompt = build_direction_user_prompt(
                document,
                direction,
                members,
                &requirements,
                &estimates,
                &relevant,
            );
            let system_prompt = direction_system_prompt(direction);
            let raw = match connector.complete(&system_prompt, &user_prompt) {
                Ok(raw) => raw,
                Err(error) => {
                    warnings.push(format!(
                        "Модель [{}/{}]: {error}; использована базовая оценка",
                        connector.name(),
                        direction.title()
                    ));
                    continue;
                }
            };
            let answer = match parse_direction_answer(&raw) {
                Ok(answer) => answer,
                Err(error) => {
                    warnings.push(format!(
                        "Модель [{}/{}]: некорректный ответ ({error}); использована базовая оценка",
                        connector.name(),
                        direction.title()
                    ));
                    continue;
                }
            };
            if !answer.hours.is_finite() || answer.hours <= 0.0 {
                warnings.push(format!(
                    "Модель [{}/{}]: вернула 0 часов при наличии требований; использована базовая оценка",
                    connector.name(),
                    direction.title()
                ));
                continue;
            }
            used_llm = true;
            llm_overrides.insert(
                direction,
                LlmDirectionOverride {
                    hours: answer.hours.clamp(0.0, 100_000.0),
                    confidence: clamp_confidence(answer.confidence),
                    rationale: if answer.rationale.trim().is_empty() {
                        "Оценка получена от LLM".to_string()
                    } else {
                        truncate_chars(answer.rationale.trim(), 500)
                    },
                },
            );
            for item in answer.estimates {
                if let Some(index) = relevant
                    .iter()
                    .copied()
                    .find(|&i| estimates[i].block_id == item.block_id)
                    && item.hours.is_finite()
                    && item.hours > 0.0
                {
                    let estimate = &mut estimates[index];
                    estimate.hours = round_half(item.hours.clamp(0.5, 10_000.0));
                    estimate.confidence = clamp_confidence(item.confidence);
                }
            }
            for mismatch in answer.mismatches {
                let Some(block) = document
                    .blocks
                    .iter()
                    .find(|block| block.id == mismatch.block_id)
                else {
                    continue;
                };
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
                llm_mismatches.push(MismatchItem {
                    title: format!("Несоответствие профилю · {}", direction.title()),
                    detail: format!("LLM отмечает нехватку в профиле: {}.", missing.join(", ")),
                    missing_skills: missing,
                    citations: vec![make_citation(block)],
                });
            }
            for risk in answer.risks {
                let mut citations = Vec::new();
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
                    warnings.push(format!(
                        "LLM [{}]: риск без корректной ссылки на блок пропущен ({})",
                        direction.title(),
                        truncate_chars(risk.title.trim(), 80)
                    ));
                    continue;
                }
                let title = if risk.title.trim().is_empty() {
                    "Риск, отмеченный LLM".to_string()
                } else {
                    truncate_chars(risk.title.trim(), 120)
                };
                llm_risks.push(RiskItem {
                    title,
                    detail: truncate_chars(risk.detail.trim(), 700),
                    severity: parse_severity(&risk.severity),
                    citations,
                });
            }
        }
    }

    let mut risks = heuristic_risks(document, &requirements, &estimates);
    for risk in llm_risks {
        if !risks
            .iter()
            .any(|existing| existing.title.eq_ignore_ascii_case(&risk.title))
        {
            risks.push(risk);
        }
    }
    let mut mismatches = heuristic_mismatches(members, &profile_lower, &estimates);
    for mismatch in llm_mismatches {
        if !mismatches.iter().any(|existing| {
            existing.title.eq_ignore_ascii_case(&mismatch.title)
                && existing.missing_skills == mismatch.missing_skills
        }) {
            mismatches.push(mismatch);
        }
    }

    let mut directions = Vec::with_capacity(Direction::ALL.len());
    for direction in Direction::ALL {
        let items: Vec<&RequirementEstimate> = estimates
            .iter()
            .filter(|estimate| estimate.direction == direction)
            .collect();
        let count = items.len();
        let heuristic_sum: f32 = items.iter().map(|item| item.hours).sum();
        let weighted_confidence = if count == 0 {
            0.0
        } else {
            let weight: f32 = items.iter().map(|item| item.hours.max(0.5)).sum();
            items
                .iter()
                .map(|item| item.confidence * item.hours.max(0.5))
                .sum::<f32>()
                / weight.max(0.01)
        };
        let (hours, confidence, rationale) = match llm_overrides.get(&direction) {
            Some(over) => (
                round_half(over.hours),
                over.confidence,
                over.rationale.clone(),
            ),
            None if count == 0 => (0.0, 0.0, "Нет требований по этому направлению".to_string()),
            None => (
                round_half(heuristic_sum),
                weighted_confidence,
                format!("Эвристика: {count} треб., сложность и объём учтены по ключевым словам"),
            ),
        };
        directions.push(DirectionEstimate {
            direction,
            hours,
            confidence: clamp_confidence(confidence),
            requirement_count: count,
            rationale,
        });
    }

    let total_hours = round1(directions.iter().map(|item| item.hours).sum::<f32>());
    let confidence = if total_hours > 0.0 {
        directions
            .iter()
            .map(|item| item.confidence * item.hours)
            .sum::<f32>()
            / total_hours
    } else {
        0.0
    };
    let content_blocks = document
        .blocks
        .iter()
        .filter(|block| {
            !matches!(block.kind, crate::model::BlockKind::Heading) && !block.text.trim().is_empty()
        })
        .count();
    let coverage = if content_blocks == 0 {
        0.0
    } else {
        ((estimates.len() as f32 / content_blocks as f32).min(1.0) * 100.0).round() / 100.0
    };

    let mut risk_score = 0.0f32;
    for risk in &risks {
        risk_score += match risk.severity {
            RiskSeverity::High => 0.16,
            RiskSeverity::Medium => 0.09,
            RiskSeverity::Low => 0.04,
        };
    }
    risk_score += mismatches.len().min(6) as f32 * 0.07;
    if members.is_empty() {
        risk_score += 0.2;
    }
    let risk_score = (risk_score.clamp(0.0, 0.9) * 100.0).round() / 100.0;

    let team_factor = if members.is_empty() { 0.7 } else { 1.0 };
    let probability = if estimates.is_empty() {
        0.0
    } else {
        ((coverage * (0.35 + 0.65 * confidence) * (1.0 - risk_score) * team_factor).clamp(0.0, 1.0)
            * 1000.0)
            .round()
            / 1000.0
    };

    let summary = if estimates.is_empty() {
        "В документе не выделено требований: анализ часов и выполнимости невозможен.".to_string()
    } else {
        format!(
            "Оценка: {:.1} ч, вероятность выполнения {:.0}%, уверенность {:.0}%, покрытие {:.0}%. \
             Рисков: {}, несоответствий профилю: {}.",
            total_hours,
            probability * 100.0,
            confidence * 100.0,
            coverage * 100.0,
            risks.len(),
            mismatches.len()
        )
    };

    let probability_formula = format!(
        "вероятность = покрытие ({coverage:.2}) × (0.35 + 0.65 × уверенность ({confidence:.2})) \
         × (1 − риск ({risk_score:.2})) × командный коэффициент ({team_factor:.2}) = {probability:.3}"
    );

    let provider_name = match (used_llm, connector) {
        (true, Some(connector)) => connector.name().to_string(),
        (false, Some(connector)) => format!("Эвристика (LLM {} не ответил)", connector.name()),
        (false, None) => "Эвристика (без LLM)".to_string(),
        (true, None) => "Эвристика (без LLM)".to_string(),
    };

    AnalysisReport {
        document_id: document.id,
        document_name: document.name.clone(),
        generated_at: now_iso(),
        provider: provider_name,
        used_llm,
        summary,
        total_hours,
        probability,
        coverage,
        confidence: clamp_confidence(confidence),
        risk_score,
        probability_formula,
        directions,
        requirements: estimates,
        mismatches,
        risks,
        warnings,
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

fn heuristic_hours(text: &str, matches: usize) -> (f32, f32) {
    let lower = text.to_lowercase();
    let words = lower.split_whitespace().count();
    let mut hours = 4.0 + (words as f32 / 12.0).min(10.0);
    let mut complexity = 0usize;
    for keyword in COMPLEXITY_KEYWORDS {
        if lower.contains(keyword) {
            complexity += 1;
        }
    }
    hours += complexity.min(5) as f32 * 4.0;
    if matches >= 2 {
        hours += 2.0;
    }
    if text.contains(';') || text.lines().count() > 1 {
        hours += 1.5;
    }
    let modal = MODAL_WORDS.iter().any(|keyword| lower.contains(keyword));
    let confidence = (0.45 + 0.05 * matches as f32 + if modal { 0.12 } else { 0.0 }).min(0.88);
    (round_half(hours.clamp(2.0, 400.0)), confidence)
}

fn heuristic_risks(
    document: &DocumentRecord,
    requirements: &[Requirement],
    estimates: &[RequirementEstimate],
) -> Vec<RiskItem> {
    let mut risks = Vec::new();

    // Different deadlines / durations across requirements.
    let mut deadlines: Vec<(f32, String, Citation)> = Vec::new();
    for requirement in requirements {
        for (days, raw) in extract_deadlines(&requirement.text) {
            if !deadlines
                .iter()
                .any(|(known, _, _)| (*known - days).abs() < 0.01)
            {
                deadlines.push((days, raw, requirement.citation.clone()));
            }
        }
    }
    if deadlines.len() >= 2 {
        deadlines.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let min = deadlines[0].0;
        let max = deadlines[deadlines.len() - 1].0;
        let labels: Vec<String> = deadlines
            .iter()
            .map(|(days, raw, citation)| {
                format!("{raw} (~{days:.0} дн., {})", citation.anchor_label())
            })
            .collect();
        let citations: Vec<Citation> = deadlines
            .iter()
            .take(4)
            .map(|(_, _, citation)| citation.clone())
            .collect();
        risks.push(RiskItem {
            title: "Разные сроки в требованиях".to_string(),
            detail: format!(
                "В ТЗ встречаются разные сроки/длительности: {}. Проверьте, не противоречат ли они друг другу и относятся ли к разным этапам.",
                labels.join("; ")
            ),
            severity: if max / min.max(0.5) >= 2.0 {
                RiskSeverity::High
            } else {
                RiskSeverity::Medium
            },
            citations,
        });
    }

    // «не более X» vs «не менее Y» within one heading and unit.
    let mut bounds: BTreeMap<(String, String), Vec<Bound>> = BTreeMap::new();
    for requirement in requirements {
        for bound in extract_bounds(requirement) {
            bounds
                .entry((bound.heading.clone(), bound.unit.clone()))
                .or_default()
                .push(bound);
        }
    }
    for ((heading, unit), group) in bounds {
        let less = group.iter().filter(|bound| bound.less).min_by(|a, b| {
            a.value
                .partial_cmp(&b.value)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let greater = group.iter().filter(|bound| !bound.less).max_by(|a, b| {
            a.value
                .partial_cmp(&b.value)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if let (Some(less), Some(greater)) = (less, greater)
            && less.value < greater.value
        {
            risks.push(RiskItem {
                title: "Противоречивые числовые ограничения".to_string(),
                detail: format!(
                    "В разделе «{}» одновременно указано «не более {}» и «не менее {}» ({unit}). Условия несовместимы.",
                    heading, less.raw, greater.raw
                ),
                severity: RiskSeverity::High,
                citations: vec![less.citation.clone(), greater.citation.clone()],
            });
        }
    }

    // Missing measurable sections.
    let lower = document.markdown.to_lowercase();
    let first_citation = estimates.first().map(|item| item.citation.clone());
    let mut add_missing = |title: &str, detail: &str, severity: RiskSeverity| {
        risks.push(RiskItem {
            title: title.to_string(),
            detail: detail.to_string(),
            severity,
            citations: first_citation.iter().cloned().collect(),
        });
    };
    if !any_phrase(
        &lower,
        &[
            "приемк",
            "приёмк",
            "приемочн",
            "приёмочн",
            "критерии приемки",
            "критерии приёмки",
        ],
    ) {
        add_missing(
            "Не описаны приёмочные критерии",
            "В ТЗ не найдено критериев приёмки результата. Это создаёт риск споров при сдаче и увеличивает резерв часов.",
            RiskSeverity::Medium,
        );
    }
    if !any_phrase(&lower, &["тестир", "испытан", "qa", "контроль качества"])
    {
        add_missing(
            "Не описан объём тестирования",
            "В ТЗ отсутствуют требования к тестированию и контролю качества; оценка QA может быть занижена.",
            RiskSeverity::Low,
        );
    } else if !estimates
        .iter()
        .any(|estimate| estimate.direction == Direction::Qa)
    {
        add_missing(
            "Тестирование упомянуто без отдельных требований",
            "В документе есть слова о тестировании, но не выделено требований для оценки QA-направления.",
            RiskSeverity::Low,
        );
    }
    if !any_phrase(
        &lower,
        &["безопасн", "защит", "шифрован", "разграничен", "доступ"],
    ) {
        add_missing(
            "Не описаны требования безопасности",
            "В ТЗ не найдено требований к защите данных и разграничению доступа. Проверьте это до фиксации оценки.",
            RiskSeverity::Medium,
        );
    }
    if !any_phrase(
        &lower,
        &[
            "производительн",
            "нагрузк",
            "отклик",
            "sla",
            "доступност",
            "99,",
            "99.",
            "rps",
        ],
    ) {
        add_missing(
            "Нет измеримых требований к производительности",
            "Не указаны нагрузка, время отклика или доступность. Без них нельзя подтвердить выполнимость контракта.",
            RiskSeverity::Low,
        );
    }

    risks
}

fn heuristic_mismatches(
    members: &[TeamMember],
    profile_lower: &str,
    estimates: &[RequirementEstimate],
) -> Vec<MismatchItem> {
    let mut mismatches = Vec::new();
    for direction in Direction::ALL {
        let items: Vec<&RequirementEstimate> = estimates
            .iter()
            .filter(|estimate| estimate.direction == direction)
            .collect();
        if items.is_empty() {
            continue;
        }
        let first_citation = items[0].citation.clone();
        let required_text = items
            .iter()
            .map(|item| item.text.to_lowercase())
            .collect::<Vec<_>>()
            .join("\n");
        let missing: Vec<String> = {
            let mut missing = Vec::new();
            for keyword in direction.profile_keywords() {
                let keyword = keyword.trim();
                if mention(&required_text, keyword) && !mention(profile_lower, keyword) {
                    let label = keyword.to_lowercase();
                    if !missing.contains(&label) {
                        missing.push(label);
                    }
                }
                if missing.len() >= 6 {
                    break;
                }
            }
            missing
        };

        if members.is_empty() {
            let citations = vec![first_citation];
            mismatches.push(MismatchItem {
                title: format!("Профиль команды не заполнен · {}", direction.title()),
                detail: format!(
                    "Для направления «{}» не указаны сотрудники. Добавьте должности и описание стека/опыта в профиль команды.",
                    direction.title()
                ),
                missing_skills: missing,
                citations,
            });
            continue;
        }

        let has_role = members.iter().any(|member| {
            let text = format!("{} {}", member.role, member.stack).to_lowercase();
            direction
                .profile_keywords()
                .iter()
                .any(|keyword| mention(&text, keyword))
        });
        if !has_role {
            let mut skills = missing;
            if skills.is_empty() {
                skills.push("профильный специалист".to_string());
            }
            mismatches.push(MismatchItem {
                title: format!("В команде не заявлена роль · {}", direction.title()),
                detail: format!(
                    "В профиле команды нет специалиста, закрывающего направление «{}».",
                    direction.title()
                ),
                missing_skills: skills,
                citations: vec![first_citation],
            });
        } else if !missing.is_empty() {
            let citation = items
                .iter()
                .find(|item| {
                    let lower = item.text.to_lowercase();
                    missing.iter().any(|skill| mention(&lower, skill))
                })
                .map(|item| item.citation.clone())
                .unwrap_or(first_citation);
            mismatches.push(MismatchItem {
                title: format!("Профиль не покрывает стек · {}", direction.title()),
                detail: format!(
                    "В требованиях направления «{}» упомянуты технологии/компетенции, которых нет в описании профиля: {}.",
                    direction.title(),
                    missing.join(", ")
                ),
                missing_skills: missing,
                citations: vec![citation],
            });
        }
    }
    mismatches
}

fn build_direction_user_prompt(
    document: &DocumentRecord,
    direction: Direction,
    members: &[TeamMember],
    _requirements: &[Requirement],
    estimates: &[RequirementEstimate],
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
        let estimate = &estimates[*index];
        blocks.push_str(&format!(
            "[block_id={} | {} | {} | {}]\n{}\n\n",
            estimate.block_id,
            estimate.citation.anchor_label(),
            estimate.id,
            direction.title(),
            truncate_chars(&estimate.text, 900)
        ));
    }
    format!(
        "Документ: {}\nНаправление: {}\n\nПрофиль команды:\n{}\n\nТребования и блоки для оценки:\n{}\n\
         Оцени только направление «{}» и верни JSON по заданной схеме.",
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

struct LlmDirectionOverride {
    hours: f32,
    confidence: f32,
    rationale: String,
}

fn parse_direction_answer(raw: &str) -> Result<LlmDirectionAnswer, String> {
    let value: Value = extract_json_object(raw)?;
    serde_json::from_value(value).map_err(|error| format!("схема ответа: {error}"))
}

struct Bound {
    less: bool,
    value: f32,
    raw: String,
    unit: String,
    heading: String,
    citation: Citation,
}

fn extract_bounds(requirement: &Requirement) -> Vec<Bound> {
    let lower = requirement.text.to_lowercase();
    let mut result = Vec::new();
    for (marker, less) in [("не более", true), ("не менее", false)] {
        let mut offset = 0usize;
        while let Some(position) = lower[offset..].find(marker) {
            let start = offset + position + marker.len();
            offset = start;
            let tail = &lower[start..];
            let words: Vec<&str> = tail.split_whitespace().take(3).collect();
            if words.len() < 2 {
                continue;
            }
            let number_token =
                words[0].trim_matches(|ch: char| !ch.is_ascii_digit() && ch != ',' && ch != '.');
            let value = number_token.replace(',', ".").parse::<f32>().ok();
            let unit_raw = words[1].trim_matches(|ch: char| !ch.is_alphabetic());
            if let Some(value) = value
                && value.is_finite()
                && value > 0.0
                && unit_raw.chars().count() >= 2
            {
                result.push(Bound {
                    less,
                    value,
                    raw: format!("{} {}", words[0], unit_raw),
                    unit: unit_raw.to_string(),
                    heading: requirement.heading_path.join(" / "),
                    citation: requirement.citation.clone(),
                });
            }
        }
    }
    result
}

fn extract_deadlines(text: &str) -> Vec<(f32, String)> {
    let lower = text.to_lowercase();
    if !any_phrase(
        &lower,
        &[
            "срок",
            "этап",
            "выполн",
            "реализ",
            "постав",
            "запуск",
            "готовност",
            "не позднее",
            "не более",
        ],
    ) {
        return Vec::new();
    }
    let words: Vec<&str> = lower.split_whitespace().collect();
    let mut result = Vec::new();
    for index in 0..words.len() {
        let token =
            words[index].trim_matches(|ch: char| !ch.is_ascii_digit() && ch != ',' && ch != '.');
        let Some(number) = token.parse::<f32>().ok().filter(|value| *value > 0.0) else {
            continue;
        };
        let next = words.get(index + 1).copied().unwrap_or("");
        let unit = next.trim_matches(|ch: char| !ch.is_alphabetic());
        let days = if unit.starts_with("дн") || unit.starts_with("день") || unit.starts_with("дня")
        {
            number
        } else if unit.starts_with("недел") {
            number * 7.0
        } else if unit.starts_with("месяц") {
            number * 30.0
        } else if unit.starts_with("час") {
            number / 24.0
        } else {
            continue;
        };
        if result
            .iter()
            .any(|(known, _): &(f32, String)| (*known - days).abs() < 0.01)
        {
            continue;
        }
        result.push((days, format!("{} {}", words[index], unit)));
    }
    result
}

fn any_phrase(haystack: &str, phrases: &[&str]) -> bool {
    phrases.iter().any(|phrase| haystack.contains(phrase))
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
    use crate::model::{
        Block, BlockKind, Citation, ConnectorSettings, DocumentRecord, LlmProvider, TeamMember,
    };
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

    fn settings() -> ConnectorSettings {
        ConnectorSettings {
            provider: LlmProvider::Heuristic,
            ..ConnectorSettings::default()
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

    #[test]
    fn heuristic_analysis_produces_bounded_estimate_with_citations() {
        let report = analyze(&document(), &members(), &settings());
        assert!(!report.used_llm);
        assert!(report.total_hours > 0.0);
        assert!(!report.requirements.is_empty());
        assert!(report.probability >= 0.04 && report.probability <= 1.0);
        assert!(!report.directions.is_empty());
        assert!(
            report
                .directions
                .iter()
                .any(|direction| direction.direction == Direction::Backend && direction.hours > 0.0)
        );
        assert!(report.requirements.iter().all(|estimate| {
            estimate.citation.line_start >= 1 && !estimate.citation.quote.is_empty()
        }));
        assert!(report.risks.iter().any(|risk| risk.title.contains("сроки")));
        assert!(report.probability_formula.contains("покрытие"));
    }

    #[test]
    fn empty_team_profile_is_reported_as_mismatch() {
        let report = analyze(&document(), &[], &settings());
        assert!(!report.mismatches.is_empty());
        assert!(
            report
                .mismatches
                .iter()
                .any(|item| item.title.contains("не заполнен"))
        );
        assert!(report.probability < analyze(&document(), &members(), &settings()).probability);
    }

    #[test]
    fn missing_profile_stack_is_reported() {
        let team = vec![TeamMember {
            id: 1,
            role: "Менеджер проектов".to_string(),
            stack: "Jira, переговоры".to_string(),
        }];
        let report = analyze(&document(), &team, &settings());
        assert!(
            report
                .mismatches
                .iter()
                .any(|item| item.title.contains("не заявлена роль"))
        );
    }

    #[test]
    fn detects_conflicting_numeric_constraints() {
        let mut doc = document();
        doc.blocks.push(Block {
            id: 99,
            kind: BlockKind::ListItem,
            heading_path: vec!["Требования к системе".to_string()],
            text: "Размер файла не более 5 МБ.".to_string(),
            line_start: 20,
            line_end: 20,
            page: None,
        });
        doc.blocks.push(Block {
            id: 100,
            kind: BlockKind::ListItem,
            heading_path: vec!["Требования к системе".to_string()],
            text: "Размер файла не менее 10 МБ.".to_string(),
            line_start: 21,
            line_end: 21,
            page: None,
        });
        doc.markdown
            .push_str("\n- Размер файла не более 5 МБ.\n- Размер файла не менее 10 МБ.\n");
        let requirements = extract_requirements(&doc);
        let estimates: Vec<RequirementEstimate> = requirements
            .iter()
            .enumerate()
            .map(|(index, requirement)| RequirementEstimate {
                id: format!("R-{:03}", index + 1),
                block_id: requirement.block_id,
                text: requirement.text.clone(),
                direction: Direction::Backend,
                hours: 4.0,
                confidence: 0.6,
                citation: requirement.citation.clone(),
            })
            .collect();
        let risks = heuristic_risks(&doc, &requirements, &estimates);
        assert!(
            risks
                .iter()
                .any(|risk| risk.title.contains("числовые ограничения"))
        );
    }

    struct MockConnector {
        calls: Mutex<Vec<String>>,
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
                "```json\n{{\"hours\": 24, \"confidence\": 0.8, \"rationale\": \"Mock оценка\", \"estimates\": [{{\"block_id\": {block_id}, \"hours\": 10, \"confidence\": 0.85}}], \"mismatches\": [], \"risks\": [{{\"block_ids\": [{block_id}], \"title\": \"Mock риск\", \"detail\": \"Проверить интеграцию\", \"severity\": \"medium\"}}]}}\n```"
            ))
        }
    }

    #[test]
    fn mock_llm_overrides_hours_and_adds_risk_with_citation() {
        let mock = MockConnector {
            calls: Mutex::new(Vec::new()),
        };
        let report = analyze_with_connector(&document(), &members(), &settings(), Some(&mock));
        assert!(report.used_llm);
        assert_eq!(report.provider, "Mock LLM");
        assert!(!mock.calls.lock().unwrap().is_empty());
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
        assert_eq!(risk.citations.len(), 1);
        assert!(risk.citations[0].line_start >= 1);
    }

    #[test]
    fn broken_llm_falls_back_to_heuristic_with_warning() {
        struct Broken;
        impl LlmConnector for Broken {
            fn name(&self) -> &'static str {
                "Broken LLM"
            }
            fn complete(&self, _: &str, _: &str) -> Result<String, String> {
                Err("сеть недоступна".to_string())
            }
        }
        let report = analyze_with_connector(&document(), &members(), &settings(), Some(&Broken));
        assert!(!report.used_llm);
        assert!(report.total_hours > 0.0);
        assert!(
            report
                .warnings
                .iter()
                .any(|warning| warning.contains("сеть недоступна"))
        );
    }

    #[test]
    fn deadline_parser_normalizes_units() {
        let days = extract_deadlines("Срок реализации — 4 недели, запуск не позднее 60 дней.");
        assert!(days.iter().any(|(value, _)| (*value - 28.0).abs() < 0.01));
        assert!(days.iter().any(|(value, _)| (*value - 60.0).abs() < 0.01));
    }

    #[test]
    fn report_serialization_roundtrip() {
        let report = analyze(&document(), &members(), &settings());
        let json = serde_json::to_string(&report).unwrap();
        let restored: AnalysisReport = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.total_hours, report.total_hours);
        assert_eq!(restored.risks.len(), report.risks.len());
        let _ = Citation {
            block_id: 0,
            line_start: 1,
            line_end: 1,
            page: None,
            quote: String::new(),
        };
    }
}
