use std::path::{Path, PathBuf};

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Bounds, ClickEvent, ClipboardItem, Context, ExternalPaths, FocusHandle,
    Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding, KeyDownEvent, Menu,
    MenuItem, OsAction, ParentElement, PathPromptOptions, QuitMode, Render, SharedString,
    StatefulInteractiveElement, Styled, TaskExt, TitlebarOptions, Window, WindowBounds,
    WindowOptions, actions, div, px, relative, rgb, size, svg,
};
use gpui_platform::application;

use crate::VERSION;
use crate::analysis;
use crate::db::Store;
use crate::document;
use crate::llm;
use crate::model::{
    AnalysisReport, Citation, ConnectorSettings, Direction, DocumentInfo, DocumentRecord,
    LlmProvider, MismatchItem, RiskItem, RiskSeverity, TeamMember,
};
use crate::rag::{self, RagAnswer};
use crate::report;
use crate::theme;

const RADIUS_PANEL: f32 = theme::RADIUS_PANEL;
const RADIUS_ROW: f32 = theme::RADIUS_ROW;

actions!(
    tseck,
    [
        AboutApp,
        QuitApp,
        HideApp,
        HideOtherApps,
        ShowAllApps,
        MinimizeWindow,
        ZoomWindow,
        CloseWindow,
        ToggleFullscreen,
        OpenSettings,
        ToggleSidebar,
        ShowDashboard,
        ShowDocuments,
        ShowQa,
        ShowTeam,
        ShowReport,
        ShowSettings,
        CopyField,
        CutField,
        PasteField,
        SelectAllField,
        UndoField,
        RedoField,
    ]
);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Dashboard,
    Documents,
    Qa,
    Team,
    Report,
    Settings,
}

impl Tab {
    const ALL: [Tab; 6] = [
        Tab::Dashboard,
        Tab::Documents,
        Tab::Qa,
        Tab::Team,
        Tab::Report,
        Tab::Settings,
    ];

    fn key(self) -> &'static str {
        match self {
            Tab::Dashboard => "tab-dashboard",
            Tab::Documents => "tab-documents",
            Tab::Qa => "tab-qa",
            Tab::Team => "tab-team",
            Tab::Report => "tab-report",
            Tab::Settings => "tab-settings",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Tab::Dashboard => "Дашборд",
            Tab::Documents => "Документы",
            Tab::Qa => "Вопросы по ТЗ",
            Tab::Team => "Команда",
            Tab::Report => "Отчёт",
            Tab::Settings => "Настройки",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Tab::Dashboard => "icons/dashboard.svg",
            Tab::Documents => "icons/documents.svg",
            Tab::Qa => "icons/qa.svg",
            Tab::Team => "icons/team.svg",
            Tab::Report => "icons/report.svg",
            Tab::Settings => "icons/settings.svg",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FieldId {
    NewRole,
    NewStack,
    EditRole,
    EditStack,
    Question,
    OpenAiUrl,
    OpenAiModel,
    OpenAiKey,
    OpenCodeModel,
    ChatGptModel,
}

impl FieldId {
    fn key(self) -> &'static str {
        match self {
            FieldId::NewRole => "field-new-role",
            FieldId::NewStack => "field-new-stack",
            FieldId::EditRole => "field-edit-role",
            FieldId::EditStack => "field-edit-stack",
            FieldId::Question => "field-question",
            FieldId::OpenAiUrl => "field-openai-url",
            FieldId::OpenAiModel => "field-openai-model",
            FieldId::OpenAiKey => "field-openai-key",
            FieldId::OpenCodeModel => "field-opencode-model",
            FieldId::ChatGptModel => "field-chatgpt-model",
        }
    }
}

#[derive(Clone)]
struct QaEntry {
    question: String,
    answer: RagAnswer,
    document_name: String,
}

struct TseckApp {
    store: Store,
    tab: Tab,
    members: Vec<TeamMember>,
    documents: Vec<DocumentInfo>,
    active_document: Option<DocumentRecord>,
    analysis: Option<AnalysisReport>,
    settings: ConnectorSettings,
    focus_handle: FocusHandle,
    focused_field: Option<FieldId>,
    new_role: String,
    new_stack: String,
    editing_member: Option<i64>,
    edit_role: String,
    edit_stack: String,
    question_input: String,
    qa_history: Vec<QaEntry>,
    theme: theme::Theme,
    llm_ready: bool,
    sidebar_collapsed: bool,
    undo_stack: Vec<(FieldId, String)>,
    redo_stack: Vec<(FieldId, String)>,
    status: Option<String>,
    error: Option<String>,
    busy: bool,
}

impl TseckApp {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let mut error = None;
        let store = match Store::open(Store::default_path()) {
            Ok(store) => store,
            Err(open_error) => {
                error = Some(format!(
                    "Не удалось открыть базу данных: {open_error}. Используется временная."
                ));
                let fallback = std::env::temp_dir().join("tseck-fallback.db");
                Store::open(&fallback).unwrap_or_else(|fallback_error| {
                    panic!("не удалось открыть даже временную БД: {fallback_error}")
                })
            }
        };
        let members = store.list_members().unwrap_or_default();
        let documents = store.list_documents().unwrap_or_default();
        let settings = store.load_settings().unwrap_or_default();
        let theme = store.load_theme().unwrap_or_default().theme();
        let llm_ready = store.load_llm_ready().unwrap_or(false);
        let active_document = documents
            .first()
            .and_then(|info| store.get_document(info.id).ok().flatten());
        let analysis = store.latest_analysis().unwrap_or_else(|load_error| {
            error = Some(format!("Не удалось прочитать прошлый отчёт: {load_error}"));
            None
        });
        Self {
            store,
            tab: Tab::Dashboard,
            members,
            documents,
            active_document,
            analysis,
            settings,
            focus_handle,
            focused_field: None,
            new_role: String::new(),
            new_stack: String::new(),
            editing_member: None,
            edit_role: String::new(),
            edit_stack: String::new(),
            question_input: String::new(),
            qa_history: Vec::new(),
            theme,
            llm_ready,
            sidebar_collapsed: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            status: None,
            error,
            busy: false,
        }
    }

    fn field_value_mut(&mut self, field: FieldId) -> &mut String {
        match field {
            FieldId::NewRole => &mut self.new_role,
            FieldId::NewStack => &mut self.new_stack,
            FieldId::EditRole => &mut self.edit_role,
            FieldId::EditStack => &mut self.edit_stack,
            FieldId::Question => &mut self.question_input,
            FieldId::OpenAiUrl => &mut self.settings.openai_base_url,
            FieldId::OpenAiModel => &mut self.settings.openai_model,
            FieldId::OpenAiKey => &mut self.settings.openai_api_key,
            FieldId::OpenCodeModel => &mut self.settings.opencode_model,
            FieldId::ChatGptModel => &mut self.settings.chatgpt_model,
        }
    }

    fn focus_field(&mut self, field: FieldId, window: &mut Window, cx: &mut Context<Self>) {
        self.focused_field = Some(field);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.focused_field else {
            return;
        };
        let key = event.keystroke.key.as_str();
        let modifiers = &event.keystroke.modifiers;
        let command = modifiers.platform || modifiers.control;

        if command || modifiers.alt {
            return;
        }
        if key == "enter" && !self.llm_ready {
            self.complete_onboarding(cx);
            return;
        }
        if key == "enter" && field == FieldId::Question {
            self.ask_question(cx);
            return;
        }
        if key == "backspace" {
            self.record_undo(field);
            self.field_value_mut(field).pop();
            cx.notify();
            return;
        }
        if key == "escape" {
            self.focused_field = None;
            cx.notify();
            return;
        }
        if let Some(typed) = event.keystroke.key_char.as_deref()
            && !typed.is_empty()
            && !typed.chars().any(char::is_control)
        {
            self.record_undo(field);
            self.field_value_mut(field).push_str(typed);
            cx.notify();
        }
    }

