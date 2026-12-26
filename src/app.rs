use std::path::{Path, PathBuf};

use gpui::prelude::FluentBuilder;
use gpui::{
    Animation, AnimationExt, App, AppContext, Bounds, ClickEvent, ClipboardItem, Context,
    ExternalPaths, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding,
    KeyDownEvent, Menu, MenuItem, MouseButton, MouseDownEvent, MouseMoveEvent, OsAction,
    ParentElement, PathPromptOptions, QuitMode, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, TaskExt, TitlebarOptions, Transformation, Window,
    WindowBounds, WindowOptions, actions, deferred, div, ease_out_quint, img, percentage, px,
    relative, rgb, rgba, size, svg,
};
use gpui_platform::application;
use std::time::Duration;

use crate::VERSION;
use crate::analysis::{self, AnalysisProgress};
use crate::db::Store;
use crate::document;
use crate::llm;
use crate::model::{
    AnalysisReport, AnalysisUsage, Citation, ConnectorSettings, Direction, DocumentInfo,
    DocumentRecord, LlmProvider, MismatchItem, RiskItem, RiskSeverity, TeamMember, UsageStats,
};
use crate::rag;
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
        ShowTeam,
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
    Team,
    Settings,
}

impl Tab {
    const ALL: [Tab; 4] = [Tab::Dashboard, Tab::Documents, Tab::Team, Tab::Settings];

    fn key(self) -> &'static str {
        match self {
            Tab::Dashboard => "tab-dashboard",
            Tab::Documents => "tab-documents",
            Tab::Team => "tab-team",
            Tab::Settings => "tab-settings",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Tab::Dashboard => "Дашборд",
            Tab::Documents => "Документы",
            Tab::Team => "Команда",
            Tab::Settings => "Настройки",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Tab::Dashboard => "icons/dashboard.svg",
            Tab::Documents => "icons/documents.svg",
            Tab::Team => "icons/team.svg",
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
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChatRole {
    User,
    Assistant,
}

#[derive(Clone)]
struct ChatMessage {
    role: ChatRole,
    text: String,
    citations: Vec<Citation>,
}

#[derive(Clone)]
struct ChatStreamState {
    status: String,
    answer: String,
}

enum ChatEvent {
    Status(String),
    Delta(String),
    Finished(Result<rag::ChatStreamResult, String>),
}

#[derive(Clone, Copy)]
enum ChatDrag {
    Move {
        start_x: f32,
        start_y: f32,
        start_left: f32,
        start_top: f32,
    },
    Resize {
        start_x: f32,
        start_y: f32,
        start_width: f32,
        start_height: f32,
    },
}

#[derive(Clone, Default)]
struct CliProbeState {
    provider: Option<LlmProvider>,
    loading: bool,
    probe: Option<llm::CliProbe>,
}

#[derive(Clone)]
struct DocumentViewerState {
    line_start: usize,
    line_end: usize,
    quote: String,
}

struct PdfPreviewState {
    pdf_bytes: Vec<u8>,
    page_paths: Vec<PathBuf>,
    temp_dir: PathBuf,
    suggested_name: String,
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
    chat_open: bool,
    chat_messages: Vec<ChatMessage>,
    chat_streaming: Option<ChatStreamState>,
    chat_scroll: ScrollHandle,
    chat_width: f32,
    chat_height: f32,
    chat_left: f32,
    chat_top: f32,
    chat_drag: Option<ChatDrag>,
    theme: theme::Theme,
    llm_ready: bool,
    sidebar_collapsed: bool,
    selected_direction: Option<Direction>,
    scope_document_id: Option<i64>,
    selected_sections: Vec<String>,
    dashboard_picker_open: bool,
    document_expanded: bool,
    document_scroll: ScrollHandle,
    document_scroll_drag: Option<(f32, usize)>,
    cli_probe: CliProbeState,
    model_menu_open: bool,
    analysis_progress: Option<AnalysisProgress>,
    document_viewer: Option<DocumentViewerState>,
    document_viewer_scroll: ScrollHandle,
    document_viewer_drag: Option<(f32, usize)>,
    pdf_preview: Option<PdfPreviewState>,
    pdf_preview_scroll: ScrollHandle,
    pdf_preview_drag: Option<(f32, usize)>,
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
                    "Не удалось открыть локальные данные: {open_error}. Используется временное хранилище."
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
        let mut analysis = active_document.as_ref().and_then(|document| {
            store
                .latest_analysis_for_document(document.id)
                .unwrap_or_else(|load_error| {
                    error = Some(format!("Не удалось прочитать прошлый отчёт: {load_error}"));
                    None
                })
        });
        if let (Some(document), Some(report)) = (active_document.as_ref(), analysis.as_mut()) {
            analysis::refresh_report_metrics(report, document, &members);
        }
        let selected_direction = analysis.as_ref().and_then(default_direction);
        let scope_document_id = active_document.as_ref().map(|document| document.id);
        let selected_sections = active_document
            .as_ref()
            .map(|document| {
                document::top_level_sections(document)
                    .into_iter()
                    .map(|section| section.key)
                    .collect()
            })
            .unwrap_or_default();
        let app = Self {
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
            chat_open: false,
            chat_messages: Vec::new(),
            chat_streaming: None,
            chat_scroll: ScrollHandle::new(),
            chat_width: 620.0,
            chat_height: 580.0,
            chat_left: 300.0,
            chat_top: 84.0,
            chat_drag: None,
            theme,
            llm_ready,
            sidebar_collapsed: true,
            selected_direction,
            scope_document_id,
            selected_sections,
            dashboard_picker_open: false,
            document_expanded: false,
            document_scroll: ScrollHandle::new(),
            document_scroll_drag: None,
            cli_probe: CliProbeState::default(),
            model_menu_open: false,
            analysis_progress: None,
            document_viewer: None,
            document_viewer_scroll: ScrollHandle::new(),
            document_viewer_drag: None,
            pdf_preview: None,
            pdf_preview_scroll: ScrollHandle::new(),
            pdf_preview_drag: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            status: None,
            error,
            busy: false,
        };
        cx.defer_in(window, |app, _, cx| app.ensure_cli_probe(cx));
        app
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
        }
    }

    fn focus_field(&mut self, field: FieldId, window: &mut Window, cx: &mut Context<Self>) {
        self.focused_field = Some(field);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        if key == "escape" && self.document_viewer.is_some() {
            self.document_viewer = None;
            self.document_viewer_drag = None;
            cx.notify();
            return;
        }
        if key == "escape" && self.pdf_preview.is_some() {
            self.cleanup_pdf_preview();
            cx.notify();
            return;
        }
        if key == "escape" && self.chat_open {
            self.close_chat(cx);
            return;
        }
        let Some(field) = self.focused_field else {
            return;
        };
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
            self.send_chat(cx);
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

    fn select_provider(&mut self, provider: LlmProvider, cx: &mut Context<Self>) {
        self.settings.provider = provider;
        self.error = None;
        self.model_menu_open = false;
        if matches!(provider, LlmProvider::OpenCode | LlmProvider::ChatGpt) {
            self.start_cli_probe(provider, cx);
        } else {
            self.cli_probe = CliProbeState::default();
            cx.notify();
        }
    }

    fn start_cli_probe(&mut self, provider: LlmProvider, cx: &mut Context<Self>) {
        self.cli_probe = CliProbeState {
            provider: Some(provider),
            loading: true,
            probe: None,
        };
        self.model_menu_open = false;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let probe = cx
                .background_spawn(async move { llm::probe_cli(provider) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.settings.provider == provider {
                    this.cli_probe = CliProbeState {
                        provider: Some(provider),
                        loading: false,
                        probe: Some(probe),
                    };
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn ensure_cli_probe(&mut self, cx: &mut Context<Self>) {
        if matches!(
            self.settings.provider,
            LlmProvider::OpenCode | LlmProvider::ChatGpt
        ) && self.cli_probe.provider != Some(self.settings.provider)
            && !self.cli_probe.loading
        {
            let provider = self.settings.provider;
            self.start_cli_probe(provider, cx);
        }
    }

    fn cleanup_pdf_preview(&mut self) {
        if let Some(preview) = self.pdf_preview.take() {
            let _ = std::fs::remove_dir_all(&preview.temp_dir);
        }
        self.pdf_preview_drag = None;
    }

    fn close_pdf_preview(&mut self, cx: &mut Context<Self>) {
        self.cleanup_pdf_preview();
        cx.notify();
    }

    fn open_document_viewer(&mut self, citation: &Citation, cx: &mut Context<Self>) {
        if self.active_document.is_none() {
            return;
        }
        let line_start = citation.line_start.max(1);
        let line_end = citation.line_end.max(line_start);
        let handle = ScrollHandle::new();
        handle.scroll_to_top_of_item(line_start.saturating_sub(5).saturating_sub(1));
        self.document_viewer_scroll = handle;
        self.document_viewer_drag = None;
        self.document_viewer = Some(DocumentViewerState {
            line_start,
            line_end,
            quote: citation.quote.clone(),
        });
        cx.notify();
    }

    fn close_document_viewer(&mut self, cx: &mut Context<Self>) {
        self.document_viewer = None;
        self.document_viewer_drag = None;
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
            Ok(_) => {
                match self
                    .store
                    .save_settings(&self.settings)
                    .and_then(|()| self.store.mark_llm_ready())
                {
                    Ok(()) => {
                        self.llm_ready = true;
                        self.error = None;
                        self.focused_field = None;
                        self.model_menu_open = false;
                        self.tab = Tab::Dashboard;
                        self.status = Some("Подключение готово".to_string());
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
                LlmProvider::OpenAi => "Сервис OpenAI или совместимый адрес",
                LlmProvider::OpenCode => "Ваши модели из OpenCode",
                LlmProvider::ChatGpt => "ChatGPT через Codex",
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
                            .child(provider.connection_title()),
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
                        this.select_provider(provider, cx);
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
                            .child("ПОДКЛЮЧЕНИЕ"),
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
                            .child("Чтобы анализировать ТЗ и отвечать на вопросы, выберите способ подключения. Его можно изменить позже в «Настройках»."),
                    ),
            )
            .child(providers)
            .child(provider_form(cx, &self.settings, self.focused_field, &self.cli_probe, self.model_menu_open));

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
                .justify_end()
                .gap_3()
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
                    self.model_menu_open = false;
                    self.status = Some("Настройки сохранены".to_string());
                }
                Err(error) => self.error = Some(error),
            },
            Err(error) => self.error = Some(format!("Проверьте настройки подключения: {error}")),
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
                let mut analysis =
                    self.store
                        .latest_analysis_for_document(id)
                        .unwrap_or_else(|error| {
                            self.error = Some(error);
                            None
                        });
                if let Some(report) = analysis.as_mut() {
                    analysis::refresh_report_metrics(report, &document, &self.members);
                }
                self.analysis = analysis;
                self.status = Some(format!("Открыт документ «{}»", document.name));
                self.active_document = Some(document);
                self.reset_scope_selection();
                self.error = None;
                self.selected_direction = self.analysis.as_ref().and_then(default_direction);
                self.dashboard_picker_open = false;
                self.document_expanded = false;
                self.document_scroll = ScrollHandle::new();
                self.document_scroll_drag = None;
                self.document_viewer = None;
                self.document_viewer_drag = None;
                self.chat_messages.clear();
                self.chat_streaming = None;
                self.question_input.clear();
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
                self.selected_direction = None;
                self.dashboard_picker_open = false;
                self.document_expanded = false;
                self.document_scroll = ScrollHandle::new();
                self.document_scroll_drag = None;
                self.document_viewer = None;
                self.document_viewer_drag = None;
                self.chat_messages.clear();
                self.chat_streaming = None;
                self.reload_documents();
                if self.active_document.is_none() {
                    self.active_document = self
                        .documents
                        .first()
                        .and_then(|info| self.store.get_document(info.id).ok().flatten());
                    self.analysis = self.active_document.as_ref().and_then(|document| {
                        self.store
                            .latest_analysis_for_document(document.id)
                            .unwrap_or(None)
                    });
                    self.reset_scope_selection();
                    if let (Some(document), Some(report)) =
                        (self.active_document.as_ref(), self.analysis.as_mut())
                    {
                        analysis::refresh_report_metrics(report, document, &self.members);
                    }
                    self.selected_direction = self.analysis.as_ref().and_then(default_direction);
                }
            }
            Err(error) => self.error = Some(error),
        }
        cx.notify();
    }

    fn open_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chat_open = true;
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);
        self.chat_left = ((viewport_width - self.chat_width) / 2.0).max(24.0);
        self.chat_top = 84.0_f32.min((viewport_height - self.chat_height - 24.0).max(16.0));
        self.chat_scroll.scroll_to_bottom();
        self.focused_field = Some(FieldId::Question);
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn close_chat(&mut self, cx: &mut Context<Self>) {
        self.chat_open = false;
        if self.focused_field == Some(FieldId::Question) {
            self.focused_field = None;
        }
        self.chat_drag = None;
        cx.notify();
    }

    fn update_chat_drag(&mut self, event: &MouseMoveEvent, window: &Window) {
        let Some(drag) = self.chat_drag else {
            return;
        };
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);
        match drag {
            ChatDrag::Move {
                start_x,
                start_y,
                start_left,
                start_top,
            } => {
                let delta_x = f32::from(event.position.x) - start_x;
                let delta_y = f32::from(event.position.y) - start_y;
                let max_left = (viewport_width - self.chat_width - 12.0).max(12.0);
                let max_top = (viewport_height - self.chat_height - 12.0).max(12.0);
                self.chat_left = (start_left + delta_x).clamp(12.0, max_left);
                self.chat_top = (start_top + delta_y).clamp(12.0, max_top);
            }
            ChatDrag::Resize {
                start_x,
                start_y,
                start_width,
                start_height,
            } => {
                let delta_x = f32::from(event.position.x) - start_x;
                let delta_y = f32::from(event.position.y) - start_y;
                let max_width = (viewport_width - self.chat_left - 12.0).clamp(380.0, 1100.0);
                let max_height = (viewport_height - self.chat_top - 12.0).clamp(360.0, 820.0);
                self.chat_width = (start_width + delta_x).clamp(380.0, max_width);
                self.chat_height = (start_height + delta_y).clamp(360.0, max_height);
            }
        }
    }

