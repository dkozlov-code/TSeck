use gpui::{
    App, AppContext, Bounds, Context, InteractiveElement, IntoElement, ParentElement, QuitMode,
    Render, Styled, TaskExt, TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, rgb,
    size,
};
use gpui_platform::application;

use crate::VERSION;

// "Paper notebook" palette: paper surfaces, ink text, hairlines, one accent.
// Colour is reserved for state and risk signals, not decoration.
const PAPER: u32 = 0xf4f0e8;
const SURFACE: u32 = 0xfbf9f4;
const INK: u32 = 0x1f1d1a;
const MUTED: u32 = 0x6b655b;
const LINE: u32 = 0xd8d1c4;
const ACCENT: u32 = 0x2f5d50;

struct TSeckApp;

impl Render for TSeckApp {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(PAPER))
            .text_color(rgb(INK))
            .child(header())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .gap_5()
                    .px_8()
                    .py_6()
                    .child(drop_zone())
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .child(stat_card(
                                "Профиль команды",
                                "не заполнен",
                                "Должности, стек и опыт — в SQLite",
                            ))
                            .child(stat_card(
                                "Документы",
                                "0",
                                "PDF, DOCX и сканы через Docling",
                            ))
                            .child(stat_card(
                                "Вероятность выполнения",
                                "—",
                                "Появится после анализа требований",
                            )),
                    )
                    .child(roadmap()),
            )
    }
}

fn header() -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .px_8()
        .py_4()
        .border_b_1()
        .border_color(rgb(LINE))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(div().text_2xl().child("TSeck"))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child("аудитор технического задания"),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(MUTED))
                .child(format!("v{VERSION} · локальный режим")),
        )
}

fn drop_zone() -> impl IntoElement {
    div()
        .id("dropzone")
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_2()
        .w_full()
        .h(px(176.0))
        .bg(rgb(SURFACE))
        .border_1()
        .border_dashed()
        .border_color(rgb(LINE))
        .rounded_lg()
        .child(
            div()
                .text_lg()
                .text_color(rgb(ACCENT))
                .child("Перетащите ТЗ сюда"),
        )
        .child(
            div()
                .text_sm()
                .text_color(rgb(MUTED))
                .child("PDF · DOCX · сканы — файл остаётся на этом устройстве"),
        )
        .child(
            div()
                .text_xs()
                .text_color(rgb(MUTED))
                .child("Загрузка и разбор документа подключаются на этапе 1"),
        )
}

fn stat_card(label: &'static str, value: &'static str, hint: &'static str) -> impl IntoElement {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .gap_1()
        .p_5()
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(rgb(LINE))
        .rounded_md()
        .child(div().text_xs().text_color(rgb(MUTED)).child(label))
        .child(div().text_2xl().child(value))
        .child(div().text_sm().text_color(rgb(MUTED)).child(hint))
}

fn roadmap() -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .gap_3()
        .p_5()
        .bg(rgb(SURFACE))
        .border_1()
        .border_color(rgb(LINE))
        .rounded_md()
        .child(div().text_lg().child("План работ"))
        .child(roadmap_item(
            "Этап 1",
            "Парсинг документа",
            "Dropzone, DoclingDocument → Markdown/JSON, ручная правка текста.",
        ))
        .child(roadmap_item(
            "Этап 2",
            "Профиль команды и системные промпты",
            "SQLite-профиль, маршрутизация смысловых блоков по направлениям.",
        ))
        .child(roadmap_item(
            "Этап 3",
            "Анализ, дашборд и экспорт",
            "Часы по направлениям, риски с цитатами, отчёт в PDF через Typst.",
        ))
}

fn roadmap_item(
    stage: &'static str,
    title: &'static str,
    detail: &'static str,
) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .pt_3()
        .border_t_1()
        .border_color(rgb(LINE))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().text_xs().text_color(rgb(ACCENT)).child(stage))
                .child(div().text_sm().child(title)),
        )
        .child(div().text_xs().text_color(rgb(MUTED)).child(detail))
}

/// Open the TSeck dashboard window.
pub fn run() {
    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1120.0), px(760.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("TSeck — аудитор ТЗ".into()),
                        ..Default::default()
                    }),
                    app_id: Some("ru.tseck.app".to_string()),
                    ..Default::default()
                },
                |_, cx| cx.new(|_| TSeckApp),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