    fn record_undo(&mut self, field: FieldId) {
        let snapshot = self.field_value_mut(field).clone();
        self.undo_stack.push((field, snapshot));
        if self.undo_stack.len() > 200 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn undo_field(&mut self, cx: &mut Context<Self>) {
        let Some((field, previous)) = self.undo_stack.pop() else {
            return;
        };
        let current = self.field_value_mut(field).clone();
        self.redo_stack.push((field, current));
        *self.field_value_mut(field) = previous;
        self.focused_field = Some(field);
        cx.notify();
    }

    fn redo_field(&mut self, cx: &mut Context<Self>) {
        let Some((field, next)) = self.redo_stack.pop() else {
            return;
        };
        let current = self.field_value_mut(field).clone();
        self.undo_stack.push((field, current));
        *self.field_value_mut(field) = next;
        self.focused_field = Some(field);
        cx.notify();
    }

    fn select_theme(&mut self, id: theme::ThemeId, cx: &mut Context<Self>) {
        self.theme = id.theme();
        match self.store.save_theme(id) {
            Ok(()) => {
                self.error = None;
                self.status = Some(format!("Тема: {}", self.theme.name));
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn complete_onboarding(&mut self, cx: &mut Context<Self>) {
        match llm::build_connector(&self.settings) {
            Ok(connector) => {
                match self
                    .store
                    .save_settings(&self.settings)
                    .and_then(|()| self.store.mark_llm_ready())
                {
                    Ok(()) => {
                        self.llm_ready = true;
                        self.error = None;
                        self.focused_field = None;
                        self.tab = Tab::Dashboard;
                        self.status = Some(format!("Модель подключена: {}", connector.name()));
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            Err(error) => {
                self.error = Some(format!("Проверьте настройки подключения: {error}"));
            }
        }
        cx.notify();
    }

    fn render_onboarding(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::active();
        let mut providers = div().flex().flex_wrap().gap_3().w_full().min_w(px(0.0));
        for provider in [
            LlmProvider::OpenAi,
            LlmProvider::OpenCode,
            LlmProvider::ChatGpt,
        ] {
            let selected = self.settings.provider == provider;
            let description = match provider {
                LlmProvider::OpenAi => "OpenAI, шлюз или локальный сервер",
                LlmProvider::OpenCode => "Провайдеры и модели из opencode",
                LlmProvider::ChatGpt => "Подписка ChatGPT через Codex CLI",
            };
            let hover_bg = t.bg_layer_02;
            let card_border = if selected {
                t.text_accent
            } else {
                t.border_base
            };
            let card_bg = if selected {
                t.bg_layer_02
            } else {
                t.bg_layer_01
            };
            providers = providers.child(
                div()
                    .id(provider.key())
                    .flex_1()
                    .min_w(px(190.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .rounded(px(RADIUS_PANEL))
                    .border_1()
                    .border_color(rgb(card_border))
                    .bg(rgb(card_bg))
                    .cursor_pointer()
                    .hover(move |style| style.bg(rgb(hover_bg)))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(t.text_base))
                            .child(provider.title()),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .whitespace_normal()
                            .text_xs()
                            .text_color(rgb(t.text_muted))
                            .child(description),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.settings.provider = provider;
                        this.error = None;
                        cx.notify();
                    })),
            );
        }

        let mut card = div()
            .w_full()
            .min_w(px(0.0))
            .max_w(px(780.0))
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_base))
            .rounded(px(RADIUS_PANEL))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(t.text_faint))
                            .child("ПОДКЛЮЧЕНИЕ МОДЕЛИ"),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Выберите способ подключения"),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .whitespace_normal()
                            .text_sm()
                            .text_color(rgb(t.text_muted))
                            .child("Модель нужна для анализа ТЗ и ответов на вопросы. Способ подключения можно изменить позже в «Настройках»."),
                    ),
            )
            .child(providers)
            .child(provider_form(cx, &self.settings, self.focused_field));

        if let Some(error) = &self.error {
            card = card.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .whitespace_normal()
                    .p_3()
                    .rounded(px(RADIUS_ROW))
                    .bg(rgb(t.danger_bg()))
                    .border_1()
                    .border_color(rgb(t.danger_border()))
                    .text_xs()
                    .text_color(rgb(t.danger_fg))
                    .child(error.clone()),
            );
        }