    fn end_chat_drag(&mut self, cx: &mut Context<Self>) {
        if self.chat_drag.is_some() {
            self.chat_drag = None;
            cx.notify();
        }
    }

    fn send_chat(&mut self, cx: &mut Context<Self>) {
        if self.chat_streaming.is_some() {
            return;
        }
        let question = self.question_input.trim().to_string();
        if question.is_empty() {
            self.status = Some("Введите вопрос по ТЗ или отчёту".to_string());
            cx.notify();
            return;
        }
        let Some(document) = self.active_document.clone() else {
            self.error =
                Some("Сначала загрузите и выберите документ на вкладке «Документы»".into());
            cx.notify();
            return;
        };
        let report = self.analysis.clone();
        let history: Vec<(bool, String)> = self
            .chat_messages
            .iter()
            .rev()
            .take(8)
            .rev()
            .map(|message| (message.role == ChatRole::User, message.text.clone()))
            .collect();
        let settings = self.settings.clone();
        let document_id = document.id;
        self.chat_messages.push(ChatMessage {
            role: ChatRole::User,
            text: question.clone(),
            citations: Vec::new(),
        });
        self.question_input.clear();
        self.focused_field = Some(FieldId::Question);
        self.error = None;
        self.chat_streaming = Some(ChatStreamState {
            status: "Ищет ответы в ТЗ…".to_string(),
            answer: String::new(),
        });
        self.chat_scroll.scroll_to_bottom();
        cx.notify();

        let (sender, receiver) = std::sync::mpsc::channel::<ChatEvent>();
        cx.spawn(async move |_, cx| {
            let worker = sender.clone();
            let status_sender = sender.clone();
            let delta_sender = sender.clone();
            cx.background_spawn(async move {
                let result = rag::stream_chat(
                    &document,
                    report.as_ref(),
                    &history,
                    &question,
                    &settings,
                    &mut |status| {
                        let _ = status_sender.send(ChatEvent::Status(status.to_string()));
                    },
                    &mut |delta| {
                        let _ = delta_sender.send(ChatEvent::Delta(delta.to_string()));
                    },
                );
                let _ = worker.send(ChatEvent::Finished(result));
            })
            .await;
        })
        .detach();

        cx.spawn(async move |this, cx| {
            'outer: loop {
                let mut finished = false;
                loop {
                    match receiver.try_recv() {
                        Ok(ChatEvent::Status(status)) => {
                            let _ = this.update(cx, |this, cx| {
                                if let Some(stream) = this.chat_streaming.as_mut() {
                                    stream.status = status;
                                    cx.notify();
                                }
                            });
                        }
                        Ok(ChatEvent::Delta(delta)) => {
                            let _ = this.update(cx, |this, cx| {
                                if let Some(stream) = this.chat_streaming.as_mut() {
                                    stream.answer.push_str(&delta);
                                }
                                this.chat_scroll.scroll_to_bottom();
                                cx.notify();
                            });
                        }
                        Ok(ChatEvent::Finished(result)) => {
                            let _ = this.update(cx, |this, cx| {
                                this.chat_streaming = None;
                                if this
                                    .active_document
                                    .as_ref()
                                    .is_some_and(|document| document.id == document_id)
                                {
                                    match result {
                                        Ok(answer) => {
                                            this.chat_messages.push(ChatMessage {
                                                role: ChatRole::Assistant,
                                                text: answer.answer,
                                                citations: answer.citations,
                                            });
                                            this.status = Some("Ответ готов".to_string());
                                        }
                                        Err(error) => {
                                            this.chat_messages.push(ChatMessage {
                                                role: ChatRole::Assistant,
                                                text: format!("Не удалось получить ответ: {error}"),
                                                citations: Vec::new(),
                                            });
                                            this.status = None;
                                        }
                                    }
                                    this.chat_scroll.scroll_to_bottom();
                                    cx.notify();
                                }
                            });
                            finished = true;
                            break;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            let _ = this.update(cx, |this, cx| {
                                if this.chat_streaming.is_some() {
                                    this.chat_streaming = None;
                                    if this
                                        .active_document
                                        .as_ref()
                                        .is_some_and(|document| document.id == document_id)
                                    {
                                        this.chat_messages.push(ChatMessage {
                                            role: ChatRole::Assistant,
                                            text: "Не удалось получить ответ: соединение прервано."
                                                .to_string(),
                                            citations: Vec::new(),
                                        });
                                    }
                                    cx.notify();
                                }
                            });
                            finished = true;
                            break;
                        }
                    }
                }
                if finished {
                    break 'outer;
                }
                let stopped = this
                    .update(cx, |this, _| this.chat_streaming.is_none())
                    .unwrap_or(true);
                if stopped {
                    break 'outer;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(35))
                    .await;
            }
        })
        .detach();
    }

    fn reset_scope_selection(&mut self) {
        if let Some(document) = &self.active_document {
            self.scope_document_id = Some(document.id);
            self.selected_sections = document::top_level_sections(document)
                .into_iter()
                .map(|section| section.key)
                .collect();
        } else {
            self.scope_document_id = None;
            self.selected_sections.clear();
        }
    }

    fn toggle_scope_section(&mut self, key: String, cx: &mut Context<Self>) {
        let document_id = self.active_document.as_ref().map(|document| document.id);
        if document_id.is_some() && self.scope_document_id != document_id {
            self.reset_scope_selection();
        }
        if let Some(index) = self
            .selected_sections
            .iter()
            .position(|current| current == &key)
        {
            self.selected_sections.remove(index);
        } else {
            self.selected_sections.push(key);
        }
        self.error = None;
        cx.notify();
    }

