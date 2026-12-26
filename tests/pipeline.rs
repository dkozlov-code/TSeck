use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use tseck::analysis;
use tseck::db::Store;
use tseck::document;
use tseck::llm::{ConfidenceMode, LlmConnector, PromptSettings, RiskMode};
use tseck::model::{
    BlockKind, ConnectorSettings, Direction, DocumentRecord, LlmProvider, RiskSeverity, TeamMember,
};
use tseck::report;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn temp_path(name: &str) -> PathBuf {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("tseck-it-{}-{id}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir.join(name)
}

struct MockLlm;

impl LlmConnector for MockLlm {
    fn name(&self) -> &'static str {
        "Mock LLM"
    }
    fn complete(&self, _system: &str, user: &str) -> Result<String, String> {
        let block_id = user
            .split("block_id=")
            .nth(1)
            .and_then(|rest| rest.split(' ').next())
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        Ok(format!(
            r#"{{"hours": 12, "confidence": 0.8, "rationale": "Mock оценка", "estimates": [{{"block_id": {block_id}, "hours": 10, "confidence": 0.8}}], "mismatches": [], "risks": [{{"block_ids": [{block_id}], "title": "Mock риск", "detail": "Проверить интеграцию", "severity": "high"}}]}}"#
        ))
    }
}

fn markdown_fixture() -> &'static str {
    "\
# Техническое задание на портал

## Общие требования
- Система должна поддерживать авторизацию пользователей и роли доступа.
- Необходимо обеспечить время отклика API не более 300 мс при нагрузке 100 RPS.
- Срок реализации первого этапа — 30 дней.
- Срок запуска портала — 90 дней.

## Требования к функциям
1. Frontend на React и TypeScript должен отображать дашборд с графиками.
2. Backend на Python/FastAPI должен хранить данные в PostgreSQL.
3. Необходимо настроить CI/CD в Docker и мониторинг в Kubernetes.
4. Нужно провести автотесты критичных сценариев в Playwright и приёмочное тестирование.
5. Аналитик должен собрать метрики продукта и дашборд отчётности.
"
}

fn sample_team() -> Vec<TeamMember> {
    vec![
        TeamMember {
            id: 1,
            role: "Frontend-разработчик".to_string(),
            stack: "React, TypeScript, HTML, CSS; 4 года".to_string(),
        },
        TeamMember {
            id: 2,
            role: "Backend-разработчик".to_string(),
            stack: "Python, FastAPI, PostgreSQL, Docker; 6 лет".to_string(),
        },
    ]
}

#[test]
fn sqlite_store_keeps_profile_settings_documents_and_analysis() {
    let db_path = temp_path("tseck.db");
    let store = Store::open(&db_path).expect("store");

    let member = store
        .add_member("Backend-разработчик", "Python, FastAPI")
        .expect("add member");
    assert_eq!(store.list_members().unwrap().len(), 1);
    store
        .update_member(
            member.id,
            "Backend-разработчик",
            "Python, FastAPI, PostgreSQL",
        )
        .expect("update member");
    assert!(
        store.list_members().unwrap()[0]
            .stack
            .contains("PostgreSQL")
    );

    let settings = ConnectorSettings {
        provider: LlmProvider::OpenAi,
        openai_base_url: "http://localhost:11434/v1".to_string(),
        openai_model: "local-model".to_string(),
        ..Default::default()
    };
    store.save_settings(&settings).expect("save settings");
    let loaded = store.load_settings().expect("load settings");
    assert_eq!(loaded.provider, LlmProvider::OpenAi);
    assert_eq!(loaded.openai_base_url, "http://localhost:11434/v1");

    assert_eq!(
        store.load_theme().expect("load default theme"),
        tseck::theme::ThemeId::OneDarkPro
    );
    store
        .save_theme(tseck::theme::ThemeId::Nord)
        .expect("save theme");
    assert_eq!(
        store.load_theme().expect("load saved theme"),
        tseck::theme::ThemeId::Nord
    );
    assert!(!store.load_llm_ready().expect("fresh onboarding flag"));
    store.mark_llm_ready().expect("mark llm ready");
    assert!(store.load_llm_ready().expect("persisted onboarding flag"));

    let mut prompts = PromptSettings::default();
    assert!(!prompts.any_custom());
    let backend = prompts.config_mut(Direction::Backend);
    backend.buffer_percent = 30;
    backend.risk_mode = RiskMode::Balanced;
    backend.confidence_mode = ConfidenceMode::Conservative;
    store.save_prompt_settings(&prompts).expect("save prompts");
    let loaded_prompts = store.load_prompt_settings().expect("load prompts");
    assert_eq!(
        loaded_prompts.config(Direction::Backend),
        prompts.config(Direction::Backend)
    );
    assert!(
        loaded_prompts
            .system_prompt(Direction::Backend)
            .contains("запас 30%")
    );
    assert!(loaded_prompts.is_custom(Direction::Backend));
    assert!(!loaded_prompts.is_custom(Direction::Frontend));
    store
        .save_prompt_settings(&PromptSettings::default())
        .expect("reset prompts");
    assert!(!store.load_prompt_settings().unwrap().any_custom());

    let blocks = document::split_markdown(markdown_fixture(), false);
    let parsed = document::ParsedDocument {
        name: "tz.md".to_string(),
        source_path: "/virtual/tz.md".to_string(),
        format: "md".to_string(),
        markdown: markdown_fixture().to_string(),
        blocks,
    };
    let record = store.insert_document(&parsed).expect("insert document");
    assert!(record.id > 0);
    assert_eq!(store.list_documents().unwrap().len(), 1);
    let loaded_doc = store.get_document(record.id).unwrap().expect("document");
    assert_eq!(loaded_doc.name, "tz.md");

    let team = store.list_members().unwrap();
    let report = analysis::analyze_with_connector(&loaded_doc, &team, &MockLlm).expect("analysis");
    store.save_analysis(&report).expect("save analysis");
    let latest = store.latest_analysis().unwrap().expect("latest analysis");
    assert_eq!(latest.document_id, loaded_doc.id);
    assert_eq!(latest.total_hours, report.total_hours);

    store.delete_document(record.id).expect("delete document");
    assert!(store.latest_analysis().unwrap().is_none());

    store.delete_member(member.id).expect("delete member");
    assert!(store.list_members().unwrap().is_empty());
    let _ = std::fs::remove_dir_all(db_path.parent().unwrap());
}