        card = card.child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(180.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(t.text_faint))
                        .child("Документы, профиль и настройки остаются на этом устройстве."),
                )
                .child(div().flex_none().child(ui_button(
                    "onboarding-continue",
                    "Начать работу",
                    true,
                    self.busy,
                    cx.listener(|this, _: &ClickEvent, _, cx| this.complete_onboarding(cx)),
                ))),
        );

        div()
            .id("onboarding-scroll")
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .overflow_y_scroll()
            .bg(rgb(t.bg_base))
            .text_color(rgb(t.text_base))
            .font_family(theme::FONT_UI)
            .text_sm()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_4()
                    .p_5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .size(px(40.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(RADIUS_PANEL))
                                    .bg(rgb(t.accent))
                                    .text_color(rgb(t.on_accent))
                                    .font_weight(FontWeight::BOLD)
                                    .text_lg()
                                    .child("T"),
                            )
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .child("TSeck"),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .whitespace_normal()
                            .text_center()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Добро пожаловать в TSeck"),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .max_w(px(680.0))
                            .whitespace_normal()
                            .text_center()
                            .text_sm()
                            .text_color(rgb(t.text_muted))
                            .child("TSeck разбирает ТЗ, оценивает сроки, риски и несоответствия команде, отвечает на вопросы по документу и собирает PDF-отчёт."),
                    )
                    .child(card),
            )
    }

    fn copy_field(&mut self, cut: bool, cx: &mut Context<Self>) {
        let Some(field) = self.focused_field else {
            return;
        };
        let text = self.field_value_mut(field).clone();
        if text.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if cut {
            self.record_undo(field);
            self.field_value_mut(field).clear();
        }
        cx.notify();
    }

    fn paste_field(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.focused_field else {
            return;
        };
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let clean: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if !clean.is_empty() {
                self.record_undo(field);
                self.field_value_mut(field).push_str(&clean);
            }
        }
        cx.notify();
    }

    fn reload_members(&mut self) {
        match self.store.list_members() {
            Ok(members) => self.members = members,
            Err(error) => self.error = Some(error),
        }
    }

    fn reload_documents(&mut self) {
        match self.store.list_documents() {
            Ok(documents) => self.documents = documents,
            Err(error) => self.error = Some(error),
        }
    }

    fn add_member(&mut self, cx: &mut Context<Self>) {
        match self.store.add_member(&self.new_role, &self.new_stack) {
            Ok(member) => {
                self.new_role.clear();
                self.new_stack.clear();
                self.focused_field = None;
                self.error = None;
                self.status = Some(format!("Участник «{}» добавлен в профиль", member.role));
                self.reload_members();
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn begin_edit(&mut self, member: &TeamMember, window: &mut Window, cx: &mut Context<Self>) {
        self.editing_member = Some(member.id);
        self.edit_role = member.role.clone();
        self.edit_stack = member.stack.clone();
        self.focused_field = Some(FieldId::EditRole);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.editing_member else {
            return;
        };
        match self
            .store
            .update_member(id, &self.edit_role, &self.edit_stack)
        {
            Ok(()) => {
                self.editing_member = None;
                self.focused_field = None;
                self.error = None;
                self.status = Some("Профиль участника обновлён".to_string());
                self.reload_members();
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn delete_member(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Err(error) = self.store.delete_member(id) {
            self.error = Some(error);
        } else {
            if self.editing_member == Some(id) {
                self.editing_member = None;
                self.focused_field = None;
            }
            self.error = None;
            self.status = Some("Участник удалён из профиля".to_string());
            self.reload_members();
        }
        cx.notify();
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        match llm::build_connector(&self.settings) {
            Ok(_) => match self
                .store
                .save_settings(&self.settings)
                .and_then(|()| self.store.mark_llm_ready())
            {
                Ok(()) => {
                    self.focused_field = None;
                    self.error = None;
                    self.status = Some(format!(
                        "Настройки сохранены: {}",
                        self.settings.provider.title()
                    ));
                }
                Err(error) => self.error = Some(error),
            },
            Err(error) => self.error = Some(format!("Проверьте настройки коннектора: {error}")),
        }
        cx.notify();
    }

    fn pick_files(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Выберите техническое задание".into()),
        });
        cx.spawn(async move |this, cx| match receiver.await {
            Ok(Ok(Some(paths))) => {
                let _ = this.update(cx, |this, cx| this.import_paths(paths, cx));
            }
            Ok(Ok(None)) => {}
            Ok(Err(error)) => {
                let _ = this.update(cx, |this, cx| {
                    this.error = Some(format!("Не удалось открыть диалог выбора файла: {error}"));
                    cx.notify();
                });
            }
            Err(error) => {
                let _ = this.update(cx, |this, cx| {
                    this.error = Some(format!("Диалог выбора файла прерван: {error}"));
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn import_paths(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if self.busy {
            self.status = Some("Дождитесь завершения текущей операции".to_string());
            cx.notify();
            return;
        }
        let files: Vec<PathBuf> = paths.into_iter().filter(|path| path.is_file()).collect();
        if files.is_empty() {
            self.error = Some("Файлы не выбраны или путь не является файлом".to_string());
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        self.status = Some(format!("Обрабатываю файлы: {}…", files.len()));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let mut parsed = Vec::new();
                    let mut errors = Vec::new();
                    for path in files {
                        match document::parse_file(&path) {
                            Ok(document) => parsed.push(document),
                            Err(error) => errors.push(error),
                        }
                    }
                    (parsed, errors)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                let (parsed, mut errors) = outcome;
                let mut last_saved: Option<DocumentRecord> = None;
                for item in parsed {
                    match this.store.insert_document(&item) {
                        Ok(record) => last_saved = Some(record),
                        Err(error) => errors.push(error),
                    }
                }
                self_after_import(this, last_saved, errors, cx);
            });
        })
        .detach();
    }

    fn select_document(&mut self, id: i64, cx: &mut Context<Self>) {
        match self.store.get_document(id) {
            Ok(Some(document)) => {
                self.analysis =
                    self.store
                        .latest_analysis_for_document(id)
                        .unwrap_or_else(|error| {
                            self.error = Some(error);
                            None
                        });
                self.status = Some(format!("Открыт документ «{}»", document.name));
                self.active_document = Some(document);
                self.error = None;
            }
            Ok(None) => self.error = Some("Документ не найден".to_string()),
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn delete_document(&mut self, id: i64, cx: &mut Context<Self>) {
        match self.store.delete_document(id) {
            Ok(()) => {
                if self
                    .active_document
                    .as_ref()
                    .is_some_and(|doc| doc.id == id)
                {
                    self.active_document = None;
                    self.analysis = None;
                }
                self.error = None;
                self.status = Some("Документ и его анализы удалены".to_string());
                self.reload_documents();
                if self.active_document.is_none() {
                    self.active_document = self
                        .documents
                        .first()
                        .and_then(|info| self.store.get_document(info.id).ok().flatten());
                }
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn ask_question(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let question = self.question_input.trim().to_string();
        if question.is_empty() {
            self.status = Some("Введите вопрос по разобранному ТЗ".to_string());
            cx.notify();
            return;
        }
        let Some(document) = self.active_document.clone() else {
            self.error =
                Some("Сначала загрузите и выберите документ на вкладке «Документы»".into());
            cx.notify();
            return;
        };
        let settings = self.settings.clone();
        let document_name = document.name.clone();
        let name_for_update = document_name.clone();
        self.busy = true;
        self.error = None;
        self.status = Some(format!("Ищу ответ в «{document_name}»…"));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move { rag::ask(&document, &question, &settings) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                if this
                    .active_document
                    .as_ref()
                    .is_some_and(|doc| doc.name == name_for_update)
                {
                    this.question_input.clear();
                    this.focused_field = Some(FieldId::Question);
                    this.status = Some(format!("Ответ готов · {}", answer.provider));
                    this.qa_history.insert(
                        0,
                        QaEntry {
                            question: answer.question.clone(),
                            answer,
                            document_name: name_for_update,
                        },
                    );
                } else {
                    this.status = Some(format!(
                        "Ответ по «{name_for_update}» готов, но открыт другой документ"
                    ));
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_analysis(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(document) = self.active_document.clone() else {
            self.error =
                Some("Сначала загрузите и выберите документ на вкладке «Документы»".into());
            cx.notify();
            return;
        };
        self.busy = true;
        self.error = None;
        self.status = Some(format!(
            "Анализирую «{}» · {}…",
            document.name,
            self.settings.provider.title()
        ));
        cx.notify();
        let members = self.members.clone();
        let settings = self.settings.clone();
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let (report, save_result) = cx
                .background_spawn(async move {
                    let report = analysis::analyze(&document, &members, &settings);
                    let save_result = store.save_analysis(&report);
                    (report, save_result)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                self_after_analysis(this, report, save_result, cx);
            });
        })
        .detach();
    }

    fn export_pdf(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(report) = self.analysis.clone() else {
            self.error = Some("Нет рассчитанного отчёта: сначала запустите анализ".into());
            cx.notify();
            return;
        };
        let directory = export_directory();
        let suggested = format!("tseck-report-{}.pdf", safe_stem(&report.document_name));
        let receiver = cx.prompt_for_new_path(&directory, Some(&suggested));
        self.busy = true;
        self.error = None;
        self.status = Some("Выберите место сохранения PDF…".to_string());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = receiver.await;
            let path = match outcome {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.busy = false;
                        this.status = Some("Сохранение PDF отменено".to_string());
                        cx.notify();
                    });
                    return;
                }
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.busy = false;
                        this.error = Some(format!("Диалог сохранения недоступен: {error}"));
                        cx.notify();
                    });
                    return;
                }
                Err(error) => {
                    let _ = this.update(cx, |this, cx| {
                        this.busy = false;
                        this.error = Some(format!("Диалог сохранения прерван: {error}"));
                        cx.notify();
                    });
                    return;
                }
            };
            let path_for_write = path.clone();
            let result = cx
                .background_spawn(async move {
                    let pdf = report::render_pdf(&report)?;
                    std::fs::write(&path_for_write, pdf).map_err(|error| {
                        format!("не удалось записать {}: {error}", path_for_write.display())
                    })?;
                    Ok::<PathBuf, String>(path_for_write)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(path) => {
                        this.tab = Tab::Report;
                        this.error = None;
                        this.status = Some(format!("PDF сохранён: {}", path.display()));
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn render_header(&self) -> impl IntoElement {
        let dot = if self.busy {
            theme::active().warning_fg
        } else {
            theme::active().success_fg
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(56.0))
            .px_5()
            .bg(rgb(theme::active().bg_base))
            .border_b_1()
            .border_color(rgb(theme::active().border_base))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .size(px(28.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_ROW))
                            .bg(rgb(theme::active().accent))
                            .text_color(rgb(theme::active().on_accent))
                            .font_weight(FontWeight::BOLD)
                            .child("T"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("TSeck"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .h(px(28.0))
                            .px_3()
                            .rounded(px(theme::RADIUS_ROW))
                            .bg(rgb(theme::active().bg_layer_01))
                            .border_1()
                            .border_color(rgb(theme::active().border_base))
                            .text_xs()
                            .text_color(rgb(theme::active().text_muted))
                            .child(div().size(px(6.0)).rounded(px(3.0)).bg(rgb(dot)))
                            .child(self.settings.provider.title()),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_xs()
                            .text_color(rgb(theme::active().text_faint))
                            .child(format!("v{VERSION}")),
                    ),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let collapsed = self.sidebar_collapsed;
        let t = theme::active();
        let hover_bg = t.bg_layer_01;
        let icon_idle = t.text_muted;
        let icon_active = t.text_accent;
        let mut nav = div()
            .flex()
            .flex_col()
            .gap_2()
            .w(px(if collapsed { 60.0 } else { 220.0 }))
            .h_full()
            .p(if collapsed { px(10.0) } else { px(16.0) })
            .border_r_1()
            .border_color(rgb(t.border_base))
            .bg(rgb(t.bg_deep));

        let toggle = div()
            .id("sidebar-toggle")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(34.0))
            .rounded(px(theme::RADIUS_ROW))
            .cursor_pointer()
            .hover(move |style| style.bg(rgb(hover_bg)))
            .child(icon(
                if collapsed {
                    "icons/panel-open.svg"
                } else {
                    "icons/panel-close.svg"
                },
                18.0,
                icon_idle,
            ))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.sidebar_collapsed = !this.sidebar_collapsed;
                cx.notify();
            }));

        let top = if collapsed {
            div().flex().w_full().justify_center().child(toggle)
        } else {
            div()
                .flex()
                .items_center()
                .justify_between()
                .w_full()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(t.text_faint))
                        .child("Разделы"),
                )
                .child(toggle)
        };
        nav = nav.child(top);

        for tab in Tab::ALL {
            let active = self.tab == tab;
            let listener = cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.tab = tab;
                cx.notify();
            });
            let count = match tab {
                Tab::Documents => Some(self.documents.len()),
                Tab::Qa => Some(self.qa_history.len()),
                Tab::Team => Some(self.members.len()),
                _ => None,
            };
            let row_bg = if active { t.bg_layer_01 } else { t.bg_deep };
            let row_fg = if active { t.text_base } else { t.text_muted };
            let icon_color = if active { icon_active } else { icon_idle };
            let active_bg_hover = t.bg_layer_01;
            let active_fg_hover = t.text_base;
            let mut row = div()
                .id(tab.key())
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .rounded(px(theme::RADIUS_ROW))
                .cursor_pointer()
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .bg(rgb(row_bg))
                .text_color(rgb(row_fg))
                .hover(move |style| {
                    style
                        .bg(rgb(active_bg_hover))
                        .text_color(rgb(active_fg_hover))
                })
                .on_click(listener);
            if collapsed {
                row = row.justify_center().size(px(40.0)).mx_auto().child(icon(
                    tab.icon(),
                    18.0,
                    icon_color,
                ));
                if let Some(count) = count {
                    // Keep a subtle count indicator in collapsed mode.
                    if count > 0 {
                        row = row.child(
                            div()
                                .absolute()
                                .top(px(3.0))
                                .right(px(3.0))
                                .min_w(px(14.0))
                                .h(px(14.0))
                                .px(px(3.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(7.0))
                                .bg(rgb(t.accent))
                                .text_color(rgb(t.on_accent))
                                .font_family(theme::FONT_MONO)
                                .text_xs()
                                .child(count.to_string()),
                        );
                    }
                }
            } else {
                row = row
                    .px_3()
                    .py_2()
                    .child(icon(tab.icon(), 18.0, icon_color))
                    .child(div().flex_1().min_w(px(0.0)).child(tab.title()))
                    .when_some(count, |this, count| {
                        this.child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_xs()
                                .text_color(rgb(if active { t.text_accent } else { t.text_faint }))
                                .child(count.to_string()),
                        )
                    });
            }
            nav = nav.child(row);
        }
        nav
    }

    fn render_footer(&self) -> impl IntoElement {
        let (text, color, dot) = if let Some(error) = &self.error {
            (
                error.clone(),
                theme::active().danger_fg,
                theme::active().danger_fg,
            )
        } else if self.busy {
            (
                self.status
                    .clone()
                    .unwrap_or_else(|| "Выполняется…".to_string()),
                theme::active().warning_fg,
                theme::active().warning_fg,
            )
        } else {
            (
                self.status.clone().unwrap_or_default(),
                theme::active().text_muted,
                theme::active().success_fg,
            )
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(34.0))
            .px_5()
            .border_t_1()
            .border_color(rgb(theme::active().border_base))
            .bg(rgb(theme::active().bg_deep))
            .child(div().size(px(6.0)).rounded(px(3.0)).bg(rgb(dot)))
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(color))
                    .child(if text.is_empty() {
                        "Готово".to_string()
                    } else {
                        text
                    }),
            )
    }

    fn render_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        match self.tab {
            Tab::Dashboard => self.render_dashboard(cx).into_any_element(),
            Tab::Documents => self.render_documents(cx).into_any_element(),
            Tab::Qa => self.render_qa(cx).into_any_element(),
            Tab::Team => self.render_team(cx).into_any_element(),
            Tab::Report => self.render_report(cx).into_any_element(),
            Tab::Settings => self.render_settings(cx).into_any_element(),
        }
    }

    fn render_dashboard(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = page_column("Дашборд", "Оценка выполнимости ТЗ силами вашей команды");
        let Some(document) = &self.active_document else {
            return page.child(empty_state(
                "Пока нет документа",
                "Откройте вкладку «Документы», перетащите файл ТЗ в зону загрузки или выберите его вручную.",
            ));
        };
        let Some(report) = &self.analysis else {
            let profile_hint = if self.members.is_empty() {
                "Профиль команды пуст — оценка будет пессимистичной, добавьте участников на вкладке «Команда»."
            } else {
                "Профиль команды загружен."
            };
            return page
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .p_5()
                        .bg(rgb(theme::active().bg_layer_01))
                        .border_1()
                        .border_color(rgb(theme::active().border_base))
                        .rounded(px(RADIUS_ROW))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(220.0))
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(format!("Документ: {}", document.name)))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(theme::active().text_muted))
                                        .child(format!(
                                            "{} · {}",
                                            document.format.to_uppercase(),
                                            profile_hint
                                        )),
                                ),
                        )
                        .child(
                            div().flex().gap_2().child(ui_button(
                                "dashboard-analyze",
                                "Запустить анализ",
                                true,
                                self.busy,
                                cx.listener(|this, _: &ClickEvent, _, cx| this.start_analysis(cx)),
                            )),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(theme::active().text_muted))
                        .child(format!(
                            "Коннектор: {}. Документ уже разобран; анализ рассчитает часы по направлениям, риски и несоответствия профилю.",
                            self.settings.provider.title()
                        )),
                );
        };

        let top_risks = report.risks.iter().take(4);
        page.child(
            div()
                .flex()
                .flex_wrap()
                .gap_4()
                .child(kpi_card(
                    "Трудозатраты",
                    &format!("{:.1} ч", report.total_hours),
                    "сумма по направлениям",
                ))
                .child(kpi_card(
                    "Вероятность выполнения",
                    &format!("{:.0}%", report.probability * 100.0),
                    &report.provider,
                ))
                .child(kpi_card(
                    "Уверенность",
                    &format!("{:.0}%", report.confidence * 100.0),
                    &format!("покрытие {:.0}%", report.coverage * 100.0),
                ))
                .child(kpi_card(
                    "Риски и несоответствия",
                    &format!("{}", report.risks.len() + report.mismatches.len()),
                    &format!(
                        "{} риск. · {} несоответ.",
                        report.risks.len(),
                        report.mismatches.len()
                    ),
                )),
        )
        .child(hours_chart(report))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_4()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(220.0))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_5()
                        .bg(rgb(theme::active().bg_layer_01))
                        .border_1()
                        .border_color(rgb(theme::active().border_base))
                        .rounded(px(RADIUS_PANEL))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Ключевые риски"),
                        )
                        .when(report.risks.is_empty(), |this| {
                            this.child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(theme::active().text_muted))
                                    .child("Явных рисков не найдено"),
                            )
                        })
                        .children(top_risks.map(risk_card)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(220.0))
                        .flex()
                        .flex_col()
                        .gap_3()
                        .p_5()
                        .bg(rgb(theme::active().bg_layer_01))
                        .border_1()
                        .border_color(rgb(theme::active().border_base))
                        .rounded(px(RADIUS_PANEL))
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Несоответствия профилю"),
                        )
                        .when(report.mismatches.is_empty(), |this| {
                            this.child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(theme::active().text_muted))
                                    .child("Профиль покрывает требования"),
                            )
                        })
                        .children(report.mismatches.iter().take(4).map(mismatch_card)),
                ),
        )
        .child(div().flex().gap_3().child(ui_button(
            "dashboard-to-report",
            "Открыть полный отчёт",
            false,
            false,
            cx.listener(|this, _: &ClickEvent, _, cx| {
                this.tab = Tab::Report;
                cx.notify();
            }),
        )))
    }

    fn render_documents(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = page_column(
            "Документы",
            "PDF с текстовым слоем, DOCX, Markdown, HTML и текст",
        );
        let drop_listener = cx.listener(|this, paths: &ExternalPaths, _, cx| {
            this.import_paths(paths.paths().to_vec(), cx);
        });
        let choose = ui_button(
            "doc-choose-file",
            "Выбрать файл…",
            true,
            self.busy,
            cx.listener(|this, _: &ClickEvent, _, cx| this.pick_files(cx)),
        );
        let mut docs = div().flex().flex_col().gap_2().w_full().min_w(px(0.0));
        if self.documents.is_empty() {
            docs = docs.child(
                div()
                    .text_sm()
                    .text_color(rgb(theme::active().text_muted))
                    .child("Загруженных документов пока нет"),
            );
        }
        for info in &self.documents {
            let id = info.id;
            let is_active = self
                .active_document
                .as_ref()
                .is_some_and(|doc| doc.id == id);
            docs = docs.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .rounded(px(RADIUS_PANEL))
                    .border_1()
                    .border_color(rgb(if is_active {
                        theme::active().accent
                    } else {
                        theme::active().border_base
                    }))
                    .bg(rgb(if is_active {
                        theme::active().bg_base
                    } else {
                        theme::active().bg_input
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w(px(180.0))
                            .child(
                                div()
                                    .w_full()
                                    .min_w(px(0.0))
                                    .whitespace_normal()
                                    .text_sm()
                                    .child(info.name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::active().text_muted))
                                    .child(format!(
                                        "{} · {}",
                                        info.format.to_uppercase(),
                                        document_date_label(&info.created_at)
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .flex_wrap()
                            .gap_3()
                            .child(ui_button(
                                id_key("doc-open", id),
                                "Открыть",
                                false,
                                false,
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.select_document(id, cx)
                                }),
                            ))
                            .child(ui_button(
                                id_key("doc-delete", id),
                                "Удалить",
                                false,
                                self.busy,
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.delete_document(id, cx)
                                }),
                            )),
                    ),
            );
        }

        page.child(
            div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_4()
                .p_5()
                .bg(rgb(theme::active().bg_layer_01))
                .border_1()
                .border_dashed()
                .border_color(rgb(theme::active().border_strong))
                .rounded(px(RADIUS_PANEL))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .flex_1()
                        .min_w(px(200.0))
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::active().text_accent))
                                .whitespace_normal()
                                .child("Перетащите ТЗ сюда"),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w(px(0.0))
                                .whitespace_normal()
                                .text_sm()
                                .text_color(rgb(theme::active().text_muted))
                                .child(
                                    "Файл остаётся на этом устройстве. Поддерживаются PDF с текстовым слоем, DOCX, Markdown, HTML и текст.",
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w(px(0.0))
                                .whitespace_normal()
                                .text_xs()
                                .text_color(rgb(theme::active().text_muted))
                                .child("Сканы (PDF без текстового слоя) пока не поддерживаются"),
                        ),
                )
                .child(div().flex_none().child(choose))
                .on_drop(drop_listener),
        )
        .child(div().text_sm().child("Загруженные документы"))
        .child(docs)
        .child(if let Some(document) = &self.active_document {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .p_5()
                .bg(rgb(theme::active().bg_layer_01))
                .border_1()
                .border_color(rgb(theme::active().border_base))
                .rounded(px(RADIUS_PANEL))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(180.0))
                                .whitespace_normal()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("Активный документ: {}", document.name)),
                        )
                        .child(
                            div().flex_none().child(ui_button(
                                "doc-analyze",
                                "Анализировать",
                                true,
                                self.busy,
                                cx.listener(|this, _: &ClickEvent, _, cx| this.start_analysis(cx)),
                            )),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::active().text_muted))
                        .child("Текст документа"),
                )
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .p_3()
                        .bg(rgb(theme::active().bg_input))
                        .rounded(px(RADIUS_ROW))
                        .border_1()
                        .border_color(rgb(theme::active().border_base))
                        .whitespace_normal()
                        .text_xs()
                        .child(document::truncate_chars(document.markdown.trim(), 1400)),
                )
        } else {
            empty_state(
                "Документ не выбран",
                "Загрузите ТЗ или выберите его из списка выше.",
            )
        })
    }

    fn render_qa(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = page_column(
            "Вопросы по ТЗ",
            "Задавайте вопросы по тексту выбранного ТЗ — ответ будет с цитатами",
        );
        let Some(document) = &self.active_document else {
            return page.child(empty_state(
                "Нет документа для вопросов",
                "Загрузите ТЗ на вкладке «Документы» и выберите его — затем задавайте вопросы по тексту.",
            ));
        };
        let ask_button = ui_button(
            "qa-ask",
            "Спросить",
            true,
            self.busy,
            cx.listener(|this, _: &ClickEvent, _, cx| this.ask_question(cx)),
        );
        let mut history = div().flex().flex_col().gap_4().w_full().min_w(px(0.0));
        if self.qa_history.is_empty() {
            history = history.child(qa_hints());
        }
        for entry in &self.qa_history {
            let mut card = div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap_3()
                .p_5()
                .bg(rgb(theme::active().bg_layer_01))
                .border_1()
                .border_color(rgb(theme::active().border_base))
                .rounded(px(RADIUS_PANEL))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .whitespace_normal()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::active().text_base))
                                .child(format!("Вопрос: {}", entry.question)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .font_family(theme::FONT_MONO)
                                .text_xs()
                                .text_color(rgb(theme::active().text_faint))
                                .child(entry.document_name.clone()),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_sm()
                        .text_color(rgb(theme::active().text_muted))
                        .child(entry.answer.answer.clone()),
                );
            for citation in entry.answer.citations.iter().take(4) {
                card = card.child(citation_line(citation));
            }
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .font_family(theme::FONT_MONO)
                    .text_xs()
                    .text_color(rgb(theme::active().text_faint))
                    .child(if entry.answer.used_llm {
                        "Ответ модели по фрагментам ТЗ"
                    } else {
                        "Ответ по тексту ТЗ"
                    }),
            );
            if let Some(warning) = &entry.answer.warning {
                card = card.child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(theme::active().warning_fg))
                        .child(warning.clone()),
                );
            }
            history = history.child(card);
        }
        page.child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .p_5()
                .bg(rgb(theme::active().bg_layer_01))
                .border_1()
                .border_color(rgb(theme::active().border_base))
                .rounded(px(RADIUS_PANEL))
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_xs()
                        .text_color(rgb(theme::active().text_faint))
                        .child(format!("Документ: {}", document.name)),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_end()
                        .gap_4()
                        .child(ui_field(
                            cx,
                            FieldId::Question,
                            "Вопрос по документу",
                            &self.question_input,
                            "Например: какие требования к безопасности и срокам?",
                            self.focused_field == Some(FieldId::Question),
                            None,
                        ))
                        .child(div().flex_none().child(ask_button)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::active().text_faint))
                        .child(
                            "Enter — задать вопрос. Ответ строится только по выбранному документу.",
                        ),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme::active().text_faint))
                        .child("История вопросов"),
                )
                .child(history),
        )
    }

    fn render_team(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = page_column("Команда", "Состав команды, стек и опыт участников");
        let mut list = div().flex().flex_col().gap_3().w_full().min_w(px(0.0));
        if self.members.is_empty() {
            list = list.child(empty_state(
                "Профиль команды пуст",
                "Добавьте хотя бы одного участника: должность и стек/опыт. Без профиля анализ выдаст максимум несоответствий.",
            ));
        }
        for member in &self.members {
            let id = member.id;
            let card = if self.editing_member == Some(id) {
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_5()
                    .bg(rgb(theme::active().bg_layer_01))
                    .border_1()
                    .border_color(rgb(theme::active().accent))
                    .rounded(px(RADIUS_PANEL))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_4()
                            .child(ui_field(
                                cx,
                                FieldId::EditRole,
                                "Должность",
                                &self.edit_role,
                                "Например: Backend-разработчик",
                                self.focused_field == Some(FieldId::EditRole),
                                None,
                            ))
                            .child(ui_field(
                                cx,
                                FieldId::EditStack,
                                "Стек и опыт",
                                &self.edit_stack,
                                "Python, FastAPI, PostgreSQL; 6 лет",
                                self.focused_field == Some(FieldId::EditStack),
                                None,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(ui_button(
                                "member-save",
                                "Сохранить",
                                true,
                                false,
                                cx.listener(|this, _: &ClickEvent, _, cx| this.save_edit(cx)),
                            ))
                            .child(ui_button(
                                "member-cancel",
                                "Отмена",
                                false,
                                false,
                                cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.editing_member = None;
                                    this.focused_field = None;
                                    cx.notify();
                                }),
                            )),
                    )
            } else {
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .p_5()
                    .bg(rgb(theme::active().bg_layer_01))
                    .border_1()
                    .border_color(rgb(theme::active().border_base))
                    .rounded(px(RADIUS_ROW))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .flex_1()
                            .min_w(px(0.0))
                            .child(div().text_sm().child(member.role.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(theme::active().text_muted))
                                    .child(member.stack.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(ui_button(
                                id_key("member-edit", id),
                                "Изменить",
                                false,
                                false,
                                cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    if let Some(member) =
                                        this.members.iter().find(|member| member.id == id).cloned()
                                    {
                                        this.begin_edit(&member, window, cx);
                                    }
                                }),
                            ))
                            .child(ui_button(
                                id_key("member-delete", id),
                                "Удалить",
                                false,
                                self.busy,
                                cx.listener(move |this, _: &ClickEvent, _, cx| {
                                    this.delete_member(id, cx)
                                }),
                            )),
                    )
            };
            list = list.child(card);
        }

        page.child(list).child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .p_5()
                .bg(rgb(theme::active().bg_layer_01))
                .border_1()
                .border_color(rgb(theme::active().border_base))
                .rounded(px(RADIUS_PANEL))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Добавить участника"),
                )
                .child(
                    div()
                        .flex()
                        .gap_4()
                        .child(ui_field(
                            cx,
                            FieldId::NewRole,
                            "Должность",
                            &self.new_role,
                            "Например: Frontend-разработчик",
                            self.focused_field == Some(FieldId::NewRole),
                            None,
                        ))
                        .child(ui_field(
                            cx,
                            FieldId::NewStack,
                            "Стек и опыт",
                            &self.new_stack,
                            "React, TypeScript; 4 года",
                            self.focused_field == Some(FieldId::NewStack),
                            None,
                        )),
                )
                .child(div().child(ui_button(
                    "member-add",
                    "Добавить в профиль",
                    true,
                    self.busy,
                    cx.listener(|this, _: &ClickEvent, _, cx| this.add_member(cx)),
                ))),
        )
    }

    fn render_theme_section(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::active();
        let mut cards = div().flex().flex_wrap().gap_3().w_full();
        for id in theme::ThemeId::ALL {
            let preview = id.theme();
            let selected = self.theme.id == id;
            let listener =
                cx.listener(move |this, _: &ClickEvent, _, cx| this.select_theme(id, cx));
            let card_bg = t.bg_layer_01;
            let card_hover = t.bg_layer_02;
            let mut swatches = div().flex().items_center().gap_2();
            for color in [
                preview.bg_base,
                preview.bg_layer_01,
                preview.accent,
                preview.text_base,
            ] {
                swatches = swatches.child(
                    div()
                        .size(px(16.0))
                        .rounded(px(4.0))
                        .bg(rgb(color))
                        .border_1()
                        .border_color(rgb(preview.border_base)),
                );
            }
            let mut card = div()
                .id(format!("theme-{}", id.key()))
                .w(px(172.0))
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(px(RADIUS_PANEL))
                .border_1()
                .border_color(rgb(if selected {
                    t.text_accent
                } else {
                    t.border_base
                }))
                .bg(rgb(card_bg))
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(card_hover)))
                .child(swatches)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(t.text_base))
                                .child(preview.name),
                        )
                        .when(selected, |this| {
                            this.child(icon("icons/check.svg", 14.0, t.text_accent))
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_faint))
                        .child(if preview.dark {
                            "Тёмная"
                        } else {
                            "Светлая"
                        }),
                )
                .on_click(listener);
            if selected {
                card = card.border_color(rgb(t.text_accent));
            }
            cards = cards.child(card);
        }
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_4()
            .p_5()
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_base))
            .rounded(px(RADIUS_PANEL))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Оформление"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_muted))
                            .child("Тема применяется сразу и сохраняется на этом устройстве"),
                    ),
            )
            .child(cards)
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = page_column("Настройки", "Подключение модели и параметры оценки");
        let mut providers = div().flex().flex_wrap().gap_3();
        for provider in [
            LlmProvider::OpenAi,
            LlmProvider::OpenCode,
            LlmProvider::ChatGpt,
        ] {
            let selected = self.settings.provider == provider;
            providers = providers.child(ui_button(
                provider.key(),
                provider.title(),
                selected,
                self.busy,
                cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.settings.provider = provider;
                    cx.notify();
                }),
            ));
        }
        let mut body = provider_form(cx, &self.settings, self.focused_field);
        body = body.child(div().flex().items_center().gap_3().child(ui_button(
            "settings-save",
            "Сохранить настройки",
            true,
            self.busy,
            cx.listener(|this, _: &ClickEvent, _, cx| this.save_settings(cx)),
        )));
        page.child(self.render_theme_section(cx))
            .child(providers)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .p_5()
                    .bg(rgb(theme::active().bg_layer_01))
                    .border_1()
                    .border_color(rgb(theme::active().border_base))
                    .rounded(px(RADIUS_PANEL))
                    .child(body),
            )
            .child(
                div()
                    .text_xs()
                    .whitespace_normal()
                    .text_color(rgb(theme::active().text_muted))
                    .child("Секреты не отправляются в отчёт и не покидают устройство, кроме прямого запроса к выбранному вами API. Для opencode/ChatGPT запросы идут через локальные CLI."),
            )
    }

    fn render_report(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = page_column("Отчёт", "Полная оценка с цитатами и экспортом в PDF");
        let Some(report) = &self.analysis else {
            return page.child(empty_state(
                "Отчёт ещё не рассчитан",
                "Загрузите ТЗ на вкладке «Документы» и нажмите «Запустить анализ».",
            ));
        };
        let mut directions = div().flex().flex_col().gap_3();
        for item in &report.directions {
            directions = directions.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(88.0)).text_sm().child(item.direction.title()))
                    .child(
                        div()
                            .flex_1()
                            .h(px(8.0))
                            .bg(rgb(theme::active().bg_layer_02))
                            .rounded(px(4.0))
                            .child(
                                div()
                                    .h(px(8.0))
                                    .rounded(px(4.0))
                                    .bg(rgb(theme::active().accent))
                                    .w(relative(
                                        (item.hours / report.total_hours.max(0.1)).clamp(0.0, 1.0),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .w(px(64.0))
                            .text_sm()
                            .child(format!("{:.1} ч", item.hours)),
                    )
                    .child(
                        div()
                            .w(px(100.0))
                            .text_xs()
                            .text_color(rgb(theme::active().text_muted))
                            .child(format!(
                                "{:.0}% · {} тр.",
                                item.confidence * 100.0,
                                item.requirement_count
                            )),
                    ),
            );
        }
        let mut risks = div().flex().flex_col().gap_3();
        if report.risks.is_empty() {
            risks = risks.child(
                div()
                    .text_sm()
                    .text_color(rgb(theme::active().text_muted))
                    .child("Риски не обнаружены"),
            );
        }
        for risk in &report.risks {
            risks = risks.child(risk_card(risk));
        }
        let mut mismatches = div().flex().flex_col().gap_3();
        if report.mismatches.is_empty() {
            mismatches = mismatches.child(
                div()
                    .text_sm()
                    .text_color(rgb(theme::active().text_muted))
                    .child("Несоответствий профилю нет"),
            );
        }
        for mismatch in &report.mismatches {
            mismatches = mismatches.child(mismatch_card(mismatch));
        }
        let mut warnings = div().flex().flex_col().gap_2();
        if !report.warnings.is_empty() {
            warnings = warnings.child(div().text_sm().child("Предупреждения"));
            for warning in &report.warnings {
                warnings = warnings.child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::active().warning_fg))
                        .child(warning.clone()),
                );
            }
        }

        page.child(
            div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap_4()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(220.0))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .whitespace_normal()
                                .child(report.document_name.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(theme::active().text_muted))
                                .child(format!(
                                    "{} · {} · {}",
                                    report.provider,
                                    report
                                        .generated_at
                                        .get(..19)
                                        .unwrap_or(&report.generated_at),
                                    document_date_label(&report.generated_at)
                                )),
                        )
                        .child(div().text_sm().child(report.summary.clone())),
                )
                .child(ui_button(
                    "report-export-pdf",
                    "Экспортировать PDF…",
                    true,
                    self.busy,
                    cx.listener(|this, _: &ClickEvent, _, cx| this.export_pdf(cx)),
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .p_5()
                .bg(rgb(theme::active().bg_layer_01))
                .border_1()
                .border_color(rgb(theme::active().border_base))
                .rounded(px(RADIUS_PANEL))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Часы по направлениям"),
                )
                .child(directions)
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::active().text_muted))
                        .child(report.probability_formula.clone()),
                ),
        )
        .child(risk_section("Риски и противоречия", risks))
        .child(risk_section("Несоответствия профилю команды", mismatches))
        .child(div().flex().flex_col().gap_1().child(warnings))
    }
}