    fn select_all_sections(&mut self, cx: &mut Context<Self>) {
        self.reset_scope_selection();
        self.error = None;
        cx.notify();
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
        let selected_sections = if self.scope_document_id == Some(document.id) {
            self.selected_sections.clone()
        } else {
            document::top_level_sections(&document)
                .into_iter()
                .map(|section| section.key)
                .collect()
        };
        if selected_sections.is_empty() {
            self.error = Some("Отметьте хотя бы один раздел ТЗ для анализа".to_string());
            cx.notify();
            return;
        }
        self.busy = true;
        self.error = None;
        self.status = Some("Идёт анализ…".to_string());
        self.analysis_progress = Some(AnalysisProgress {
            current: 0,
            total: 0,
            title: "Запуск анализа".to_string(),
            detail: "Проверяю подключение и готовлю оценку".to_string(),
            steps: Vec::new(),
        });
        cx.notify();
        let members = self.members.clone();
        let settings = self.settings.clone();
        let store = self.store.clone();
        let (sender, receiver) = std::sync::mpsc::channel::<AnalysisProgress>();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let report = analysis::analyze_with_scope(
                        &document,
                        &members,
                        &settings,
                        &selected_sections,
                        move |progress| {
                            let _ = sender.send(progress);
                        },
                    )?;
                    let save_result = store.save_analysis(&report);
                    Ok::<_, String>((report, save_result))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                this.analysis_progress = None;
                match outcome {
                    Ok((report, save_result)) => {
                        self_after_analysis(this, report, save_result, cx);
                    }
                    Err(error) => {
                        this.error = Some(format!("Анализ не выполнен: {error}"));
                        this.status = None;
                        cx.notify();
                    }
                }
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let mut last: Option<AnalysisProgress> = None;
            loop {
                while let Ok(progress) = receiver.try_recv() {
                    last = Some(progress);
                }
                if let Some(progress) = &last {
                    let _ = this.update(cx, |this, cx| {
                        if this.busy && this.analysis_progress.is_some() {
                            this.analysis_progress = Some(progress.clone());
                            cx.notify();
                        }
                    });
                }
                let done = this
                    .update(cx, |this, _| !this.busy || this.analysis_progress.is_none())
                    .unwrap_or(true);
                if done {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(120))
                    .await;
            }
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
        let suggested_name = format!("tseck-report-{}.pdf", safe_stem(&report.document_name));
        self.busy = true;
        self.error = None;
        self.status = Some("Готовлю предпросмотр PDF…".to_string());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let preview = report::render_pdf_preview(&report)?;
                    let nonce = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| duration.as_nanos())
                        .unwrap_or(0);
                    let dir = std::env::temp_dir()
                        .join(format!("tseck-pdf-preview-{}-{nonce}", std::process::id()));
                    std::fs::create_dir_all(&dir).map_err(|error| {
                        format!("не удалось создать каталог предпросмотра: {error}")
                    })?;
                    let mut page_paths = Vec::with_capacity(preview.page_svgs.len());
                    for (index, svg) in preview.page_svgs.iter().enumerate() {
                        let path = dir.join(format!("page-{:02}.svg", index + 1));
                        std::fs::write(&path, svg).map_err(|error| {
                            format!("не удалось сохранить страницу предпросмотра: {error}")
                        })?;
                        page_paths.push(path);
                    }
                    Ok::<_, String>((preview.pdf, page_paths, dir))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok((pdf_bytes, page_paths, temp_dir)) => {
                        this.error = None;
                        this.status = Some(format!(
                            "Предпросмотр PDF готов: страниц — {}",
                            page_paths.len()
                        ));
                        this.cleanup_pdf_preview();
                        this.pdf_preview_scroll = ScrollHandle::new();
                        this.pdf_preview_drag = None;
                        this.pdf_preview = Some(PdfPreviewState {
                            pdf_bytes,
                            page_paths,
                            temp_dir,
                            suggested_name,
                        });
                    }
                    Err(error) => {
                        this.error = Some(format!("Не удалось подготовить PDF: {error}"));
                        this.status = None;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_pdf_from_preview(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(preview) = self.pdf_preview.as_ref() else {
            return;
        };
        let pdf_bytes = preview.pdf_bytes.clone();
        let suggested = preview.suggested_name.clone();
        let directory = export_directory();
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
                    std::fs::write(&path_for_write, pdf_bytes).map_err(|error| {
                        format!("не удалось записать {}: {error}", path_for_write.display())
                    })?;
                    Ok::<PathBuf, String>(path_for_write)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(path) => {
                        this.tab = Tab::Dashboard;
                        this.error = None;
                        this.cleanup_pdf_preview();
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
                            .child(self.settings.display_label()),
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
        let content: gpui::AnyElement = match self.tab {
            Tab::Dashboard => self.render_dashboard(cx).into_any_element(),
            Tab::Documents => self.render_documents(cx).into_any_element(),
            Tab::Team => self.render_team(cx).into_any_element(),
            Tab::Settings => self.render_settings(cx).into_any_element(),
        };
        div().w_full().min_w(px(0.0)).child(content).with_animation(
            format!("tab-content-{}", self.tab.key()),
            Animation::new(Duration::from_millis(260)).with_easing(ease_out_quint()),
            |element, delta| {
                element
                    .opacity(delta)
                    .relative()
                    .top(px((1.0 - delta) * 8.0))
            },
        )
    }

    fn render_scope_selector(
        &self,
        document: &DocumentRecord,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let t = theme::active();
        let sections = document::top_level_sections(document);
        let synced = self.scope_document_id == Some(document.id);
        let selected_count = sections
            .iter()
            .filter(|section| !synced || self.selected_sections.contains(&section.key))
            .count();
        let all_selected = selected_count == sections.len();
        let mut chips = div().w_full().min_w(px(0.0)).flex().flex_wrap().gap_2();
        for (index, section) in sections.iter().enumerate() {
            let selected = !synced || self.selected_sections.contains(&section.key);
            let key = section.key.clone();
            let hover_bg = t.bg_layer_02;
            let chip = div()
                .id(format!("scope-section-{}-{index}", document.id))
                .min_w(px(0.0))
                .max_w(px(260.0))
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(px(RADIUS_ROW))
                .bg(rgb(if selected { t.bg_layer_02 } else { t.bg_input }))
                .border_1()
                .border_color(rgb(if selected {
                    t.text_accent
                } else {
                    t.border_base
                }))
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(hover_bg)))
                .child(if selected {
                    icon("icons/check.svg", 14.0, t.text_accent).into_any_element()
                } else {
                    div()
                        .flex_none()
                        .size(px(14.0))
                        .rounded(px(3.0))
                        .border_1()
                        .border_color(rgb(t.border_strong))
                        .into_any_element()
                })
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(if selected { t.text_base } else { t.text_muted }))
                        .child(section.title.clone()),
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.toggle_scope_section(key.clone(), cx);
                }));
            chips = chips.child(chip);
        }
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_base))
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
                            .min_w(px(220.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Разделы для анализа"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(t.text_muted))
                                    .child(format!(
                                        "Отмечено {} из {}. Внутри выбранных разделов модель сама отделит существующую систему от работ исполнителя.",
                                        selected_count,
                                        sections.len()
                                    )),
                            ),
                    )
                    .child(ui_button(
                        format!("scope-select-all-{}", document.id),
                        "Выбрать все",
                        false,
                        self.busy || all_selected,
                        cx.listener(|this, _: &ClickEvent, _, cx| this.select_all_sections(cx)),
                    )),
            )
            .child(chips)
    }

    fn render_dashboard(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = page_column(
            "Дашборд",
            "Выберите документ — полная оценка, графики и список фич на одной странице",
        );
        let Some(document) = &self.active_document else {
            return page.child(empty_state(
                "Пока нет документа",
                "Откройте вкладку «Документы», загрузите файл ТЗ — и он появится здесь для выбора.",
            ));
        };
        let t = theme::active();
        let doc_id = document.id;
        let report = self
            .analysis
            .as_ref()
            .filter(|report| report.document_id == doc_id);

        let mut selector = div().flex().flex_col().gap_1().flex_1().min_w(px(240.0));
        selector = selector.child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(t.text_faint))
                .child("Документ"),
        );
        let picker_open = self.dashboard_picker_open;
        let mut picker_area = div().relative().w_full().min_w(px(0.0)).flex().flex_col();
        let picker = div()
            .id("dashboard-document-select")
            .w_full()
            .min_h(px(38.0))
            .px_4()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .bg(rgb(t.bg_layer_02))
            .border_1()
            .border_color(rgb(if picker_open {
                t.text_accent
            } else {
                t.border_base
            }))
            .rounded(px(RADIUS_ROW))
            .cursor_pointer()
            .hover(move |style| style.border_color(rgb(t.text_accent)))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.dashboard_picker_open = !this.dashboard_picker_open;
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .w_full()
                    .truncate()
                    .text_sm()
                    .child(format!(
                        "{}  ·  {}",
                        document.name,
                        document.format.to_uppercase()
                    )),
            )
            .child(icon(
                if picker_open {
                    "icons/chevron-up.svg"
                } else {
                    "icons/chevron-down.svg"
                },
                18.0,
                t.text_accent,
            ));
        picker_area = picker_area.child(picker);
        if picker_open {
            let mut list = div()
                .id("dashboard-document-list")
                .w_full()
                .min_w(px(0.0))
                .max_h(px(240.0))
                .overflow_y_scroll()
                .scrollbar_width(px(6.0))
                .on_scroll(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                .occlude()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .bg(rgb(t.bg_layer_01))
                .border_1()
                .border_color(rgb(t.border_strong))
                .rounded(px(RADIUS_ROW))
                .shadow_lg();
            for info in &self.documents {
                let id = info.id;
                let active = id == doc_id;
                let hover_bg = t.bg_layer_02;
                let row = div()
                    .id(format!("dashboard-doc-option-{id}"))
                    .w_full()
                    .min_w(px(0.0))
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .rounded(px(RADIUS_ROW))
                    .cursor_pointer()
                    .bg(rgb(if active { t.bg_layer_02 } else { t.bg_layer_01 }))
                    .hover(move |style| style.bg(rgb(hover_bg)))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .whitespace_normal()
                            .text_xs()
                            .text_color(rgb(if active { t.text_accent } else { t.text_base }))
                            .child(format!("{} · {}", info.name, info.format.to_uppercase())),
                    )
                    .when(active, |this| {
                        this.child(icon("icons/check.svg", 14.0, t.text_accent))
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.select_document(id, cx);
                        this.tab = Tab::Dashboard;
                        cx.notify();
                    }));
                list = list.child(row);
            }
            picker_area = picker_area.child(
                deferred(
                    div()
                        .absolute()
                        .left(px(0.0))
                        .top(relative(1.0))
                        .w_full()
                        .pt_1()
                        .child(list),
                )
                .with_priority(2),
            );
        }
        selector = selector.child(picker_area);

        let mut toolbar = div()
            .flex()
            .items_center()
            .gap_2()
            .p_1()
            .rounded(px(RADIUS_PANEL))
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_base));
        if self.busy {
            toolbar = toolbar.child(
                div()
                    .px_2()
                    .text_xs()
                    .text_color(rgb(t.warning_fg))
                    .child("Идёт анализ…"),
            );
        }
        if report.is_some() {
            toolbar = toolbar.child(toolbar_icon_button(
                "report-export-pdf",
                "icons/pdf.svg",
                "Экспорт PDF",
                self.busy,
                cx.listener(|this, _: &ClickEvent, _, cx| this.export_pdf(cx)),
            ));
        }
        toolbar = toolbar.child(toolbar_icon_button(
            "dashboard-chat",
            "icons/chat.svg",
            "Чат по ТЗ",
            false,
            cx.listener(|this, _: &ClickEvent, window, cx| this.open_chat(window, cx)),
        ));
        let actions = toolbar;
        let header_row = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_wrap()
            .items_end()
            .justify_between()
            .gap_4()
            .child(selector)
            .child(actions);

        let mut content = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_4()
            .child(header_row)
            .child(self.render_scope_selector(document, cx));

        if let Some(error) = &self.error {
            content = content.child(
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

        if let Some(progress) = &self.analysis_progress {
            return page.child(content.child(fade_up(
                format!("analysis-progress-{doc_id}"),
                analysis_progress_card(progress, &t),
            )));
        }

        let Some(report) = report else {
            let profile_hint = if self.members.is_empty() {
                "Профиль команды пуст — добавьте участников на вкладке «Команда».".to_string()
            } else {
                format!("Профиль команды: {} участн.", self.members.len())
            };
            let card = div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap_3()
                .p_5()
                .bg(rgb(t.bg_layer_01))
                .border_1()
                .border_color(rgb(t.border_base))
                .rounded(px(RADIUS_PANEL))
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Анализ ещё не рассчитан"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_muted))
                        .child(format!(
                            "{} · {} · {}",
                            document.name,
                            document.format.to_uppercase(),
                            profile_hint
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(t.text_faint))
                        .child(
                            "Откройте вкладку «Документы» и запустите анализ — приложение оценит фичи, часы по направлениям, риски и несоответствия профилю.",
                        ),
                );
            return page.child(content.child(fade_up(format!("dash-empty-{doc_id}"), card)));
        };

        // ---------------- KPI cards with visual gauges/bars ----------------
        let total_hours = report.total_hours.max(0.1);
        let active_dirs = report
            .directions
            .iter()
            .filter(|item| item.hours > 0.0)
            .count();
        let mut hours_card = metric_card(&t, "Трудозатраты");
        hours_card = hours_card.child(
            div()
                .text_2xl()
                .font_family(theme::FONT_MONO)
                .font_weight(FontWeight::BOLD)
                .child(format!("{:.1} ч", report.total_hours)),
        );
        let mut stacked = div()
            .w_full()
            .h(px(8.0))
            .flex()
            .rounded(px(4.0))
            .overflow_hidden()
            .bg(rgb(t.bg_layer_03));
        for direction in Direction::ALL {
            let hours = report
                .directions
                .iter()
                .find(|item| item.direction == direction)
                .map(|item| item.hours)
                .unwrap_or(0.0);
            if hours > 0.0 {
                let share = (hours / total_hours).clamp(0.0, 1.0);
                let color = t.direction_color(direction);
                stacked = stacked.child(div().h(px(8.0)).bg(rgb(color)).with_animation(
                    format!("hours-seg-{doc_id}-{}", direction.key()),
                    Animation::new(Duration::from_millis(650)).with_easing(ease_out_quint()),
                    move |el, delta| el.w(relative(share * delta)),
                ));
            }
        }
        hours_card =
            hours_card
                .child(stacked)
                .child(div().text_xs().text_color(rgb(t.text_muted)).child(format!(
                    "{} направл. · {} фич",
                    active_dirs,
                    report.requirements.len()
                )));

        let prob = report.probability.clamp(0.0, 1.0);
        let prob_color = if prob >= 0.66 {
            t.success_fg
        } else if prob >= 0.4 {
            t.warning_fg
        } else {
            t.danger_fg
        };
        let prob_hint = if prob >= 0.66 {
            "высокая вероятность"
        } else if prob >= 0.4 {
            "средняя вероятность"
        } else {
            "высокий риск"
        };
        let prob_card = metric_card(&t, "Вероятность выполнения").child(
            div()
                .flex()
                .items_center()
                .gap_4()
                .child(ring_gauge(
                    format!("prob-ring-{doc_id}"),
                    prob,
                    prob_color,
                    t.bg_layer_03,
                    84.0,
                    format!("{:.0}%", prob * 100.0),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .text_color(rgb(t.text_base))
                                .child(prob_hint),
                        ),
                ),
        );

        let conf_card = metric_card(&t, "Уверенность и покрытие")
            .child(
                div()
                    .text_2xl()
                    .font_family(theme::FONT_MONO)
                    .font_weight(FontWeight::BOLD)
                    .child(format!("{:.0}%", report.confidence * 100.0)),
            )
            .child(progress_row(
                format!("conf-bar-{doc_id}"),
                "Уверенность",
                report.confidence,
                t.text_accent,
                &t,
            ))
            .child(progress_row(
                format!("cov-bar-{doc_id}"),
                "Покрытие объёма",
                report.coverage,
                t.info_fg,
                &t,
            ));

        let high = report
            .risks
            .iter()
            .filter(|risk| risk.severity == RiskSeverity::High)
            .count();
        let medium = report
            .risks
            .iter()
            .filter(|risk| risk.severity == RiskSeverity::Medium)
            .count();
        let low = report
            .risks
            .iter()
            .filter(|risk| risk.severity == RiskSeverity::Low)
            .count();
        let risk_card_metric = metric_card(&t, "Риски и несоответствия")
            .child(
                div()
                    .text_2xl()
                    .font_family(theme::FONT_MONO)
                    .font_weight(FontWeight::BOLD)
                    .child(format!("{}", report.risks.len() + report.mismatches.len())),
            )
            .child(
                div()
                    .w_full()
                    .grid()
                    .grid_cols(2)
                    .gap_2()
                    .child(severity_chip("высокие", high, t.danger_fg, &t))
                    .child(severity_chip("средние", medium, t.warning_fg, &t))
                    .child(severity_chip("низкие", low, t.text_muted, &t))
                    .child(severity_chip(
                        "профиль",
                        report.mismatches.len(),
                        t.info_fg,
                        &t,
                    )),
            );

        let metrics = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_wrap()
            .gap_4()
            .child(fade_up(format!("metric-hours-{doc_id}"), hours_card))
            .child(fade_up(format!("metric-prob-{doc_id}"), prob_card))
            .child(fade_up(format!("metric-conf-{doc_id}"), conf_card))
            .child(fade_up(format!("metric-risk-{doc_id}"), risk_card_metric));

        // ---------------- Hours chart (full width, inline feature accordion) ----------------
        let max_hours = report
            .directions
            .iter()
            .map(|item| item.hours)
            .fold(0.0f32, f32::max)
            .max(0.1);
        let mut hours_chart = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_2()
            .p_5()
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_base))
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
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Часы по направлениям"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_faint))
                            .child("нажмите на направление, чтобы раскрыть фичи"),
                    ),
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
                .unwrap_or((0.0, 0.0, 0, "Нет требований".to_string()));
            let selected = self.selected_direction == Some(direction);
            let color = t.direction_color(direction);
            let pct = if hours > 0.0 {
                (hours / max_hours).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let hover_bg = t.bg_layer_02;
            let row = div()
                .id(format!("direction-row-{doc_id}-{}", direction.key()))
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .rounded(px(RADIUS_ROW))
                .bg(rgb(if selected {
                    t.bg_layer_02
                } else {
                    t.bg_layer_01
                }))
                .border_1()
                .border_color(rgb(if selected {
                    t.text_accent
                } else {
                    t.bg_layer_01
                }))
                .cursor_pointer()
                .hover(move |style| style.bg(rgb(hover_bg)))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.selected_direction = if this.selected_direction == Some(direction) {
                        None
                    } else {
                        Some(direction)
                    };
                    cx.notify();
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(div().size(px(8.0)).rounded(px(4.0)).bg(rgb(color)))
                        .child(
                            div()
                                .w(px(92.0))
                                .text_sm()
                                .font_weight(if selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .child(direction.title()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .h(px(8.0))
                                .rounded(px(4.0))
                                .bg(rgb(t.bg_layer_03))
                                .child(
                                    div()
                                        .h(px(8.0))
                                        .rounded(px(4.0))
                                        .bg(rgb(color))
                                        .with_animation(
                                            format!("dir-bar-{doc_id}-{}", direction.key()),
                                            Animation::new(Duration::from_millis(650))
                                                .with_easing(ease_out_quint()),
                                            move |el, delta| el.w(relative(pct * delta)),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .w(px(70.0))
                                .text_right()
                                .text_sm()
                                .text_color(rgb(t.text_base))
                                .font_family(theme::FONT_MONO)
                                .child(format!("{hours:.1} ч")),
                        )
                        .child(
                            div()
                                .w(px(150.0))
                                .text_right()
                                .whitespace_normal()
                                .text_xs()
                                .text_color(rgb(t.text_faint))
                                .child(format!("{count} фич · {:.0}%", confidence * 100.0)),
                        )
                        .child(icon(
                            if selected {
                                "icons/chevron-up.svg"
                            } else {
                                "icons/chevron-down.svg"
                            },
                            16.0,
                            if selected {
                                t.text_accent
                            } else {
                                t.text_muted
                            },
                        )),
                )
                .child(
                    div()
                        .pl(px(20.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(t.text_faint))
                        .child(rationale),
                );

            let mut block = div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap_2()
                .child(row);
            if selected {
                let items: Vec<&crate::model::RequirementEstimate> = report
                    .requirements
                    .iter()
                    .filter(|item| item.direction == direction)
                    .collect();
                let mut panel = div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_4()
                    .rounded(px(RADIUS_ROW))
                    .bg(rgb(t.bg_layer_02))
                    .border_1()
                    .border_color(rgb(t.border_base))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("Список фич · {}", direction.title())),
                            )
                            .child(
                                div()
                                    .font_family(theme::FONT_MONO)
                                    .text_xs()
                                    .text_color(rgb(t.text_muted))
                                    .child(format!("{} фич · ~{:.1} ч", items.len(), hours)),
                            ),
                    );
                if items.is_empty() {
                    panel = panel.child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_muted))
                            .child("Для этого направления отдельные работы не выделены."),
                    );
                } else {
                    for (index, requirement) in items.iter().enumerate() {
                        let card = div()
                            .w_full()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .p_3()
                            .rounded(px(RADIUS_ROW))
                            .bg(rgb(t.bg_layer_01))
                            .border_1()
                            .border_color(rgb(t.border_base))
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
                                            .child(requirement.text.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .px_2()
                                            .py_1()
                                            .rounded(px(4.0))
                                            .bg(rgb(t.bg_layer_03))
                                            .font_family(theme::FONT_MONO)
                                            .text_xs()
                                            .text_color(rgb(t.text_accent))
                                            .child(format!("~{:.1} ч", requirement.hours)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .font_family(theme::FONT_MONO)
                                            .text_xs()
                                            .text_color(rgb(t.text_faint))
                                            .child(format!(
                                                "{} · уверенность {:.0}%",
                                                requirement.id,
                                                requirement.confidence * 100.0
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(220.0))
                                            .child(citation_row(cx, &requirement.citation)),
                                    ),
                            );
                        panel = panel.child(fade_up(
                            format!("feature-{doc_id}-{}-{index}", direction.key()),
                            card,
                        ));
                    }
                }
                block = block.child(fade_up(
                    format!("feature-panel-{doc_id}-{}", direction.key()),
                    panel,
                ));
            }
            hours_chart = hours_chart.child(block);
        }

        // ---------------- Distribution (compact, full width) ----------------
        let mut dist_card = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_base))
            .rounded(px(RADIUS_PANEL))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Распределение часов"),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_xs()
                            .text_color(rgb(t.text_faint))
                            .child(format!(
                                "Всего {:.1} ч · {} направлений",
                                report.total_hours, active_dirs
                            )),
                    ),
            );
        let mut dist_bar = div()
            .w_full()
            .h(px(18.0))
            .flex()
            .rounded(px(9.0))
            .overflow_hidden()
            .bg(rgb(t.bg_layer_02));
        for direction in Direction::ALL {
            let hours = report
                .directions
                .iter()
                .find(|item| item.direction == direction)
                .map(|item| item.hours)
                .unwrap_or(0.0);
            if hours > 0.0 {
                let share = (hours / total_hours).clamp(0.0, 1.0);
                let color = t.direction_color(direction);
                dist_bar = dist_bar.child(div().h(px(18.0)).bg(rgb(color)).with_animation(
                    format!("dist-seg-{doc_id}-{}", direction.key()),
                    Animation::new(Duration::from_millis(700)).with_easing(ease_out_quint()),
                    move |el, delta| el.w(relative(share * delta)),
                ));
            }
        }
        dist_card = dist_card.child(dist_bar);
        let mut legend = div().w_full().min_w(px(0.0)).flex().flex_wrap().gap_3();
        for direction in Direction::ALL {
            let hours = report
                .directions
                .iter()
                .find(|item| item.direction == direction)
                .map(|item| item.hours)
                .unwrap_or(0.0);
            if hours <= 0.0 {
                continue;
            }
            let color = t.direction_color(direction);
            let share = hours / total_hours;
            legend = legend.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(px(4.0))
                    .bg(rgb(t.bg_layer_02))
                    .child(div().size(px(8.0)).rounded(px(4.0)).bg(rgb(color)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(rgb(t.text_base))
                            .child(direction.title()),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_xs()
                            .text_color(rgb(t.text_muted))
                            .child(format!("{:.0}% · {:.1} ч", share * 100.0, hours)),
                    ),
            );
        }
        dist_card = dist_card.child(legend);

        let charts = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_4()
            .child(fade_up(format!("hours-chart-{doc_id}"), hours_chart))
            .child(fade_up(format!("dist-card-{doc_id}"), dist_card));

        // ---------------- Risks, mismatches, methodology ----------------
        let mut risks_card = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_base))
            .rounded(px(RADIUS_PANEL))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Риски и противоречия"),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_xs()
                            .text_color(rgb(t.text_muted))
                            .child(report.risks.len().to_string()),
                    ),
            );
        risks_card = risks_card.child(
            div()
                .w_full()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(t.text_muted))
                .child("Риски — это предположения и пункты для уточнения, а не вывод о невыполнимости ТЗ; они умеренно влияют на вероятность."),
        );
        if report.risks.is_empty() {
            risks_card = risks_card.child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_muted))
                    .child("Явных рисков и противоречий не найдено"),
            );
        } else {
            for risk in &report.risks {
                risks_card = risks_card.child(risk_card(risk, cx));
            }
        }

        let mut mismatches_card = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_base))
            .rounded(px(RADIUS_PANEL))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Несоответствия профилю команды"),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_xs()
                            .text_color(rgb(t.text_muted))
                            .child(report.mismatches.len().to_string()),
                    ),
            );
        mismatches_card = mismatches_card.child(
            div()
                .w_full()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(t.text_muted))
                .child("Несоответствие — повод уточнить объём или усилить команду; это не блокирует выполнение работ."),
        );
        if report.mismatches.is_empty() {
            mismatches_card = mismatches_card.child(
                div()
                    .text_sm()
                    .text_color(rgb(t.text_muted))
                    .child("Профиль команды покрывает найденные требования"),
            );
        } else {
            for mismatch in &report.mismatches {
                mismatches_card = mismatches_card.child(mismatch_card(mismatch, cx));
            }
        }

        let meta = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_base))
            .rounded(px(RADIUS_PANEL))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Как рассчитана оценка"),
            )
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .whitespace_normal()
                    .text_sm()
                    .text_color(rgb(t.text_muted))
                    .child(report.summary.clone()),
            )
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .whitespace_normal()
                    .text_xs()
                    .text_color(rgb(t.text_muted))
                    .child(format!(
                        "Оценка от {}{}",
                        document_date_label(&report.generated_at),
                        if report.scope_sections.is_empty() {
                            String::new()
                        } else {
                            format!(" · разделы: {}", report.scope_sections.join(", "))
                        }
                    )),
            );

        let mut details = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_4()
            .child(fade_up(format!("risks-card-{doc_id}"), risks_card))
            .child(fade_up(
                format!("mismatches-card-{doc_id}"),
                mismatches_card,
            ));
        if report.usage.total.requests > 0 || report.usage.total.available {
            details = details.child(fade_up(
                format!("usage-card-{doc_id}"),
                usage_card(&report.usage, &t),
            ));
        }
        details = details.child(fade_up(format!("meta-card-{doc_id}"), meta));

        page.child(
            content
                .child(fade_up(format!("metrics-{doc_id}"), metrics))
                .child(fade_up(format!("charts-{doc_id}"), charts))
                .child(details),
        )
    }

    fn render_documents(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = page_column("Документы", "PDF, DOCX, Markdown, HTML и обычный текст");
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
                                .child("Поддерживаются PDF, DOCX, Markdown, HTML и обычный текст."),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w(px(0.0))
                                .whitespace_normal()
                                .text_xs()
                                .text_color(rgb(theme::active().text_muted))
                                .child("Сканы и изображения пока не поддерживаются"),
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
                                if self
                                    .analysis
                                    .as_ref()
                                    .is_some_and(|report| report.document_id == document.id)
                                {
                                    "Обновить анализ"
                                } else {
                                    "Запустить анализ"
                                },
                                true,
                                self.busy,
                                cx.listener(|this, _: &ClickEvent, _, cx| this.start_analysis(cx)),
                            )),
                        ),
                )
                .child(self.render_document_preview(document, cx))
        } else {
            empty_state(
                "Документ не выбран",
                "Загрузите ТЗ или выберите его из списка выше.",
            )
        })
    }

    fn render_document_preview(
        &self,
        document: &DocumentRecord,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let t = theme::active();
        let mut wrap = div().w_full().min_w(px(0.0)).flex().flex_col().gap_3();
        let mut header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .min_w(px(0.0));
        header = header.child(div().text_xs().text_color(rgb(t.text_muted)).child(format!(
                    "Текст документа · {} строк",
                    document.markdown.lines().filter(|line| !line.trim().is_empty()).count()
                )));
        let expanded = self.document_expanded;
        let toggle = ui_button(
            "doc-toggle-preview",
            if expanded {
                "Свернуть"
            } else {
                "Развернуть"
            },
            false,
            false,
            cx.listener(|this, _: &ClickEvent, window, cx| {
                this.document_expanded = !this.document_expanded;
                this.document_scroll = ScrollHandle::new();
                this.document_scroll_drag = None;
                cx.on_next_frame(window, |_, _, cx| cx.notify());
                cx.notify();
            }),
        );
        wrap = wrap.child(header.child(div().flex_none().child(toggle)));
        if !expanded {
            return wrap;
        }

        let mut lines: Vec<&str> = document
            .markdown
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        if lines.is_empty() {
            lines.push("Документ пуст");
        }
        let line_count = lines.len().max(1);
        let viewer_height = 420.0f32;
        let track_height = viewer_height - 16.0;
        let max_offset = f32::from(self.document_scroll.max_offset().y);
        let offset = (-f32::from(self.document_scroll.offset().y)).max(0.0);
        let ratio = if max_offset > 1.0 {
            (offset / max_offset).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let thumb_height = if max_offset > 1.0 {
            (track_height * track_height / (track_height + max_offset)).clamp(36.0, track_height)
        } else {
            track_height
        };
        let thumb_top = ratio * (track_height - thumb_height);
        let thumb_color = t.border_strong;
        let scroll_drag = self.document_scroll_drag;

        let mut scroll_area = div()
            .id("doc-preview-scroll")
            .w_full()
            .min_w(px(0.0))
            .h(px(viewer_height))
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .pr(px(22.0))
            .overflow_y_scroll()
            .scrollbar_width(px(0.0))
            .track_scroll(&self.document_scroll)
            .on_scroll(cx.listener(|_, _, _, cx| cx.notify()));
        for line in &lines {
            let element = if let Some(heading) = line.strip_prefix("### ") {
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .whitespace_normal()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(t.text_base))
                    .child(heading.to_string())
            } else if let Some(heading) = line.strip_prefix("## ") {
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .whitespace_normal()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(t.text_accent))
                    .child(heading.to_string())
            } else if let Some(heading) = line.strip_prefix("# ") {
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .whitespace_normal()
                    .text_lg()
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(t.text_accent))
                    .child(heading.to_string())
            } else if line.starts_with("- ") || line.starts_with("* ") || line.starts_with("• ") {
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .items_start()
                    .gap_2()
                    .pl(px(6.0))
                    .child(div().text_xs().text_color(rgb(t.text_faint)).child("•"))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .whitespace_normal()
                            .text_xs()
                            .text_color(rgb(t.text_base))
                            .child(
                                line.trim_start_matches(['-', '*', '•', ' '])
                                    .trim()
                                    .to_string(),
                            ),
                    )
            } else {
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .whitespace_normal()
                    .text_xs()
                    .text_color(rgb(t.text_base))
                    .child(line.to_string())
            };
            scroll_area = scroll_area.child(element);
        }

        let track = div()
            .id("doc-preview-scrollbar")
            .absolute()
            .top(px(8.0))
            .right(px(2.0))
            .w(px(10.0))
            .h(px(track_height - 16.0))
            .rounded(px(5.0))
            .bg(rgb(t.bg_layer_02))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.document_scroll_drag =
                        Some((f32::from(event.position.y), this.document_scroll.top_item()));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if let Some((start_y, start_item)) = this.document_scroll_drag {
                    let delta = (f32::from(event.position.y) - start_y) / track_height;
                    let target = (start_item as f32 + delta * line_count as f32)
                        .round()
                        .clamp(0.0, line_count.saturating_sub(1) as f32)
                        as usize;
                    this.document_scroll.scroll_to_top_of_item(target);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.document_scroll_drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.document_scroll_drag = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(1.0))
                    .top(px(thumb_top))
                    .w(px(8.0))
                    .h(px(thumb_height))
                    .rounded(px(4.0))
                    .bg(rgb(if scroll_drag.is_some() {
                        t.text_accent
                    } else {
                        thumb_color
                    })),
            );

        wrap.child(
            div()
                .relative()
                .w_full()
                .min_w(px(0.0))
                .h(px(viewer_height))
                .rounded(px(RADIUS_ROW))
                .border_1()
                .border_color(rgb(t.border_base))
                .bg(rgb(t.bg_input))
                .overflow_hidden()
                .child(scroll_area)
                .child(track),
        )
    }

    fn render_pdf_preview(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::active();
        let Some(preview) = &self.pdf_preview else {
            return div();
        };
        let page_count = preview.page_paths.len();
        let viewer_height = 540.0f32;
        let track_height = viewer_height - 16.0;
        let max_offset = f32::from(self.pdf_preview_scroll.max_offset().y);
        let offset = (-f32::from(self.pdf_preview_scroll.offset().y)).max(0.0);
        let ratio = if max_offset > 1.0 {
            (offset / max_offset).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let thumb_height = if max_offset > 1.0 {
            (track_height * track_height / (track_height + max_offset)).clamp(36.0, track_height)
        } else {
            track_height
        };
        let thumb_top = ratio * (track_height - thumb_height);
        let dragging = self.pdf_preview_drag.is_some();
        let total_pages = page_count.max(1);

        let mut pages_area = div()
            .id("pdf-preview-scroll")
            .w_full()
            .min_w(px(0.0))
            .h(px(viewer_height))
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .p_4()
            .overflow_y_scroll()
            .scrollbar_width(px(0.0))
            .track_scroll(&self.pdf_preview_scroll)
            .on_scroll(cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
                cx.notify();
            }));
        for (index, path) in preview.page_paths.iter().enumerate() {
            pages_area = pages_area.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        img(path.clone())
                            .w(px(520.0))
                            .border_1()
                            .border_color(rgb(t.border_base))
                            .rounded(px(4.0))
                            .shadow_md(),
                    )
                    .child(
                        div()
                            .font_family(theme::FONT_MONO)
                            .text_xs()
                            .text_color(rgb(t.text_faint))
                            .child(format!("Страница {} из {}", index + 1, page_count)),
                    ),
            );
        }
        let track = div()
            .id("pdf-preview-scrollbar")
            .absolute()
            .top(px(8.0))
            .right(px(2.0))
            .w(px(10.0))
            .h(px(track_height))
            .rounded(px(5.0))
            .bg(rgb(t.bg_layer_02))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.pdf_preview_drag = Some((
                        f32::from(event.position.y),
                        this.pdf_preview_scroll.top_item(),
                    ));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if let Some((start_y, start_item)) = this.pdf_preview_drag {
                    let delta = (f32::from(event.position.y) - start_y) / track_height;
                    let target = (start_item as f32 + delta * total_pages as f32)
                        .round()
                        .clamp(0.0, total_pages.saturating_sub(1) as f32)
                        as usize;
                    this.pdf_preview_scroll.scroll_to_top_of_item(target);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.pdf_preview_drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.pdf_preview_drag = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(1.0))
                    .top(px(thumb_top))
                    .w(px(8.0))
                    .h(px(thumb_height))
                    .rounded(px(4.0))
                    .bg(rgb(if dragging {
                        t.text_accent
                    } else {
                        t.border_strong
                    })),
            );

        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .p_4()
            .border_b_1()
            .border_color(rgb(t.border_base))
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Предпросмотр PDF"),
                    )
                    .child(div().text_xs().text_color(rgb(t.text_muted)).child(format!(
                        "Страниц: {} · {} · перед сохранением можно пролистать документ",
                        page_count, preview.suggested_name
                    ))),
            )
            .child(
                div()
                    .id("pdf-preview-close-icon")
                    .flex_none()
                    .size(px(32.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(RADIUS_ROW))
                    .bg(rgb(t.bg_layer_02))
                    .border_1()
                    .border_color(rgb(t.border_base))
                    .cursor_pointer()
                    .hover(move |style| style.border_color(rgb(t.text_accent)))
                    .child(icon("icons/close.svg", 14.0, t.text_muted))
                    .on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.close_pdf_preview(cx)),
                    ),
            );

        let footer = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_3()
            .p_4()
            .border_t_1()
            .border_color(rgb(t.border_base))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .child(ui_button(
                        "pdf-preview-close",
                        "Закрыть",
                        false,
                        self.busy,
                        cx.listener(|this, _: &ClickEvent, _, cx| this.close_pdf_preview(cx)),
                    ))
                    .child(ui_button(
                        "pdf-preview-save",
                        "Сохранить PDF…",
                        true,
                        self.busy,
                        cx.listener(|this, _: &ClickEvent, _, cx| this.save_pdf_from_preview(cx)),
                    )),
            );

        let panel = div()
            .relative()
            .w_full()
            .max_w(px(980.0))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(RADIUS_PANEL))
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_strong))
            .shadow_lg()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .child(header)
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w(px(0.0))
                    .bg(rgb(t.bg_deep))
                    .child(pages_area)
                    .child(track),
            )
            .child(footer);

        div()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .bg(rgba(0x000000cc))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_pdf_preview(cx)),
            )
            .child(panel)
    }

    fn render_document_viewer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::active();
        let Some(document) = &self.active_document else {
            return div();
        };
        let (line_start, line_end, quote) = self
            .document_viewer
            .as_ref()
            .map(|viewer| {
                (
                    viewer.line_start,
                    viewer.line_end.max(viewer.line_start),
                    viewer.quote.clone(),
                )
            })
            .unwrap_or((1, 1, String::new()));
        let lines: Vec<&str> = document.markdown.lines().collect();
        let total_lines = lines.len().max(1);
        let viewer_height = 540.0f32;
        let track_height = viewer_height - 16.0;
        let max_offset = f32::from(self.document_viewer_scroll.max_offset().y);
        let offset = (-f32::from(self.document_viewer_scroll.offset().y)).max(0.0);
        let ratio = if max_offset > 1.0 {
            (offset / max_offset).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let thumb_height = if max_offset > 1.0 {
            (track_height * track_height / (track_height + max_offset)).clamp(36.0, track_height)
        } else {
            track_height
        };
        let thumb_top = ratio * (track_height - thumb_height);
        let dragging = self.document_viewer_drag.is_some();
        let highlight_bg = theme::blend(t.bg_layer_01, t.text_accent, 0.18);

        let mut scroll_area = div()
            .id("document-viewer-scroll")
            .w_full()
            .min_w(px(0.0))
            .h(px(viewer_height))
            .flex()
            .flex_col()
            .p_4()
            .pr(px(24.0))
            .overflow_y_scroll()
            .scrollbar_width(px(0.0))
            .track_scroll(&self.document_viewer_scroll)
            .on_scroll(cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
                cx.notify();
            }));
        for (index, raw_line) in lines.iter().enumerate() {
            let line_no = index + 1;
            let highlighted = line_no >= line_start && line_no <= line_end;
            let mut row = div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .items_start()
                .gap_3()
                .px_2()
                .py_1()
                .rounded(px(4.0));
            if highlighted {
                row = row.bg(rgb(highlight_bg));
            }
            row = row
                .child(
                    div()
                        .w(px(44.0))
                        .flex_none()
                        .text_right()
                        .font_family(theme::FONT_MONO)
                        .text_xs()
                        .text_color(rgb(if highlighted {
                            t.text_accent
                        } else {
                            t.text_faint
                        }))
                        .child(line_no.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(if highlighted {
                            t.text_base
                        } else {
                            t.text_muted
                        }))
                        .child(if raw_line.trim().is_empty() {
                            " ".to_string()
                        } else {
                            raw_line.to_string()
                        }),
                );
            scroll_area = scroll_area.child(row);
        }

        let track = div()
            .id("document-viewer-scrollbar")
            .absolute()
            .top(px(8.0))
            .right(px(2.0))
            .w(px(10.0))
            .h(px(track_height))
            .rounded(px(5.0))
            .bg(rgb(t.bg_layer_02))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    this.document_viewer_drag = Some((
                        f32::from(event.position.y),
                        this.document_viewer_scroll.top_item(),
                    ));
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if let Some((start_y, start_item)) = this.document_viewer_drag {
                    let delta = (f32::from(event.position.y) - start_y) / track_height;
                    let target = (start_item as f32 + delta * total_lines as f32)
                        .round()
                        .clamp(0.0, total_lines.saturating_sub(1) as f32)
                        as usize;
                    this.document_viewer_scroll.scroll_to_top_of_item(target);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.document_viewer_drag = None;
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.document_viewer_drag = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(1.0))
                    .top(px(thumb_top))
                    .w(px(8.0))
                    .h(px(thumb_height))
                    .rounded(px(4.0))
                    .bg(rgb(if dragging {
                        t.text_accent
                    } else {
                        t.border_strong
                    })),
            );

        let close_button = div()
            .id("document-viewer-close")
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(px(32.0))
            .px_3()
            .rounded(px(RADIUS_ROW))
            .bg(rgb(t.bg_layer_02))
            .border_1()
            .border_color(rgb(t.border_base))
            .text_xs()
            .text_color(rgb(t.text_base))
            .cursor_pointer()
            .hover(move |style| style.border_color(rgb(t.text_accent)))
            .child(icon("icons/close.svg", 14.0, t.text_muted))
            .child("Закрыть")
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_document_viewer(cx)));

        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .p_4()
            .border_b_1()
            .border_color(rgb(t.border_base))
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .whitespace_normal()
                            .child(format!("Документ · {}", document.name)),
                    )
                    .child(div().text_xs().text_color(rgb(t.text_muted)).child(format!(
                        "Строки {}–{} · «{}»",
                        line_start,
                        line_end,
                        crate::document::truncate_chars(&quote, 140)
                    ))),
            )
            .child(close_button);

        let panel = div()
            .relative()
            .w_full()
            .max_w(px(960.0))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(RADIUS_PANEL))
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_strong))
            .shadow_lg()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .child(header)
            .child(
                div()
                    .relative()
                    .w_full()
                    .min_w(px(0.0))
                    .bg(rgb(t.bg_input))
                    .child(scroll_area)
                    .child(track),
            );

        div()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .bg(rgba(0x000000aa))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_document_viewer(cx)),
            )
            .child(panel)
    }

    fn render_chat(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let t = theme::active();
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);
        let width = self.chat_width.min((viewport_width - 24.0).max(380.0));
        let height = self.chat_height.min((viewport_height - 40.0).max(360.0));
        let left = self
            .chat_left
            .min((viewport_width - width - 12.0).max(12.0));
        let top = self
            .chat_top
            .min((viewport_height - height - 12.0).max(12.0));
        let document_name = self
            .active_document
            .as_ref()
            .map(|document| document.name.clone())
            .unwrap_or_default();
        let analysis_ready = self.analysis.as_ref().is_some_and(|report| {
            self.active_document
                .as_ref()
                .is_some_and(|document| report.document_id == document.id)
        });
        let close_button = div()
            .id("chat-close")
            .flex_none()
            .size(px(32.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(RADIUS_ROW))
            .bg(rgb(t.bg_layer_02))
            .border_1()
            .border_color(rgb(t.border_base))
            .cursor_pointer()
            .hover(move |style| style.border_color(rgb(t.text_accent)))
            .child(icon("icons/close.svg", 14.0, t.text_muted))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_chat(cx)));

        let drag_area = div()
            .id("chat-drag-handle")
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_1()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.chat_drag = Some(ChatDrag::Move {
                        start_x: f32::from(event.position.x),
                        start_y: f32::from(event.position.y),
                        start_left: this.chat_left,
                        start_top: this.chat_top,
                    });
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if matches!(this.chat_drag, Some(ChatDrag::Move { .. })) {
                    this.update_chat_drag(event, window);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_chat_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_chat_drag(cx)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon("icons/drag.svg", 16.0, t.text_muted))
                    .child(icon("icons/chat.svg", 18.0, t.text_accent))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Чат по ТЗ"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded(px(4.0))
                            .bg(rgb(if analysis_ready {
                                t.bg_layer_03
                            } else {
                                t.bg_layer_02
                            }))
                            .text_xs()
                            .text_color(rgb(if analysis_ready {
                                t.text_accent
                            } else {
                                t.text_muted
                            }))
                            .child(if analysis_ready {
                                "анализ учтён"
                            } else {
                                "без анализа"
                            }),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(t.text_muted))
                    .truncate()
                    .child(document_name),
            );

        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .p_4()
            .border_b_1()
            .border_color(rgb(t.border_base))
            .child(drag_area)
            .child(close_button);

        let hints = [
            "Какие требования к безопасности?",
            "Какой срок реализации первого этапа?",
            "Что входит в новый объём модернизации?",
            "Почему получилась такая оценка часов и рисков?",
        ];
        let mut message_list = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap_3()
            .p_4();
        if self.chat_messages.is_empty() && self.chat_streaming.is_none() {
            let mut hint_list = div().w_full().flex().flex_col().gap_2();
            for (index, hint) in hints.iter().enumerate() {
                let hint = *hint;
                let hover_bg = t.bg_layer_02;
                hint_list = hint_list.child(
                    div()
                        .id(format!("chat-hint-{index}"))
                        .w_full()
                        .min_w(px(0.0))
                        .flex()
                        .items_center()
                        .gap_2()
                        .p_3()
                        .rounded(px(RADIUS_ROW))
                        .bg(rgb(t.bg_input))
                        .border_1()
                        .border_color(rgb(t.border_base))
                        .cursor_pointer()
                        .hover(move |style| style.bg(rgb(hover_bg)))
                        .child(div().text_color(rgb(t.text_accent)).child("→"))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .whitespace_normal()
                                .text_sm()
                                .text_color(rgb(t.text_muted))
                                .child(hint),
                        )
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.question_input = hint.to_string();
                            this.focus_field(FieldId::Question, window, cx);
                        })),
                );
            }
            message_list = message_list.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded(px(RADIUS_PANEL))
                    .border_1()
                    .border_dashed()
                    .border_color(rgb(t.border_strong))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Спросите по ТЗ или готовому анализу"),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .whitespace_normal()
                            .text_xs()
                            .text_color(rgb(t.text_muted))
                            .child("Чат видит текст документа, выполненный анализ и историю этого диалога."),
                    )
                    .child(hint_list),
            );
        } else {
            for message in &self.chat_messages {
                match message.role {
                    ChatRole::User => {
                        message_list = message_list.child(
                            div().w_full().flex().justify_end().child(
                                div()
                                    .max_w(px((width - 120.0).max(220.0)))
                                    .whitespace_normal()
                                    .text_sm()
                                    .text_color(rgb(t.on_accent))
                                    .bg(rgb(t.accent))
                                    .rounded(px(RADIUS_PANEL))
                                    .px_4()
                                    .py_3()
                                    .child(message.text.clone()),
                            ),
                        );
                    }
                    ChatRole::Assistant => {
                        let mut block = div()
                            .w_full()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .w_full()
                                    .min_w(px(0.0))
                                    .whitespace_normal()
                                    .text_sm()
                                    .text_color(rgb(t.text_base))
                                    .bg(rgb(t.bg_layer_02))
                                    .border_1()
                                    .border_color(rgb(t.border_base))
                                    .rounded(px(RADIUS_PANEL))
                                    .px_4()
                                    .py_3()
                                    .child(message.text.clone()),
                            );
                        for citation in message.citations.iter().take(4) {
                            block = block.child(citation_row(cx, citation));
                        }
                        message_list = message_list.child(block);
                    }
                }
            }
            if let Some(stream) = &self.chat_streaming {
                let mut content = div().flex().flex_col().gap_2().child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(spinner("chat-spinner".to_string(), 14.0, t.text_accent))
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(t.text_accent))
                                .child(stream.status.clone()),
                        ),
                );
                if !stream.answer.is_empty() {
                    content = content.child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .whitespace_normal()
                            .text_sm()
                            .text_color(rgb(t.text_base))
                            .child(format!("{}▌", stream.answer)),
                    );
                }
                message_list = message_list.child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .bg(rgb(t.bg_layer_02))
                        .border_1()
                        .border_color(rgb(t.border_base))
                        .rounded(px(RADIUS_PANEL))
                        .px_4()
                        .py_3()
                        .child(content),
                );
            }
        }

        let scroll_area = div()
            .id("chat-messages")
            .w_full()
            .min_w(px(0.0))
            .flex_1()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .scrollbar_width(px(6.0))
            .occlude()
            .on_scroll(cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
            }))
            .track_scroll(&self.chat_scroll)
            .child(message_list);

        let send_button = ui_button(
            "chat-send",
            "Отправить",
            true,
            self.chat_streaming.is_some(),
            cx.listener(|this, _: &ClickEvent, _, cx| this.send_chat(cx)),
        );
        let composer = div()
            .flex_none()
            .w_full()
            .min_w(px(0.0))
            .p_4()
            .border_t_1()
            .border_color(rgb(t.border_base))
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap_2()
                    .child(ui_field(
                        cx,
                        FieldId::Question,
                        "Вопрос",
                        &self.question_input,
                        "Например: какие сроки и риски по модернизации?",
                        self.focused_field == Some(FieldId::Question),
                        None,
                    ))
                    .child(div().flex_none().child(send_button)),
            );

        let resizing = matches!(self.chat_drag, Some(ChatDrag::Resize { .. }));
        let resize_handle = div()
            .id("chat-resize-handle")
            .absolute()
            .right(px(0.0))
            .bottom(px(0.0))
            .size(px(28.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .occlude()
            .child(icon(
                "icons/resize.svg",
                14.0,
                if resizing {
                    t.text_accent
                } else {
                    t.text_faint
                },
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.chat_drag = Some(ChatDrag::Resize {
                        start_x: f32::from(event.position.x),
                        start_y: f32::from(event.position.y),
                        start_width: this.chat_width,
                        start_height: this.chat_height,
                    });
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if matches!(this.chat_drag, Some(ChatDrag::Resize { .. })) {
                    this.update_chat_drag(event, window);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_chat_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_chat_drag(cx)),
            );

        let panel = div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .h(px(height))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(RADIUS_PANEL))
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_strong))
            .shadow_lg()
            .occlude()
            .on_scroll(cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .child(header)
            .child(scroll_area)
            .child(composer)
            .child(resize_handle);

        div()
            .relative()
            .absolute()
            .top(px(0.0))
            .left(px(0.0))
            .size_full()
            .occlude()
            .bg(rgba(0x00000055))
            .on_scroll(cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_chat(cx)),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if this.chat_drag.is_some() {
                    this.update_chat_drag(event, window);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_chat_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_chat_drag(cx)),
            )
            .child(panel)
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
                            .child("Тема применяется сразу"),
                    ),
            )
            .child(cards)
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = page_column("Настройки", "Подключение и параметры анализа");
        let mut providers = div().flex().flex_wrap().gap_3();
        for provider in [
            LlmProvider::OpenAi,
            LlmProvider::OpenCode,
            LlmProvider::ChatGpt,
        ] {
            let selected = self.settings.provider == provider;
            providers = providers.child(ui_button(
                provider.key(),
                provider.connection_title(),
                selected,
                self.busy,
                cx.listener(move |this, _: &ClickEvent, _, cx| this.select_provider(provider, cx)),
            ));
        }
        let mut body = provider_form(
            cx,
            &self.settings,
            self.focused_field,
            &self.cli_probe,
            self.model_menu_open,
        );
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
    }
}

