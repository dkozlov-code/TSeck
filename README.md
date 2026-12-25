# TSeck — аудитор технического задания

Нативное desktop-приложение на **Rust + GPUI**: принимает ТЗ закупки (PDF с текстовым слоем, DOCX, Markdown, HTML, текст), извлекает структуру и требования через **Docling**, сопоставляет их с профилем команды из **SQLite**, оценивает часы по направлениям, несоответствия команде, несостыковки в ТЗ и вероятность выполнения контракта, экспортирует отчёт в **PDF через Typst**.

Приложение работает локально: документы, профиль, настройки и история анализов лежат в SQLite на устройстве. Сеть нужна только при явно выбранном LLM-коннекторе.

## Что уже работает

- **Документы:** drag-and-drop файлов в окно и нативный диалог выбора; разбор через `docling` (`DocumentConverter → DoclingDocument`); хранение Markdown и смысловых блоков со строками/страницами; предпросмотр.
- **Команда:** CRUD профиля (должность + описание стека/опыта) в SQLite.
- **Анализ:** оценка часов по 5 направлениям (Frontend, Backend, DevOps, QA, Аналитика), системные промпты для каждого направления, цитаты с привязкой к блоку/строкам/странице, детектор несоответствий профилю, эвристики противоречий и пробелов в ТЗ (сроки, числовые ограничения, приёмка, тестирование, безопасность, производительность), прозрачная формула вероятности.
- **LLM-коннекторы:** OpenAI-совместимый API по любому URL, `opencode` CLI, ChatGPT через `codex exec` CLI, плюс офлайн-эвристика как база и fallback при недоступности LLM.
- **Дашборд:** KPI (часы, вероятность, уверенность, риски), график часов по направлениям, ключевые риски и несоответствия с цитатами.
- **Экспорт:** автономный PDF-отчёт через Typst (KPI, диаграмма часов, таблица требований, риски, несоответствия, методика, предупреждения).
- **Дизайн:** тёмная тема по токенам OpenCode desktop (`theme.rs`), шрифты Inter и CommitMono, синий акцент, радиусы 10/6 px.
- **Сборка:** Docker-сборка для Linux (x86_64/arm64), нативные macOS `.app` и Windows-бинарник, Makefile, CI и автоматические релизы.

Ограничение текущего MVP: OCR-модели Docling не включены. PDF с текстовым слоем, DOCX, Markdown, HTML и текст разбираются; скан без текстового слоя вернёт понятную ошибку. OCR — следующий шаг (нужны ONNX Runtime и модели).

## Быстрый старт на macOS

Для повседневной разработки Docker не нужен — собираем и запускаем нативно:

```bash
make run-native     # cargo run: собрать и открыть окно на macOS
make test-native    # fmt + clippy + тесты нативно
make app            # собрать dist/TSeck.app (двойной клик в Finder)
make open-app       # собрать TSeck.app и сразу открыть
make build-native   # релизный бинарник target/release/tseck
```

- Версия Rust `1.100.1` закреплена в `rust-toolchain.toml`; rustup сам установит toolchain и компоненты `rustfmt`/`clippy` при первой команде.
- Первый нативный прогрев компилирует ~800 крейтов (3–5 минут), дальше пересборка занимает секунды-десятки секунд.
- `dist/TSeck.app` — полноценный macOS bundle: `Info.plist`, иконка `AppIcon.icns`, ad-hoc подпись. Открывается из Finder/Spotlight как обычное приложение, без терминала.
- GPUI собирается с фичей `runtime_shaders`: Metal-шейдеры компилируются при старте, поэтому не требуется отдельно скачивать Xcode Metal Toolchain.
- Требуется macOS 13+ и установленный Xcode Command Line Tools (или Xcode).

## Быстрый старт в Docker

Нужны **Docker** (Desktop или Engine с Buildx) и **make**. Rust на хосте не требуется — Linux-сборка и тесты идут в контейнере на любой ОС:

```bash
make                         # список команд
make test                    # rustfmt + clippy + тесты в Docker
make build                   # релизный бинарник Linux в dist/<платформа>/tseck
make run ARGS="--version"    # запуск в Docker без дисплея (smoke-проверка)
make run                     # открыть GPUI-окно в Docker (X11/Wayland/XQuartz)
make shell                   # shell в dev-контейнере с исходниками
make ci                      # test + build
make clean                   # удалить dist/
```