impl Render for TseckApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        theme::set_active(self.theme);
        if !self.llm_ready {
            return self.render_onboarding(cx).into_any_element();
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(theme::active().bg_base))
            .text_color(rgb(theme::active().text_base))
            .font_family(theme::FONT_UI)
            .text_sm()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                this.tab = Tab::Settings;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| {
                this.sidebar_collapsed = !this.sidebar_collapsed;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowDashboard, _, cx| {
                this.tab = Tab::Dashboard;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowDocuments, _, cx| {
                this.tab = Tab::Documents;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowQa, _, cx| {
                this.tab = Tab::Qa;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowTeam, _, cx| {
                this.tab = Tab::Team;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowReport, _, cx| {
                this.tab = Tab::Report;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, _, cx| {
                this.tab = Tab::Settings;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CopyField, _, cx| this.copy_field(false, cx)))
            .on_action(cx.listener(|this, _: &CutField, _, cx| this.copy_field(true, cx)))
            .on_action(cx.listener(|this, _: &PasteField, _, cx| this.paste_field(cx)))
            .on_action(cx.listener(|_, _: &SelectAllField, _, _| {}))
            .on_action(cx.listener(|this, _: &UndoField, _, cx| this.undo_field(cx)))
            .on_action(cx.listener(|this, _: &RedoField, _, cx| this.redo_field(cx)))
            .child(self.render_header())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h(px(0.0))
                    .child(self.render_sidebar(cx))
                    .child(
                        div()
                            .id("main-scroll")
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .bg(rgb(theme::active().bg_base))
                            .overflow_y_scroll()
                            .child(self.render_tab(cx)),
                    ),
            )
            .child(self.render_footer())
            .into_any_element()
    }
}

impl Focusable for TseckApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn self_after_import(
    app: &mut TseckApp,
    saved: Option<DocumentRecord>,
    errors: Vec<String>,
    cx: &mut Context<TseckApp>,
) {
    app.reload_documents();
    if let Some(document) = saved {
        app.status = Some(format!("Документ «{}» загружен", document.name));
        app.active_document = Some(document.clone());
        app.qa_history.clear();
        app.question_input.clear();
        app.analysis = app
            .store
            .latest_analysis_for_document(document.id)
            .unwrap_or(None);
        app.tab = Tab::Documents;
    }
    if !errors.is_empty() {
        app.error = Some(errors.join(" · "));
    } else {
        app.error = None;
    }
    cx.notify();
}

fn self_after_analysis(
    app: &mut TseckApp,
    report: AnalysisReport,
    save_result: Result<i64, String>,
    cx: &mut Context<TseckApp>,
) {
    match save_result {
        Ok(_) => {
            app.status = Some(format!(
                "Анализ готов: {:.1} ч, вероятность {:.0}%",
                report.total_hours,
                report.probability * 100.0
            ));
            app.error = None;
            app.tab = Tab::Dashboard;
        }
        Err(error) => {
            app.error = Some(format!("Отчёт рассчитан, но не сохранён: {error}"));
        }
    }
    app.analysis = Some(report);
    cx.notify();
}

fn id_key(prefix: &'static str, id: i64) -> String {
    format!("{prefix}-{id}")
}

fn export_directory() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let downloads = home.join("Downloads");
    if downloads.is_dir() { downloads } else { home }
}

fn safe_stem(name: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("document");
    let cleaned: String = stem
        .chars()
        .map(|ch| if ch.is_alphanumeric() { ch } else { '-' })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "document".to_string()
    } else {
        document::truncate_chars(trimmed, 40)
    }
}