impl Render for TseckApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        theme::set_active(self.theme);
        if !self.llm_ready {
            return self.render_onboarding(cx).into_any_element();
        }
        let root = div()
            .relative()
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
            .on_action(cx.listener(|this, _: &ShowTeam, _, cx| {
                this.tab = Tab::Team;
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
            .child(self.render_footer());
        let mut root = root;
        if self.chat_open && self.tab == Tab::Dashboard {
            root = root.child(self.render_chat(window, cx));
        }
        if self.document_viewer.is_some() {
            root = root.child(self.render_document_viewer(cx));
        }
        if self.pdf_preview.is_some() {
            root = root.child(self.render_pdf_preview(cx));
        }
        root.into_any_element()
    }
}

impl Focusable for TseckApp {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Drop for TseckApp {
    fn drop(&mut self) {
        if let Some(preview) = self.pdf_preview.take() {
            let _ = std::fs::remove_dir_all(&preview.temp_dir);
        }
    }
}

fn default_direction(report: &AnalysisReport) -> Option<Direction> {
    report
        .directions
        .iter()
        .filter(|item| item.hours > 0.0)
        .max_by(|a, b| {
            a.hours
                .partial_cmp(&b.hours)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|item| item.direction)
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
        app.reset_scope_selection();
        app.chat_messages.clear();
        app.chat_streaming = None;
        app.question_input.clear();
        app.dashboard_picker_open = false;
        app.document_expanded = false;
        app.document_scroll = ScrollHandle::new();
        app.document_scroll_drag = None;
        app.analysis = app
            .store
            .latest_analysis_for_document(document.id)
            .unwrap_or(None);
        if let Some(report) = app.analysis.as_mut() {
            analysis::refresh_report_metrics(report, &document, &app.members);
        }
        app.selected_direction = app.analysis.as_ref().and_then(default_direction);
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
    app.selected_direction = default_direction(&report);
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
    cli_probe: &CliProbeState,
    model_menu_open: bool,
) -> gpui::Div {
    let mut body = div().flex().flex_col().gap_4().w_full().min_w(px(0.0));
    match settings.provider {
        LlmProvider::OpenAi => {
            body = body
                .child(ui_field(
                    cx,
                    FieldId::OpenAiUrl,
                    "Адрес сервиса",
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
                            "Ключ доступа (необязательно)",
                            &settings.openai_api_key,
                            "sk-…",
                            focused == Some(FieldId::OpenAiKey),
                            Some("Если поле пустое, ключ берётся из системных настроек."),
                        )),
                );
        }
        LlmProvider::OpenCode => {
            body = body
                .child(cli_probe_card(cx, LlmProvider::OpenCode, cli_probe))
                .child(cli_model_picker(
                    cx,
                    LlmProvider::OpenCode,
                    &settings.opencode_model,
                    cli_probe,
                    model_menu_open,
                ))
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(theme::active().text_muted))
                        .child("Установите OpenCode и авторизуйтесь в нём, затем выберите модель из списка выше. TSeck использует ваше подключение."),
                );
        }
        LlmProvider::ChatGpt => {
            body = body
                .child(cli_probe_card(cx, LlmProvider::ChatGpt, cli_probe))
                .child(cli_model_picker(
                    cx,
                    LlmProvider::ChatGpt,
                    &settings.chatgpt_model,
                    cli_probe,
                    model_menu_open,
                ))
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(theme::active().text_muted))
                        .child("Установите Codex и войдите в ChatGPT, затем выберите модель из списка выше или оставьте модель по умолчанию."),
                );
        }
    }
    body
}