| Переменная | По умолчанию | Назначение |
|---|---|---|
| `PLATFORM` | архитектура хоста (`linux/amd64` или `linux/arm64`) | платформа Linux-контейнера и артефакта |
| `VERSION` | `git describe` или `0.0.1` | версия, вшитая в бинарник (`tseck --version`) |
| `RUST_VERSION` | `1.100.1` | версия Rust в Docker-образе |
| `ARGS` | — | аргументы для `make run`, например `--version` |

- **Linux-сборка в Docker** одинаково работает на macOS/Windows/Linux. Под чужую архитектуру (`PLATFORM=linux/amd64` на arm64 и наоборот) локально нужен QEMU/binfmt — Docker Desktop включает его из коробки.
- **`make shell`** запускает dev-контейнер от UID/GID хоста; Cargo registry и `target` вынесены в образ и именованный volume, файлы в репозитории остаются доступны для редактирования.
- В Dockerfile стадии `dev`, `test`, `build`, `export`, `runtime`; используются BuildKit cache mounts для registry и `target`, `lld`, `CARGO_BUILD_JOBS=2` и `debug=0` в dev/test, чтобы тяжёлый граф Docling+Typst+GPUI укладывался в память Docker/CI.
- `make build` экспортирует бинарник через `--output type=local` в `dist/linux-x86_64/tseck` или `dist/linux-aarch64/tseck`.

### Запуск GPUI в Docker

`make run` собирает runtime-образ (Debian + Wayland/X11, Vulkan, Mesa, шрифты) и пробрасывает дисплей:

- **Linux / WSL2:** Wayland-сокет или X11-сокет + `XAUTHORITY`; при наличии `/dev/dri` подключается GPU, иначе программный Vulkan.
- **macOS:** XQuartz с *Preferences → Security → Allow connections from network clients* (TCP через `host.docker.internal`).
- **Windows:** WSL2 с WSLg или X-сервер.
- Для CLI-проверки дисплей не нужен: `make run ARGS="--version"`.

Для работы над интерфейсом на macOS используйте `make run-native` / `make app` — это быстрее и не требует XQuartz.

## Как устроен аудит

```
Файл ТЗ → Docling (DocumentConverter) → DoclingDocument → Markdown
       → смысловые блоки (заголовки/абзацы/списки/таблицы, строки, страницы)
       → требования → системные промпты по направлениям (LLM или эвристика)
       → часы/уверенность + несоответствия профилю + риски/противоречия
       → SQLite → дашборд GPUI → PDF (Typst)
```

### Профиль и данные

- SQLite по умолчанию:
  - macOS: `~/Library/Application Support/TSeck/tseck.db`
  - Linux: `~/.local/share/TSeck/tseck.db`
  - Windows: `%APPDATA%\TSeck\tseck.db`
- Переопределение: `TSCEK_DATA_DIR` (каталог) или `TSCEK_DB` (полный путь к файлу).
- Таблицы: `members` (должность, стек/опыт), `documents` (Markdown + блоки), `analyses` (JSON отчёта), `settings` (коннектор).
- Участник команды: `role` + `stack`. Анализ сопоставляет направления и упомянутые технологии с суммарным текстом профиля.

### LLM-коннекторы

Выбор коннектора и параметры — на вкладке «LLM-коннектор». Собственный рантайм локальных моделей не встраивается: локальные модели подключаются через OpenAI-совместимый API URL.

| Коннектор | Как работает | Настройки / окружение |
|---|---|---|
| **Эвристика** | Детерминированная оценка офлайн по ключевым словам, объёму и сложности; всегда используется как fallback | по умолчанию |
| **OpenAI API URL** | `POST {base_url}/chat/completions`, JSON-режим; при 400 от API повтор без `response_format` (для локальных серверов) | Base URL, модель, ключ в UI; fallback ключа — `OPENAI_API_KEY`; также `OPENAI_BASE_URL`, `OPENAI_MODEL` для значений по умолчанию |
| **OpenCode CLI** | Запускает `opencode run [--model …] <prompt>` и использует вашу авторизацию/провайдеров opencode | модель опционально; путь к CLI — `TSCEK_OPENCODE_BIN` (по умолчанию `opencode`), модель — `OPENCODE_MODEL` |
| **ChatGPT (Codex CLI)** | Запускает `codex exec --skip-git-repo-check [--model …] <prompt>`; вход в ChatGPT по подписке выполняет `codex` | модель опционально; путь к CLI — `TSCEK_CODEX_BIN` (по умолчанию `codex`), модель — `CODEX_MODEL` |