fn provider_form(
    cx: &mut Context<TseckApp>,
    settings: &ConnectorSettings,
    focused: Option<FieldId>,
) -> gpui::Div {
    let mut body = div().flex().flex_col().gap_4().w_full().min_w(px(0.0));
    match settings.provider {
        LlmProvider::OpenAi => {
            body = body
                .child(ui_field(
                    cx,
                    FieldId::OpenAiUrl,
                    "Base URL (OpenAI-совместимый)",
                    &settings.openai_base_url,
                    "https://api.openai.com/v1",
                    focused == Some(FieldId::OpenAiUrl),
                    None,
                ))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_4()
                        .w_full()
                        .min_w(px(0.0))
                        .child(ui_field(
                            cx,
                            FieldId::OpenAiModel,
                            "Модель",
                            &settings.openai_model,
                            "gpt-4.1-mini",
                            focused == Some(FieldId::OpenAiModel),
                            None,
                        ))
                        .child(ui_field(
                            cx,
                            FieldId::OpenAiKey,
                            "API-ключ (необязательно для локальных endpoint'ов)",
                            &settings.openai_api_key,
                            "sk-…",
                            focused == Some(FieldId::OpenAiKey),
                            Some("Если поле пустое, используется переменная окружения OPENAI_API_KEY. Ключ хранится на этом устройстве."),
                        )),
                );
        }
        LlmProvider::OpenCode => {
            body = body
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(theme::active().text_muted))
                        .child("Использует установленный `opencode` и настроенные в нём провайдеры и модели. Путь к программе можно задать через TSCEK_OPENCODE_BIN."),
                )
                .child(ui_field(
                    cx,
                    FieldId::OpenCodeModel,
                    "Модель (необязательно)",
                    &settings.opencode_model,
                    "например, provider/model",
                    focused == Some(FieldId::OpenCodeModel),
                    Some("Если пусто — opencode использует модель по умолчанию из своей конфигурации."),
                ));
        }
        LlmProvider::ChatGpt => {
            body = body
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(theme::active().text_muted))
                        .child("Использует вход в ChatGPT по подписке (Plus/Pro/Team) через установленный `codex`. Путь к программе можно задать через TSCEK_CODEX_BIN."),
                )
                .child(ui_field(
                    cx,
                    FieldId::ChatGptModel,
                    "Модель (необязательно)",
                    &settings.chatgpt_model,
                    "например, gpt-5",
                    focused == Some(FieldId::ChatGptModel),
                    Some("Если пусто — codex использует модель по умолчанию из вашего аккаунта."),
                ));
        }
    }
    body
}