fn cli_probe_card(
    cx: &mut Context<TseckApp>,
    provider: LlmProvider,
    state: &CliProbeState,
) -> gpui::Div {
    let t = theme::active();
    let mut card = div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_2()
        .p_3()
        .rounded(px(RADIUS_ROW))
        .bg(rgb(t.bg_layer_02))
        .border_1()
        .border_color(rgb(t.border_base));
    let mut head = div().flex().items_center().justify_between().gap_2();
    if state.loading {
        head = head.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().size(px(8.0)).rounded(px(4.0)).bg(rgb(t.warning_fg)))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_base))
                        .child("Проверяю подключение…"),
                ),
        );
    } else if let Some(probe) = &state.probe {
        let color = if probe.available {
            t.success_fg
        } else {
            t.danger_fg
        };
        let label = if probe.available {
            "Подключение доступно".to_string()
        } else {
            "Подключение недоступно".to_string()
        };
        head = head.child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap_2()
                .child(div().size(px(8.0)).rounded(px(4.0)).bg(rgb(color)))
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(color))
                        .child(label),
                ),
        );
    } else {
        head = head.child(
            div()
                .text_xs()
                .text_color(rgb(t.text_muted))
                .child("Подключение ещё не проверено"),
        );
    }
    let retry = ui_button(
        format!("probe-{}", provider.key()),
        "Проверить",
        false,
        state.loading,
        cx.listener(move |this, _: &ClickEvent, _, cx| this.start_cli_probe(provider, cx)),
    );
    card = card.child(head.child(div().flex_none().child(retry)));
    if let Some(probe) = &state.probe {
        if probe.available {
            if let Some(error) = &probe.models_error {
                card = card.child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(t.warning_fg))
                        .child(format!("Не удалось получить список моделей: {}", error)),
                );
            } else {
                card = card.child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_muted))
                        .child(format!("Найдено моделей: {}", probe.models.len())),
                );
            }
        } else if let Some(error) = &probe.error {
            card = card.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .whitespace_normal()
                    .text_xs()
                    .text_color(rgb(t.danger_fg))
                    .child(error.clone()),
            );
        }
    }
    card
}

