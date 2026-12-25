# TSeck — аудитор технического задания

Нативное desktop-приложение на **Rust + GPUI**: принимает ТЗ закупки (PDF, DOCX, сканы), извлекает требования, сопоставляет их с профилем команды и показывает, сколько часов и насколько реалистично выполнить контракт.

Сейчас в репозитории — рабочий каркас проекта: окно GPUI с заготовкой дашборда, CLI (`--version`, `--help`), Docker-сборка, Makefile и CI с автоматическими релизами. Пайплайн парсинга (Docling), профиль команды (SQLite), анализ и экспорт (Typst) подключаются следующими этапами.

## Быстрый старт

Нужны только **Docker** (Desktop или Engine с Buildx) и **make**. Rust и системные библиотеки на хосте не требуются — всё собирается в контейнере.

```bash
make                         # список команд
make test                    # rustfmt + clippy + тесты в Docker
make build                   # релизный бинарник в dist/<платформа>/tseck
make run ARGS="--version"    # запуск без дисплея (smoke-проверка)
make run                     # открыть GPUI-окно в Docker
make shell                   # shell в dev-контейнере с исходниками
make ci                      # test + build одной командой
make clean                   # удалить dist/
```

| Переменная | По умолчанию | Назначение |
|---|---|---|
| `PLATFORM` | архитектура хоста (`linux/amd64` или `linux/arm64`) | платформа Linux-контейнера и артефакта |
| `VERSION` | `git describe` или `0.0.1` | версия, вшитая в бинарник (`tseck --version`) |
| `RUST_VERSION` | `1.100.1` | версия Rust в Docker-образе |
| `ARGS` | — | аргументы для `make run`, например `--version` |

Примеры:

```bash
make build PLATFORM=linux/arm64 VERSION=0.0.2
make run ARGS="--help"
make test && make build
```

## Как устроена сборка

```
Makefile                 короткие команды-обёртки
docker/
  Dockerfile             стадии dev / test / build / export / runtime
  scripts/
    common.sh            определение платформы, версии, вызов buildx
    test.sh              fmt + clippy + тесты во время сборки стадии test
    build.sh             релизная сборка + экспорт бинарника в dist/
    run.sh               runtime-образ и проброс дисплея
    shell.sh             интерактивный dev-контейнер
    next-version.sh      расчёт следующей SemVer-версии по git-тегам
src/                     приложение: main, cli, app (GPUI)
```

- **Linux-сборка идёт в Docker на любой ОС-хосте.** Docker Desktop на macOS/Windows запускает Linux-контейнеры, поэтому `make build`/`make test` работают одинаково везде. Сборка под чужую архитектуру (`PLATFORM=linux/amd64` на arm64 и наоборот) требует QEMU/binfmt — Docker Desktop включает его из коробки.
- **`make shell`** открывает bash в dev-контейнере с примонтированным репозиторием. Контейнер запускается от UID/GID хоста, а Cargo registry и `target` вынесены в образ и именованный volume, поэтому созданные в shell файлы остаются доступны для редактирования на хосте (в том числе на Linux).
- Сборка использует BuildKit и кэширующие mount'ы для Cargo registry и `target`, поэтому повторные запуски не пересобирают зависимости.
- `make build` экспортирует готовый бинарник через стадию `export` (`--output type=local`) в `dist/linux-x86_64/tseck` или `dist/linux-aarch64/tseck`. Этой же командой пользуется CI.
- `make test` собирает стадию `test`: `cargo fmt --check`, `cargo clippy -D warnings` и тесты выполняются во время сборки. Каждый запуск передаёт новый `TEST_NONCE`, поэтому BuildKit не может переиспользовать закэшированный успешный результат, а Cargo registry и `target` остаются в cache mount'ах — зависимости не пересобираются после правок исходников.

### Запуск GPUI в Docker

`make run` собирает стадию `runtime` (Debian + библиотеки Wayland/X11, Vulkan, шрифты DejaVu) и запускает `tseck`:

- **Linux / WSL2**: пробрасываются Wayland-сокет или X11-сокет и `XAUTHORITY`; при наличии `/dev/dri` подключается GPU, иначе используется программный Vulkan (Mesa lavapipe).
- **macOS**: нужен [XQuartz](https://www.xquartz.org/) с включённым *Preferences → Security → Allow connections from network clients*; окно идёт через TCP `host.docker.internal`.
- **Windows**: рекомендуется запуск из WSL2 (WSLg) или из Git Bash с установленным X-сервером.
- Без графической сессии команда подскажет, чего не хватает. Для проверки CLI дисплей не нужен: `make run ARGS="--version"`.

Проброс GUI в контейнер — удобство для единообразной среды; для повседневной разработки интерфейса можно запускать нативный бинарник, но CI и релизные Linux-артефакты собираются только в Docker.

## План: LLM-коннекторы

Собственный рантайм локальных моделей в приложение не встраивается. Вместо этого BMC работает с LLM через единый интерфейс коннектора, а системные промпты и агрегация часов остаются общими для любого провайдера:

- **OpenAI API URL** — OpenAI-совместимый endpoint с настраиваемым base URL, моделью и ключом. Один и тот же коннектор покрывает облачные API, корпоративные шлюзы и локальные серверы, которые сами предоставляют OpenAI API (например, vLLM, llama.cpp или Ollama); собственный inference-рантайм для этого не нужен.
- **opencode** — коннектор к моделям через opencode.
- **ChatGPT** — коннектор для доступа через подписочный ChatGPT-аккаунт.

Так продукт остаётся универсальным для API, локальных endpoint'ов и подписочных решений. Коннекторы относятся к следующим этапам: сейчас в репозитории только каркас приложения, Docker-сборка, Makefile и CI.

## CI и релизы

Workflows: [`ci.yml`](.github/workflows/ci.yml) (проверки веток и PR) и [`release.yml`](.github/workflows/release.yml) (только `main`).

**Каждый push в ветку (кроме `main`) и каждый pull request — `CI`:**

1. `version` — вычисляет dev-версию `X.Y.Z-dev.<run>.<sha>`.
2. `test` — `fmt`, `clippy`, тесты в Docker.
3. `build` — матрица артефактов:
   - `linux-x86_64` — в Docker (`make build`) на `ubuntu-latest`;
   - `linux-aarch64` — в Docker на нативном ARM64-раннере `ubuntu-24.04-arm` (без QEMU);
   - `macos-aarch64` — нативный раннер `macos-latest`;
   - `windows-x86_64` — нативный раннер `windows-latest`.

**Push в `main` (включая мерж pull request) или ручной запуск `Release` из `main`:**

- `Release` заново прогоняет `test` и `build` уже с релизной версией, затем job `release` создаёт аннотированный git-тег и публикует GitHub Release с ассетами:
  - `tseck-vX.Y.Z-linux-x86_64`,
  - `tseck-vX.Y.Z-linux-aarch64`,
  - `tseck-vX.Y.Z-macos-aarch64`,
  - `tseck-vX.Y.Z-windows-x86_64.exe`.
- В `CI` на `develop` job релиза больше нет; релизный workflow запускается только для `main`.
- Релизы из `main` сериализуются через `concurrency`, чтобы не конфликтовать за тег. Повторный запуск workflow идемпотентен: если тег уже указывает на этот коммит, он переиспользуется, а ассеты перезаливаются.
- Мерж PR не создаёт отдельного события: GitHub присылает `push` в `main`, по нему и запускается `Release`.

### Версионирование

Стандартный SemVer с префиксом `v`:

- первый релиз — `v0.0.1` (при отсутствии тегов `next-version.sh` всегда возвращает `0.0.1`);
- следующие релизы по умолчанию увеличивают patch: `v0.0.2`, `v0.0.3`, …;
- `workflow_dispatch` в `main` позволяет выбрать `patch`, `minor` или `major`;
- версия передаётся в сборку через `TSCEK_VERSION` и печатается `tseck --version`; `Cargo.toml` хранит базовую версию `0.0.1` и не переписывается релизным ботом (чтобы не было релизных коммитов и повторных запусков CI).

### Почему macOS/Windows собираются не в Docker

Linux-контейнер не содержит Apple Metal SDK и MSVC/Windows SDK, а распространять их внутри образа нельзя. Поэтому Linux-артефакты собираются в Docker (`linux-x86_64` на x64-раннере, `linux-aarch64` на нативном ARM64-раннере, без QEMU), а macOS/Windows — на нативных раннерах с тем же `Cargo.lock`. Локально на macOS/Windows команды `make test` и `make build` по-прежнему работают в Docker (Linux-таргет).

## Разработка

```bash
git switch develop
make test
make run ARGS="--version"
```

Ветка разработки — `develop`; релизные изменения попадают в `main` через pull request. Зависимости GPUI зафиксированы с точностью до патча (`=0.3.0`) и в `Cargo.lock`: GPUI pre-1.0, обновления требуют отдельной проверки. GPUI 0.3.0 требует Rust не ниже 1.100, поэтому в Docker и CI зафиксирован `RUST_VERSION=1.100.1`.