fn icon(path: &'static str, size: f32, color: u32) -> impl IntoElement {
    svg()
        .path(SharedString::from(path))
        .size(px(size))
        .text_color(rgb(color))
}

fn page_column(title: &'static str, subtitle: &'static str) -> gpui::Div {
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_4()
        .p_5()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .whitespace_normal()
                        .child(title),
                )
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(theme::active().text_muted))
                        .child(subtitle),
                ),
        )
}

fn empty_state(title: &'static str, detail: &'static str) -> gpui::Div {
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_2()
        .p_6()
        .items_center()
        .justify_center()
        .bg(rgb(theme::active().bg_layer_01))
        .border_1()
        .border_color(rgb(theme::active().border_base))
        .rounded(px(RADIUS_PANEL))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_normal()
                .child(title),
        )
        .child(
            div()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(theme::active().text_muted))
                .child(detail),
        )
}

fn kpi_card(label: &'static str, value: &str, hint: &str) -> impl IntoElement {
    div()
        .flex_1()
        .min_w(px(150.0))
        .flex()
        .flex_col()
        .gap_2()
        .p_5()
        .bg(rgb(theme::active().bg_layer_01))
        .border_1()
        .border_color(rgb(theme::active().border_base))
        .rounded(px(RADIUS_PANEL))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme::active().text_faint))
                .child(label),
        )
        .child(
            div()
                .text_2xl()
                .font_family(theme::FONT_MONO)
                .font_weight(FontWeight::BOLD)
                .child(value.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(theme::active().text_muted))
                .child(hint.to_string()),
        )
}

