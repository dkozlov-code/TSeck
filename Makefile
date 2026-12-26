SHELL := bash
.DEFAULT_GOAL := help

# All real work lives in docker/scripts; this file is only the front door.
#   VERSION=1.0.1   override the version baked into the binary
#   PLATFORM=...    linux/amd64 (default on x86_64) or linux/arm64
#   RUST_VERSION=... override the Rust toolchain in the container
export VERSION
export PLATFORM
export RUST_VERSION

.PHONY: help test build run shell ci clean run-native build-native test-native app open-app

help: ## Показать доступные команды
	@awk 'BEGIN {FS = ":.*## "} /^[a-zA-Z_-]+:.*## / {printf "  \033[1m%-8s\033[0m %s\n", $$1, $$2}' $(MAKEFILE_LIST)
	@printf '\nПримеры: make run ARGS="--version" | make build PLATFORM=linux/arm64 VERSION=1.0.1\n'

test: ## Форматирование, clippy и тесты в Docker
	@./docker/scripts/test.sh

build: ## Собрать релиз в Docker (dist/<платформа>/tseck + tseck.deb)
	@./docker/scripts/build.sh

run: ## Запустить приложение в Docker (ARGS="--version" — без дисплея)
	@./docker/scripts/run.sh $(ARGS)

shell: ## Открыть shell в dev-контейнере с исходниками проекта
	@./docker/scripts/shell.sh

ci: test build ## Полная локальная проверка: тесты + сборка

# Быстрый цикл разработки на macOS/Linux/Windows с установленным Rust:
# без Docker и без проброса дисплея. Версия toolchain берётся из rust-toolchain.toml.
run-native: ## Запустить приложение нативно на macOS (cargo run, без Docker)
	cargo run

build-native: ## Нативная релизная сборка для текущей ОС (macOS/Windows/Linux)
	cargo build --release

test-native: ## fmt + clippy + тесты нативно, без Docker
	cargo fmt --all --check
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked

app: ## macOS: собрать нативное приложение dist/TSeck.app
	@./docker/scripts/macos-app.sh

open-app: app ## macOS: собрать и открыть TSeck.app (без терминала)
	@open dist/TSeck.app

clean: ## Удалить локальные артефакты сборки (dist/)
	@rm -rf dist
	@printf 'Removed dist/\n'