fn cli_model_picker(
    cx: &mut Context<TseckApp>,
    provider: LlmProvider,
    current: &str,
    cli_probe: &CliProbeState,
    open: bool,
) -> gpui::Div {
    let t = theme::active();
    let label = if current.trim().is_empty() {
        "По умолчанию".to_string()
    } else {
        current.to_string()
    };
    let muted = current.trim().is_empty();
    let mut wrap = div().flex().flex_col().gap_1().w_full().min_w(px(0.0));
    wrap = wrap.child(
        div()
            .text_xs()
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(t.text_faint))
            .whitespace_normal()
            .child("Модель"),
    );
    let mut picker_box = div().relative().w_full().min_w(px(0.0)).flex().flex_col();
    picker_box = picker_box.child(
        div()
            .id(format!("cli-model-{}", provider.key()))
            .w_full()
            .min_h(px(38.0))
            .px_4()
            .py_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .bg(rgb(t.bg_layer_02))
            .border_1()
            .border_color(rgb(if open { t.text_accent } else { t.border_base }))
            .rounded(px(RADIUS_ROW))
            .cursor_pointer()
            .hover(move |style| style.border_color(rgb(t.text_accent)))
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.model_menu_open = !this.model_menu_open;
                cx.notify();
            }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_sm()
                    .text_color(rgb(if muted { t.text_muted } else { t.text_base }))
                    .child(label),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(
                        if open {
                            "icons/chevron-up.svg"
                        } else {
                            "icons/chevron-down.svg"
                        },
                        18.0,
                        t.text_accent,
                    )),
            ),
    );
    if open {
        let mut options = div()
            .id(format!("cli-model-list-{}", provider.key()))
            .w_full()
            .min_w(px(0.0))
            .max_h(px(240.0))
            .overflow_y_scroll()
            .scrollbar_width(px(6.0))
            .on_scroll(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .occlude()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .bg(rgb(t.bg_layer_01))
            .border_1()
            .border_color(rgb(t.border_strong))
            .rounded(px(RADIUS_ROW))
            .shadow_lg();
        options = options.child(model_option(
            cx,
            provider,
            String::new(),
            "По умолчанию".to_string(),
            current.trim().is_empty(),
        ));
        if cli_probe.loading {
            options = options.child(
                div()
                    .p_2()
                    .text_xs()
                    .text_color(rgb(t.text_muted))
                    .child("Загружаю список моделей…"),
            );
        } else {
            let models = cli_probe
                .probe
                .as_ref()
                .map(|probe| probe.models.clone())
                .unwrap_or_default();
            if models.is_empty() {
                options = options.child(
                    div()
                        .p_2()
                        .text_xs()
                        .text_color(rgb(t.text_muted))
                        .child("Список моделей не получен"),
                );
            }
            for model in models {
                let selected = current == model;
                options = options.child(model_option(cx, provider, model.clone(), model, selected));
            }
        }
        picker_box = picker_box.child(
            deferred(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(relative(1.0))
                    .w_full()
                    .pt_1()
                    .child(options.w_full()),
            )
            .with_priority(2),
        );
    }
    wrap = wrap.child(picker_box);
    wrap
}