fn hours_chart(report: &AnalysisReport) -> impl IntoElement {
    let max = report
        .directions
        .iter()
        .map(|item| item.hours)
        .fold(0.0f32, f32::max)
        .max(0.1);
    let mut chart = div()
        .flex()
        .flex_col()
        .gap_4()
        .p_5()
        .bg(rgb(theme::active().bg_layer_01))
        .border_1()
        .border_color(rgb(theme::active().border_base))
        .rounded(px(RADIUS_PANEL))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child("Часы по направлениям"),
        );
    for direction in Direction::ALL {
        let item = report
            .directions
            .iter()
            .find(|item| item.direction == direction);
        let (hours, confidence, count) = item
            .map(|item| (item.hours, item.confidence, item.requirement_count))
            .unwrap_or((0.0, 0.0, 0));
        let pct = (hours / max).clamp(0.0, 1.0);
        chart = chart.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .w(px(84.0))
                        .text_xs()
                        .text_color(rgb(theme::active().text_muted))
                        .child(direction.title()),
                )
                .child(
                    div()
                        .flex_1()
                        .h(px(8.0))
                        .bg(rgb(theme::active().bg_layer_02))
                        .rounded(px(4.0))
                        .child(
                            div()
                                .h(px(8.0))
                                .rounded(px(4.0))
                                .bg(rgb(if hours > 0.0 {
                                    theme::direction_color(direction)
                                } else {
                                    theme::active().bg_layer_03
                                }))
                                .w(relative(pct)),
                        ),
                )
                .child(
                    div()
                        .w(px(68.0))
                        .text_xs()
                        .text_color(rgb(theme::active().text_base))
                        .font_family(theme::FONT_MONO)
                        .child(format!("{hours:.1} ч")),
                )
                .child(
                    div()
                        .w(px(116.0))
                        .text_xs()
                        .text_color(rgb(theme::active().text_faint))
                        .font_family(theme::FONT_MONO)
                        .child(format!("{count} тр · {:.0}%", confidence * 100.0)),
                ),
        );
    }
    chart
}

fn risk_section(title: &'static str, body: impl IntoElement) -> impl IntoElement {
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_3()
        .p_5()
        .bg(rgb(theme::active().bg_layer_01))
        .border_1()
        .border_color(rgb(theme::active().border_base))
        .rounded(px(RADIUS_PANEL))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme::active().text_faint))
                .child(title),
        )
        .child(body)
}

fn risk_card(risk: &RiskItem) -> impl IntoElement {
    let (bg, border, fg) = theme::state_style(risk.severity);
    let mut card = div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(border))
        .rounded(px(RADIUS_ROW))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(risk.title.clone()),
                )
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded(px(4.0))
                        .bg(rgb(theme::active().bg_deep))
                        .font_family(theme::FONT_MONO)
                        .text_xs()
                        .text_color(rgb(fg))
                        .child(format!("риск · {}", risk.severity.title())),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(theme::active().text_muted))
                .child(risk.detail.clone()),
        );
    for citation in risk.citations.iter().take(3) {
        card = card.child(citation_line(citation));
    }
    card
}

fn mismatch_card(mismatch: &MismatchItem) -> impl IntoElement {
    let (_, _, fg) = theme::state_style(RiskSeverity::Medium);
    let mut card = div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .bg(rgb(theme::active().bg_layer_02))
        .border_1()
        .border_color(rgb(theme::active().border_base))
        .rounded(px(RADIUS_ROW))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(mismatch.title.clone()),
                )
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded(px(4.0))
                        .bg(rgb(theme::active().warning_bg()))
                        .font_family(theme::FONT_MONO)
                        .text_xs()
                        .text_color(rgb(fg))
                        .child("профиль"),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(theme::active().text_muted))
                .child(mismatch.detail.clone()),
        );
    if !mismatch.missing_skills.is_empty() {
        card = card.child(
            div()
                .text_xs()
                .text_color(rgb(theme::active().text_base))
                .child(format!(
                    "Не указано в профиле: {}",
                    mismatch.missing_skills.join(", ")
                )),
        );
    }
    for citation in mismatch.citations.iter().take(2) {
        card = card.child(citation_line(citation));
    }
    card
}

fn citation_line(citation: &Citation) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .gap_3()
        .text_xs()
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_color(rgb(theme::active().text_faint))
                .child(format!("«{}»", citation.quote)),
        )
        .child(
            div()
                .flex_none()
                .font_family(theme::FONT_MONO)
                .text_color(rgb(theme::active().text_accent))
                .child(citation.anchor_label()),
        )
}