#[test]
fn docling_parses_markdown_file_into_requirements() {
    let path = temp_path("tz.md");
    std::fs::write(&path, markdown_fixture()).expect("write fixture");

    let parsed = document::parse_file(&path).expect("parse markdown via docling");
    assert_eq!(parsed.format, "md");
    assert!(parsed.markdown.contains("авторизацию"));
    assert!(parsed.blocks.len() >= 4);
    assert!(
        parsed
            .blocks
            .iter()
            .any(|block| block.kind == BlockKind::Heading)
    );

    let record = DocumentRecord {
        id: 1,
        name: parsed.name.clone(),
        source_path: parsed.source_path.clone(),
        format: parsed.format.clone(),
        markdown: parsed.markdown.clone(),
        blocks: parsed.blocks.clone(),
        created_at: "2026-01-01T00:00:00Z".to_string(),
    };
    let requirements = document::extract_requirements(&record);
    assert!(requirements.len() >= 3);
    assert!(
        requirements
            .iter()
            .all(|item| item.citation.line_start >= 1)
    );
    assert!(
        requirements
            .iter()
            .any(|item| item.text.contains("авторизацию"))
    );

    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn report_pdf_passes_back_through_docling_with_page_anchor() {
    let blocks = document::split_markdown(markdown_fixture(), true);
    let document = DocumentRecord {
        id: 42,
        name: "tz.md".to_string(),
        source_path: "/virtual/tz.md".to_string(),
        format: "md".to_string(),
        markdown: markdown_fixture().to_string(),
        blocks,
        created_at: "2026-01-01T00:00:00Z".to_string(),
    };
    let report =
        analysis::analyze_with_connector(&document, &sample_team(), &MockLlm).expect("analysis");
    assert!(!report.requirements.is_empty());
    assert!(
        report.risks.iter().any(
            |risk| risk.severity == RiskSeverity::High || risk.severity == RiskSeverity::Medium
        )
    );

    let pdf_bytes = report::render_pdf(&report).expect("render report PDF");
    assert!(pdf_bytes.starts_with(b"%PDF-"));
    let pdf_path = temp_path("report.pdf");
    std::fs::write(&pdf_path, pdf_bytes).expect("write PDF");

    let parsed = document::parse_file(&pdf_path).expect("parse generated PDF via docling");
    assert_eq!(parsed.format, "pdf");
    assert!(!parsed.blocks.is_empty());
    assert!(parsed.markdown.contains("TSeck") || parsed.markdown.contains("Отчёт"));
    assert!(parsed.blocks.iter().any(|block| block.page == Some(1)));

    let _ = std::fs::remove_dir_all(pdf_path.parent().unwrap());
}