- Для каждого направления LLM получает системный промпт и блоки ТЗ с `block_id`, строкой/страницей и профилем команды; обязана вернуть строгий JSON: часы, уверенность, обоснование, оценки по требованиям, несоответствия и риски с `block_id`.
- Ответы валидируются: ссылки на несуществующие блоки отбрасываются, риск без цитаты не принимается, ошибка/некорректный JSON/недоступность коннектора добавляют предупреждение и оставляют эвристическую оценку.
- Ключи и токены не попадают в отчёт; OpenAI-ключ хранится локально в SQLite только если введён в UI.

### Оценка и вероятность

- **Часы:** сумма по направлениям; для каждого требования — базовая сложность, объём, ключевые слова (интеграции, безопасность, нагрузка, миграции и т.д.), при LLM — оценка модели с валидацией.
- **Покрытие:** доля текстовых блоков, вошедших в оценённые требования.
- **Уверенность:** взвешенное по часам среднее уверенности требований/направлений.
- **Риск:** high `+0.16`, medium `+0.09`, low `+0.04`; несоответствие профилю `+0.07` (до 6); пустой профиль `+0.20`; ограничение `0..0.9`.
- **Вероятность:** `покрытие × (0.35 + 0.65 × уверенность) × (1 − риск) × командный_коэффициент (0.7 без профиля, иначе 1.0)`. Формула с подставленными значениями печатается в отчёте.
- **Эвристики несостыковок:** разные сроки/длительности в требованиях; одновременные «не более X» и «не менее Y» в одном разделе и единицах; отсутствие приёмочных критериев, тестирования, безопасности, измеримых требований производительности.
- **Цитаты:** `Citation { block_id, line_start, line_end, page, quote }`; для PDF страницы берутся из маркеров разрыва страниц Docling, для остальных форматов — только строки.

### Дизайн

Токены приложения лежат в `src/theme.rs` и повторяют тёмную тему OpenCode desktop (значения взяты из `packages/desktop/apps/desktop/assets/theme.json` OpenCode):

- поверхности: `grey-1100 #161616` (фон), `grey-1200 #0f0f0f` (глубокий фон/sidebar), `grey-1000 #242424` (панели), `grey-900 #2e2e2e` (вложенные карточки), `grey-800 #3a3a3a`;
- текст: `grey-100 #fafafa`, `grey-500 #aeaeae`, `grey-600 #808080`;
- акцент: `blue-600 #3b5cf6` (primary-кнопки), hover `blue-700 #0b34f4`, текст-акцент `blue-400 #a2bcff`;
- состояния: danger/warning/success/info пары из токенов OpenCode (`state-bg-*`, `state-border-*`, `state-fg-*`);
- радиусы: панель `10px`, строка/кнопка/поле `6px`;
- шрифты: **Inter** (UI) и **CommitMono** (числа, ID, версии, якоря) — OFL, лежат в `assets/fonts/` вместе с лицензиями;
- кнопки: primary — синяя без рамки, secondary — `grey-1000` с тонкой рамкой, компактная высота 32px; фокус поля — `blue-400`.

Бренд-ассеты OpenCode не копируются; используются только цветовые токены, палитра и открытые шрифты.

### Экспорт PDF

`make app` / кнопка «Экспортировать PDF…» использует Typst 0.15.1 (`typst-as-lib` + `typst-pdf`) полностью офлайн:

- шрифты Noto Sans Regular/Bold встроены в бинарник (`assets/fonts/NotoSans-*.ttf`), кириллица поддерживается;
- отчёт содержит KPI, часы по направлениям, таблицу требований (до 45 строк с цитатами), риски, несоответствия профилю, методику, формулу вероятности и предупреждения;
- пользовательский текст экранируется перед подстановкой в Typst-разметку;
- в GUI сохранение идёт через нативный диалог выбора пути (по умолчанию `~/Downloads/tseck-report-<имя>.pdf`).

## CI и релизы