fn qa_hints() -> impl IntoElement {
    let hints = [
        "Какие требования к безопасности?",
        "Какой срок реализации первого этапа?",
        "Что сказано про авторизацию и роли доступа?",
        "Какие требования к производительности и нагрузке?",
    ];
    let mut list = div().flex().flex_col().gap_3();
    for hint in hints {
        list = list.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .text_color(rgb(theme::active().text_accent))
                        .child("→"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(theme::active().text_muted))
                        .child(hint),
                ),
        );
    }
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_4()
        .p_5()
        .bg(rgb(theme::active().bg_layer_01))
        .border_1()
        .border_dashed()
        .border_color(rgb(theme::active().border_strong))
        .rounded(px(RADIUS_PANEL))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child("Спросите ТЗ на естественном языке"),
        )
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(theme::active().text_faint))
                .child("Задайте вопрос своими словами. Приложение найдёт подходящие пункты в ТЗ и покажет ответ с цитатами — или честно скажет, если в документе об этом ничего нет."),
        )
        .child(list)
}

fn document_date_label(iso: &str) -> &str {
    iso.get(..10).unwrap_or(iso)
}

#[allow(clippy::too_many_arguments)]
fn ui_field(
    cx: &mut Context<TseckApp>,
    field: FieldId,
    label: &'static str,
    value: &str,
    placeholder: &'static str,
    focused: bool,
    hint: Option<&'static str>,
) -> impl IntoElement {
    let listener = cx.listener(move |this, _: &ClickEvent, window, cx| {
        this.focus_field(field, window, cx);
    });
    let (shown, shown_color) = if value.is_empty() {
        (placeholder.to_string(), theme::active().text_faint)
    } else {
        (value.to_string(), theme::active().text_base)
    };
    let mut wrapper = div()
        .flex()
        .flex_col()
        .gap_1()
        .flex_1()
        .min_w(px(160.0))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme::active().text_faint))
                .whitespace_normal()
                .child(label),
        )
        .child(
            div()
                .id(field.key())
                .w_full()
                .min_h(px(36.0))
                .px_4()
                .py_2()
                .bg(rgb(theme::active().bg_input))
                .border_1()
                .border_color(rgb(if focused {
                    theme::active().text_accent
                } else {
                    theme::active().border_base
                }))
                .rounded(px(RADIUS_ROW))
                .text_sm()
                .text_color(rgb(shown_color))
                .cursor_pointer()
                .child(shown)
                .on_click(listener),
        );
    if let Some(hint) = hint {
        wrapper = wrapper.child(
            div()
                .w_full()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(theme::active().text_faint))
                .child(hint),
        );
    }
    wrapper
}

fn ui_button(
    id: impl Into<String>,
    label: &'static str,
    primary: bool,
    disabled: bool,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let id: String = id.into();
    let mut button = div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .h(px(34.0))
        .px_4()
        .rounded(px(RADIUS_ROW))
        .text_sm()
        .font_weight(FontWeight::MEDIUM);
    if primary {
        button = button
            .bg(rgb(theme::active().accent))
            .text_color(rgb(theme::active().on_accent));
    } else {
        button = button
            .bg(rgb(theme::active().bg_layer_01))
            .border_1()
            .border_color(rgb(theme::active().border_base))
            .text_color(rgb(theme::active().text_base));
    }
    if disabled {
        button = button.opacity(0.45);
    } else {
        button = button
            .cursor_pointer()
            .hover(move |style| {
                if primary {
                    style.bg(rgb(theme::active().accent_hover))
                } else {
                    style
                        .bg(rgb(theme::active().bg_layer_02))
                        .border_color(rgb(theme::active().border_strong))
                }
            })
            .on_click(handler);
    }
    button.child(label)
}

struct AboutView {
    theme: theme::Theme,
}

impl Render for AboutView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        theme::set_active(self.theme);
        let t = self.theme;
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .p_6()
            .bg(rgb(t.bg_base))
            .text_color(rgb(t.text_base))
            .font_family(theme::FONT_UI)
            .child(
                div()
                    .size(px(56.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(theme::RADIUS_PANEL))
                    .bg(rgb(t.accent))
                    .text_color(rgb(t.on_accent))
                    .font_weight(FontWeight::BOLD)
                    .text_xl()
                    .child("T"),
            )
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("TSeck"),
            )
            .child(
                div()
                    .font_family(theme::FONT_MONO)
                    .text_xs()
                    .text_color(rgb(t.text_faint))
                    .child(format!("Версия {VERSION}")),
            )
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .whitespace_normal()
                    .text_sm()
                    .text_color(rgb(t.text_muted))
                    .child("Анализ технических заданий: оценка сроков, риски и отчёт PDF."),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(t.text_faint))
                    .child("© 2026 TSeck · Apache-2.0"),
            )
    }
}

fn open_about_window(cx: &mut App) {
    let t = theme::active();
    let bounds = Bounds::centered(None, size(px(420.0), px(320.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("О TSeck".into()),
                ..Default::default()
            }),
            app_id: Some("ru.tseck.app".to_string()),
            ..Default::default()
        },
        move |_window, cx| cx.new(|_| AboutView { theme: t }),
    )
    .detach_and_log_err(cx);
}

fn open_main_window(cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1240.0), px(820.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("TSeck".into()),
                ..Default::default()
            }),
            app_id: Some("ru.tseck.app".to_string()),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| TseckApp::new(window, cx)),
    )
    .detach_and_log_err(cx);
}

fn app_menus() -> Vec<Menu> {
    vec![
        Menu::new("TSeck").items([
            MenuItem::action("О TSeck", AboutApp),
            MenuItem::separator(),
            MenuItem::action("Настройки…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Скрыть TSeck", HideApp),
            MenuItem::action("Скрыть остальные", HideOtherApps),
            MenuItem::action("Показать все", ShowAllApps),
            MenuItem::separator(),
            MenuItem::action("Завершить TSeck", QuitApp),
        ]),
        Menu::new("Файл").items([MenuItem::action("Закрыть окно", CloseWindow)]),
        Menu::new("Правка").items([
            MenuItem::action("Отменить", UndoField),
            MenuItem::action("Повторить", RedoField),
            MenuItem::separator(),
            MenuItem::os_action("Вырезать", CutField, OsAction::Cut),
            MenuItem::os_action("Копировать", CopyField, OsAction::Copy),
            MenuItem::os_action("Вставить", PasteField, OsAction::Paste),
            MenuItem::os_action("Выбрать всё", SelectAllField, OsAction::SelectAll),
        ]),
        Menu::new("Вид").items([
            MenuItem::action("Дашборд", ShowDashboard),
            MenuItem::action("Документы", ShowDocuments),
            MenuItem::action("Вопросы по ТЗ", ShowQa),
            MenuItem::action("Команда", ShowTeam),
            MenuItem::action("Отчёт", ShowReport),
            MenuItem::action("Настройки", ShowSettings),
            MenuItem::separator(),
            MenuItem::action("Свернуть / развернуть панель", ToggleSidebar),
            MenuItem::separator(),
            MenuItem::action("Во весь экран", ToggleFullscreen),
        ]),
        Menu::new("Окно").items([
            MenuItem::action("Свернуть", MinimizeWindow),
            MenuItem::action("Изменить масштаб", ZoomWindow),
        ]),
    ]
}

fn register_actions(cx: &mut App) {
    cx.on_action(|_: &QuitApp, cx| cx.quit());
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOtherApps, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAllApps, cx| cx.unhide_other_apps());
    cx.on_action(|_: &AboutApp, cx| open_about_window(cx));
    cx.on_action(|_: &MinimizeWindow, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| window.minimize_window());
        }
    });
    cx.on_action(|_: &ZoomWindow, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| window.zoom_window());
        }
    });
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| window.remove_window());
        }
    });
    cx.on_action(|_: &ToggleFullscreen, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| window.toggle_fullscreen());
        }
    });
}

fn bind_app_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", QuitApp, None),
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("cmd-alt-h", HideOtherApps, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", MinimizeWindow, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-b", ToggleSidebar, None),
        KeyBinding::new("cmd-1", ShowDashboard, None),
        KeyBinding::new("cmd-2", ShowDocuments, None),
        KeyBinding::new("cmd-3", ShowQa, None),
        KeyBinding::new("cmd-4", ShowTeam, None),
        KeyBinding::new("cmd-5", ShowReport, None),
        KeyBinding::new("cmd-6", ShowSettings, None),
        KeyBinding::new("ctrl-cmd-f", ToggleFullscreen, None),
        KeyBinding::new("cmd-z", UndoField, None),
        KeyBinding::new("cmd-shift-z", RedoField, None),
        KeyBinding::new("cmd-c", CopyField, None),
        KeyBinding::new("cmd-x", CutField, None),
        KeyBinding::new("cmd-v", PasteField, None),
        KeyBinding::new("cmd-a", SelectAllField, None),
    ]);
}

/// Open the TSeck dashboard window.
pub fn run() {
    let app = application()
        .with_assets(crate::assets::Assets)
        .with_quit_mode(QuitMode::Default);
    app.on_reopen(|cx| {
        if cx.windows().is_empty() {
            open_main_window(cx);
        }
    });
    app.run(|cx: &mut App| {
        theme::install_fonts(cx);
        register_actions(cx);
        bind_app_keys(cx);
        cx.set_menus(app_menus());
        open_main_window(cx);
        cx.activate(true);
    });
}