fn model_option(
    cx: &mut Context<TseckApp>,
    provider: LlmProvider,
    value: String,
    label: String,
    selected: bool,
) -> impl IntoElement {
    let t = theme::active();
    let bg = if selected {
        t.bg_layer_02
    } else {
        t.bg_layer_01
    };
    let hover_bg = t.bg_layer_02;
    let option_id = if value.is_empty() {
        format!("model-opt-{}-default", provider.key())
    } else {
        format!(
            "model-opt-{}-{}",
            provider.key(),
            value
                .chars()
                .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
                .collect::<String>()
        )
    };
    div()
        .id(option_id)
        .w_full()
        .min_w(px(0.0))
        .px_3()
        .py_2()
        .rounded(px(RADIUS_ROW))
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .cursor_pointer()
        .bg(rgb(bg))
        .hover(move |style| style.bg(rgb(hover_bg)))
        .child(
            div()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(if selected { t.text_accent } else { t.text_base }))
                .child(label),
        )
        .when(selected, |this| {
            this.child(icon("icons/check.svg", 14.0, t.text_accent))
        })
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            match provider {
                LlmProvider::OpenCode => this.settings.opencode_model = value.clone(),
                LlmProvider::ChatGpt => this.settings.chatgpt_model = value.clone(),
                LlmProvider::OpenAi => {}
            }
            this.model_menu_open = false;
            cx.notify();
        }))
}

fn format_count(value: u64) -> String {
    let digits: Vec<char> = value.to_string().chars().collect();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.iter().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(*ch);
    }
    out
}

fn usage_stat_block(t: &theme::Theme, label: &str, value: String) -> gpui::Div {
    div()
        .flex_1()
        .min_w(px(150.0))
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded(px(RADIUS_ROW))
        .bg(rgb(t.bg_layer_02))
        .border_1()
        .border_color(rgb(t.border_base))
        .child(
            div()
                .text_xs()
                .text_color(rgb(t.text_muted))
                .child(label.to_string()),
        )
        .child(
            div()
                .font_family(theme::FONT_MONO)
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(t.text_base))
                .child(value),
        )
}

fn usage_token_details(stats: &UsageStats, t: &theme::Theme) -> gpui::Div {
    div()
        .w_full()
        .min_w(px(0.0))
        .whitespace_normal()
        .text_xs()
        .text_color(rgb(t.text_muted))
        .child(format!(
            "Вход: {} · Выход: {} · Рассуждения: {} · Кэш чтение: {} · Кэш запись: {}",
            format_count(stats.input_tokens),
            format_count(stats.output_tokens),
            format_count(stats.reasoning_tokens),
            format_count(stats.cache_read_tokens),
            format_count(stats.cache_write_tokens),
        ))
}

fn usage_card(usage: &AnalysisUsage, t: &theme::Theme) -> gpui::Div {
    let total = &usage.total;
    let available = total.available;
    let mut card = div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_3()
        .p_5()
        .bg(rgb(t.bg_layer_01))
        .border_1()
        .border_color(rgb(t.border_base))
        .rounded(px(RADIUS_PANEL))
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child("Статистика запросов"),
        )
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_wrap()
                .gap_3()
                .child(usage_stat_block(t, "Запросов", total.requests.to_string()))
                .child(usage_stat_block(
                    t,
                    "Токенов",
                    if available {
                        format_count(total.total_tokens())
                    } else {
                        "нет данных".to_string()
                    },
                )),
        );
    if available {
        card = card.child(usage_token_details(total, t));
        if !usage.stages.is_empty() {
            let mut stages = div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(t.text_muted))
                        .child("По этапам"),
                );
            for stage in &usage.stages {
                let stats = &stage.stats;
                let tokens = if stats.available {
                    format_count(stats.total_tokens())
                } else {
                    "—".to_string()
                };
                stages = stages.child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(px(RADIUS_ROW))
                        .bg(rgb(t.bg_layer_02))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(140.0))
                                .text_xs()
                                .text_color(rgb(t.text_base))
                                .child(stage.title.clone()),
                        )
                        .child(
                            div()
                                .font_family(theme::FONT_MONO)
                                .text_xs()
                                .text_color(rgb(t.text_faint))
                                .child(format!("{} запр. · {} ток.", stats.requests, tokens)),
                        ),
                );
            }
            card = card.child(stages);
        }
    } else {
        card = card.child(
            div()
                .w_full()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(t.text_muted))
                .child("Детальные токены недоступны для этого способа подключения."),
        );
    }
    card
}

fn spinner(id: String, size_px: f32, color: u32) -> impl IntoElement {
    svg()
        .path(SharedString::from("icons/spinner.svg"))
        .size(px(size_px))
        .text_color(rgb(color))
        .with_animation(
            id,
            Animation::new(Duration::from_millis(900)).repeat_synced(),
            |svg, delta| svg.with_transformation(Transformation::rotate(percentage(delta))),
        )
}