Workflows: [`ci.yml`](.github/workflows/ci.yml) (ветки и PR) и [`release.yml`](.github/workflows/release.yml) (только `main`).

**Push в любую ветку кроме `main` и pull request — `CI`:**

1. `version` — dev-версия `X.Y.Z-dev.<run>.<sha>`.
2. `test` — `fmt`, `clippy`, 30 тестов в Docker (24 unit + 3 CLI + 3 интеграционных) (включая Docling/LLM-моки/Typst PDF).
3. `build` — матрица:
   - `linux-x86_64` — Docker на `ubuntu-latest`;
   - `linux-aarch64` — Docker на нативном ARM64-раннере **`ubuntu-24.04-arm`** (без QEMU — сборка вместо 20+ минут занимает единицы минут);
   - `macos-aarch64` — `TSeck.app`, упакованный в `tseck-v…-macos-aarch64.zip` (нативный раннер `macos-latest`);
   - `windows-x86_64` — нативный `.exe` на `windows-latest`.

**Push в `main` (включая мерж pull request) или ручной запуск `Release` из `main`:**

- `Release` заново прогоняет `test` и `build` с релизной версией, затем создаёт аннотированный тег и GitHub Release с ассетами:
  - `tseck-vX.Y.Z-linux-x86_64`,
  - `tseck-vX.Y.Z-linux-aarch64`,
  - `tseck-vX.Y.Z-macos-aarch64.zip` (внутри `TSeck.app`),
  - `tseck-vX.Y.Z-windows-x86_64.exe`.
- На `develop` job релиза нет — workflow `CI` содержит только `version`, `test`, `build`.
- Релизы из `main` сериализуются через `concurrency`; повторный запуск идемпотентен: тег на текущем коммите переиспользуется, ассеты перезаливаются.
- Мерж PR не создаёт отдельного события: GitHub присылает `push` в `main`, по нему запускается `Release`.

### Версионирование

Стандартный SemVer с префиксом `v`:

- первый релиз — `v0.0.1` (без тегов `next-version.sh` возвращает `0.0.1`);
- следующие релизы по умолчанию увеличивают patch (`v0.0.2`, …); `workflow_dispatch` в `main` позволяет выбрать `minor`/`major`;
- версия передаётся в сборку через `TSCEK_VERSION` и печатается `tseck --version`; `Cargo.toml` хранит базовую `0.0.1` и не переписывается ботом.

### Почему macOS/Windows собираются не в Docker

Linux-контейнер не содержит Apple SDK/Metal и MSVC/Windows SDK, а распространять их в образе нельзя. Поэтому Linux-артефакты (x86_64 в Docker на x64-раннере, arm64 в Docker на нативном ARM64-раннере) собираются в Docker, а macOS/Windows — на нативных раннерах с тем же `Cargo.lock`. На macOS-раннере `runtime_shaders` снимает зависимость от Metal Toolchain.

## Разработка

```bash
git switch develop
make run-native          # быстрый цикл на macOS
make test-native         # или make test — проверки в Docker
make app                 # dist/TSeck.app
```

Структура:

```
src/
  main.rs, cli.rs        CLI: запуск GUI, --version, --help
  app.rs                 GPUI-интерфейс: дашборд, документы, команда, отчёт, настройки
  theme.rs               дизайн-токены OpenCode desktop (цвета, радиусы, шрифты)
  document.rs            Docling → Markdown → блоки/требования/цитаты
  db.rs                  SQLite: профиль, документы, анализы, настройки
  llm.rs                 OpenAI API URL / opencode / ChatGPT (codex) + системные промпты
  analysis.rs            эвристика + LLM, часы, риски, несоответствия, вероятность
  report.rs              Typst PDF-отчёт
  model.rs               общие типы и сериализация
assets/fonts/            Inter, CommitMono, Noto Sans + лицензии
assets/macos/            AppIcon.icns, icon-1024.png
docker/
  Dockerfile             стадии dev / test / build / export / runtime
  scripts/               build/test/run/shell/next-version/macos-app
Makefile                 Docker, нативные команды и .app
```

Зависимости GPUI зафиксированы `=0.3.0` в `Cargo.toml` и `Cargo.lock`; GPUI 0.3 требует Rust ≥ 1.100, поэтому toolchain закреплён на `1.100.1`.
