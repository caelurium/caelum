.DEFAULT_GOAL := help
PROJECT ?= .
STRUCTURE_ARGS ?=
PACKAGES := --workspace
HOST := $(shell uname -s)
TEST_SESSION ?= $(if $(filter Linux,$(HOST)),dbus-run-session --,)

SPOCK ?= spock

.PHONY: help dev app build cli cli-run format lint structure test test-scripts test-rust specs check previews
help:
	@printf '%s\n' \
	  'Caelum native development:' \
	  '  make dev PROJECT=.     Run the native desktop app' \
	  '  make app               Build the native desktop package' \
	  '  make cli               Build the standalone CLI' \
	  '  make cli-run PROJECT=. Open a project in the installed app' \
	  '  make test-scripts      Run Python tooling and preview tests' \
	  '  make previews          Capture native reference screens' \
	  '  make check-preview     Run checks and build the preview executable' \
	  '  make specs             Run Spock formal specs' \
	  '  make check             Structure, format, lint and test'
ifeq ($(HOST),Darwin)
dev:
	python3 scripts/dev/macos_app.py -- --project "$(PROJECT)"
app:
	bash scripts/release/package_macos_app.sh
else
dev:
	cargo run --locked -p caelum-desktop -- --project "$(PROJECT)"
app:
	bash scripts/release/package_linux_assets.sh
endif
build: app cli
cli:
	cargo build --locked -p caelum-cli
cli-run:
ifeq ($(CAELUM_DEV_BUILDER),nova)
	nova run --compact --artifact target/debug/caelum -- nix develop -c cargo build --locked --target-dir target -p caelum-cli
	./target/debug/caelum "$(PROJECT)"
else
	cargo run --locked -p caelum-cli -- "$(PROJECT)"
endif
format:
	cargo fmt --all -- --check
lint:
	cargo clippy --locked $(PACKAGES) --all-targets -- -D warnings
structure:
	python3 scripts/structure/run.py --root . --base HEAD --config .github/rust-structure.json $(STRUCTURE_ARGS)
	python3 scripts/structure/checks.py --root .
test: test-scripts test-rust
test-scripts:
	python3 -m unittest discover -s scripts/structure -p 'test_*.py'
	python3 -m unittest discover -s scripts/release -p 'test_*.py'
	python3 -m unittest discover -s scripts/profile -p 'test_*.py'
	python3 -m unittest discover -s scripts/dev -p 'test_*.py'
	python3 -m unittest discover -s apps/desktop/preview -p 'test_*.py'
test-rust:
	$(TEST_SESSION) cargo test --locked $(PACKAGES) -- --test-threads=4
specs:
	$(SPOCK) test specs/
check: structure format test-scripts lint test-rust
previews:
	python3 apps/desktop/preview/capture.py $(PREVIEW_ARGS)

.PHONY: check-preview
check-preview: export CARGO_TARGET_DIR := target
check-preview: check
	# Match cargo test's feature resolution, including workspace dev-dependencies.
	cargo build --locked --workspace --bins --tests --profile test