fn analysis_progress_card(progress: &AnalysisProgress, t: &theme::Theme) -> gpui::Div {
    let total = progress.total.max(1);
    let current = progress.current.min(total);
    let fraction = if progress.total == 0 {
        0.12
    } else {
        (current as f32 / total as f32).clamp(0.0, 1.0)
    };
    let count_label = if progress.total == 0 {
        "Подготовка…".to_string()
    } else {
        format!("Этап {current} из {total}")
    };
    let mut card = div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_4()
        .p_5()
        .bg(rgb(t.bg_layer_01))
        .border_1()
        .border_color(rgb(t.border_strong))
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
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(spinner(
                            "analysis-main-spinner".to_string(),
                            22.0,
                            t.text_accent,
                        ))
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Идёт анализ"),
                        ),
                )
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_xs()
                        .text_color(rgb(t.text_accent))
                        .child(count_label),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(t.text_base))
                        .child(progress.title.clone()),
                )
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .text_color(rgb(t.text_muted))
                        .child(progress.detail.clone()),
                ),
        )
        .child(
            div()
                .w_full()
                .h(px(8.0))
                .rounded(px(4.0))
                .bg(rgb(t.bg_layer_03))
                .child(
                    div()
                        .h(px(8.0))
                        .rounded(px(4.0))
                        .bg(rgb(t.text_accent))
                        .with_animation(
                            "analysis-progress-bar",
                            Animation::new(Duration::from_millis(420))
                                .with_easing(ease_out_quint()),
                            move |el, delta| el.w(relative(fraction * delta)),
                        ),
                ),
        );
    if !progress.steps.is_empty() {
        let mut steps = div().w_full().min_w(px(0.0)).flex().flex_col().gap_2();
        for (index, step) in progress.steps.iter().enumerate() {
            let number = index + 1;
            let is_done = number < progress.current;
            let is_current = number == progress.current;
            let color = if is_done {
                t.success_fg
            } else if is_current {
                t.text_accent
            } else {
                t.text_faint
            };
            let marker: gpui::AnyElement = if is_done {
                icon("icons/check.svg", 14.0, t.success_fg).into_any_element()
            } else if is_current {
                spinner(
                    format!("analysis-step-{doc_id}", doc_id = number),
                    14.0,
                    t.text_accent,
                )
                .into_any_element()
            } else {
                div()
                    .size(px(8.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(rgb(t.text_faint))
                    .into_any_element()
            };
            let mut row = div()
                .flex()
                .items_center()
                .gap_3()
                .p_3()
                .rounded(px(RADIUS_ROW))
                .bg(rgb(if is_current {
                    t.bg_layer_02
                } else {
                    t.bg_layer_01
                }))
                .border_1()
                .border_color(rgb(if is_current { t.accent } else { t.border_base }))
                .child(
                    div()
                        .flex_none()
                        .size(px(20.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(marker),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .whitespace_normal()
                        .text_xs()
                        .font_weight(if is_current {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(rgb(color))
                        .child(step.clone()),
                );
            if is_done {
                row = row.child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.success_fg))
                        .child("готово"),
                );
            } else if is_current {
                row = row.child(
                    div()
                        .text_xs()
                        .text_color(rgb(t.text_muted))
                        .child("сейчас"),
                );
            }
            steps = steps.child(row);
        }
        card = card.child(steps);
    }
    card
}

fn fade_up(id: impl Into<gpui::ElementId>, element: gpui::Div) -> impl IntoElement {
    element.with_animation(
        id,
        Animation::new(Duration::from_millis(320)).with_easing(ease_out_quint()),
        |element, delta| {
            element
                .opacity(delta)
                .relative()
                .top(px((1.0 - delta) * 10.0))
        },
    )
}

fn metric_card(t: &theme::Theme, label: &'static str) -> gpui::Div {
    div()
        .flex_1()
        .min_w(px(190.0))
        .flex()
        .flex_col()
        .gap_2()
        .p_4()
        .bg(rgb(t.bg_layer_01))
        .border_1()
        .border_color(rgb(t.border_base))
        .rounded(px(RADIUS_PANEL))
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(t.text_faint))
                .child(label),
        )
}

fn progress_row(
    id: String,
    label: &'static str,
    fraction: f32,
    color: u32,
    t: &theme::Theme,
) -> impl IntoElement {
    let fraction = fraction.clamp(0.0, 1.0);
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().text_xs().text_color(rgb(t.text_faint)).child(label))
                .child(
                    div()
                        .font_family(theme::FONT_MONO)
                        .text_xs()
                        .text_color(rgb(t.text_muted))
                        .child(format!("{:.0}%", fraction * 100.0)),
                ),
        )
        .child(
            div()
                .w_full()
                .h(px(8.0))
                .rounded(px(4.0))
                .bg(rgb(t.bg_layer_03))
                .child(
                    div()
                        .h(px(8.0))
                        .rounded(px(4.0))
                        .bg(rgb(color))
                        .with_animation(
                            id,
                            Animation::new(Duration::from_millis(650))
                                .with_easing(ease_out_quint()),
                            move |el, delta| el.w(relative(fraction * delta)),
                        ),
                ),
        )
}

fn severity_chip(
    label: &'static str,
    count: usize,
    color: u32,
    t: &theme::Theme,
) -> impl IntoElement {
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .justify_between()
        .gap_1()
        .px_2()
        .py_1()
        .rounded(px(4.0))
        .bg(rgb(t.bg_layer_02))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w(px(0.0))
                .child(
                    div()
                        .flex_none()
                        .size(px(6.0))
                        .rounded(px(3.0))
                        .bg(rgb(color)),
                )
                .child(div().text_xs().text_color(rgb(t.text_muted)).child(label)),
        )
        .child(
            div()
                .flex_none()
                .font_family(theme::FONT_MONO)
                .text_xs()
                .text_color(rgb(t.text_base))
                .child(count.to_string()),
        )
}

fn ring_gauge(
    id: String,
    fraction: f32,
    color: u32,
    track: u32,
    size_px: f32,
    center: String,
) -> impl IntoElement {
    let fraction = fraction.clamp(0.0, 1.0);
    let radius = 42.0f32;
    let circumference = 2.0 * std::f32::consts::PI * radius;
    let dash = circumference * fraction;
    let track_svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><circle cx=\"50\" cy=\"50\" r=\"{radius}\" fill=\"none\" stroke=\"#000\" stroke-width=\"9\"/></svg>"
    );
    let progress_svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\"><circle cx=\"50\" cy=\"50\" r=\"{radius}\" fill=\"none\" stroke=\"#000\" stroke-width=\"9\" stroke-linecap=\"round\" stroke-dasharray=\"{dash:.2} {circumference:.2}\" transform=\"rotate(-90 50 50)\"/></svg>"
    );
    div()
        .relative()
        .flex_none()
        .size(px(size_px))
        .flex()
        .items_center()
        .justify_center()
        .child(
            svg()
                .data(track_svg.as_bytes())
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .size(px(size_px))
                .text_color(rgb(track)),
        )
        .child(
            svg()
                .data(progress_svg.as_bytes())
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .size(px(size_px))
                .text_color(rgb(color))
                .with_animation(
                    format!("ring-{id}"),
                    Animation::new(Duration::from_millis(650)).with_easing(ease_out_quint()),
                    |el, delta| el.opacity(0.25 + 0.75 * delta),
                ),
        )
        .child(
            div()
                .font_family(theme::FONT_MONO)
                .text_lg()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(color))
                .child(center),
        )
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

fn risk_card(risk: &RiskItem, cx: &mut Context<TseckApp>) -> impl IntoElement {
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
                        .flex_1()
                        .min_w(px(0.0))
                        .whitespace_normal()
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
                        .child(format!("{} риск", risk.severity.title())),
                ),
        )
        .child(
            div()
                .w_full()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(theme::active().text_muted))
                .child(risk.detail.clone()),
        );
    for citation in risk.citations.iter().take(3) {
        card = card.child(citation_row(cx, citation));
    }
    card
}

fn mismatch_card(mismatch: &MismatchItem, cx: &mut Context<TseckApp>) -> impl IntoElement {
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
                        .flex_1()
                        .min_w(px(0.0))
                        .whitespace_normal()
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
                .w_full()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(theme::active().text_muted))
                .child(mismatch.detail.clone()),
        );
    if !mismatch.missing_skills.is_empty() {
        card = card.child(
            div()
                .w_full()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(theme::active().text_base))
                .child(format!(
                    "Не указано в профиле: {}",
                    mismatch.missing_skills.join(", ")
                )),
        );
    }
    for citation in mismatch.citations.iter().take(2) {
        card = card.child(citation_row(cx, citation));
    }
    card
}

fn citation_row(cx: &mut Context<TseckApp>, citation: &Citation) -> impl IntoElement {
    let t = theme::active();
    div()
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_wrap()
        .items_start()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w(px(140.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(t.text_faint))
                .child(format!("«{}»", citation.quote)),
        )
        .child(citation_button(cx, citation))
}

fn citation_button(cx: &mut Context<TseckApp>, citation: &Citation) -> impl IntoElement {
    let t = theme::active();
    let citation_for_click = citation.clone();
    div()
        .id(format!(
            "citation-open-{}-{}",
            citation.block_id, citation.line_start
        ))
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded(px(RADIUS_ROW))
        .bg(rgb(t.bg_layer_02))
        .border_1()
        .border_color(rgb(t.border_base))
        .text_xs()
        .text_color(rgb(t.text_accent))
        .cursor_pointer()
        .hover(move |style| {
            style
                .bg(rgb(t.bg_layer_03))
                .border_color(rgb(t.text_accent))
        })
        .child(icon("icons/open-window.svg", 13.0, t.text_accent))
        .child(citation.anchor_label())
        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
            this.open_document_viewer(&citation_for_click, cx);
        }))
}

fn document_date_label(iso: &str) -> String {
    let date = iso.get(..10).unwrap_or(iso);
    let mut parts = date.split('-');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(year), Some(month), Some(day)) => format!("{day}.{month}.{year}"),
        _ => date.to_string(),
    }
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
    let t = theme::active();
    let is_placeholder = value.is_empty();
    let mut content = div()
        .flex()
        .items_center()
        .gap_1()
        .w_full()
        .min_w(px(0.0))
        .overflow_hidden();
    if focused {
        let caret = div()
            .flex_none()
            .w(px(2.0))
            .h(px(17.0))
            .rounded(px(1.0))
            .bg(rgb(t.text_accent))
            .with_animation(
                format!("caret-{}", field.key()),
                Animation::new(Duration::from_millis(1060))
                    .repeat_synced()
                    .with_easing(ease_out_quint()),
                |el, delta| el.opacity(if delta < 0.5 { 1.0 } else { 0.1 }),
            );
        if is_placeholder {
            content = content.child(caret).child(
                div()
                    .min_w(px(0.0))
                    .whitespace_nowrap()
                    .text_sm()
                    .text_color(rgb(t.text_muted))
                    .child(placeholder.to_string()),
            );
        } else {
            content = content
                .child(
                    div()
                        .min_w(px(0.0))
                        .whitespace_nowrap()
                        .text_sm()
                        .text_color(rgb(t.text_base))
                        .child(value.to_string()),
                )
                .child(caret);
        }
    } else if is_placeholder {
        content = content.child(
            div()
                .min_w(px(0.0))
                .whitespace_nowrap()
                .text_sm()
                .text_color(rgb(t.text_faint))
                .child(placeholder.to_string()),
        );
    } else {
        content = content.child(
            div()
                .min_w(px(0.0))
                .whitespace_nowrap()
                .text_sm()
                .text_color(rgb(t.text_base))
                .child(value.to_string()),
        );
    }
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
                .text_color(rgb(t.text_faint))
                .whitespace_normal()
                .child(label),
        )
        .child(
            div()
                .id(field.key())
                .w_full()
                .min_h(px(38.0))
                .px_4()
                .py_2()
                .flex()
                .items_center()
                .bg(rgb(if focused { t.bg_layer_02 } else { t.bg_input }))
                .border_1()
                .border_color(rgb(if focused {
                    t.text_accent
                } else {
                    t.border_base
                }))
                .rounded(px(RADIUS_ROW))
                .cursor_text()
                .child(content)
                .on_click(listener),
        );
    if let Some(hint) = hint {
        wrapper = wrapper.child(
            div()
                .w_full()
                .min_w(px(0.0))
                .whitespace_normal()
                .text_xs()
                .text_color(rgb(t.text_faint))
                .child(hint),
        );
    }
    wrapper
}

fn toolbar_icon_button(
    id: impl Into<String>,
    icon_path: &'static str,
    label: &'static str,
    disabled: bool,
    handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let t = theme::active();
    let mut button = div()
        .id(id.into())
        .flex()
        .items_center()
        .gap_2()
        .h(px(36.0))
        .px_3()
        .rounded(px(RADIUS_ROW))
        .bg(rgb(t.bg_layer_02))
        .border_1()
        .border_color(rgb(t.border_base))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(t.text_base))
        .child(icon(icon_path, 18.0, t.text_accent));
    if disabled {
        button = button.opacity(0.45);
    } else {
        button = button
            .cursor_pointer()
            .hover(move |style| {
                style
                    .bg(rgb(t.bg_layer_03))
                    .border_color(rgb(t.text_accent))
            })
            .on_click(handler);
    }
    button.child(label)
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
            MenuItem::action("Команда", ShowTeam),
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
        KeyBinding::new("cmd-3", ShowTeam, None),
        KeyBinding::new("cmd-4", ShowSettings, None),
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
