# `make` lists targets. `YES=1 make reset` wipes this machine's Taji state; `YES=1 make clean` removes regenerable build output (target, substrate/target, ui/dist, window/dist), stops Taji, then runs reset. FRESH=1 on dev: an empty state, store and home dir under target/fresh,
# on wire port 7790 so it never attaches to a kernel already on 7780.

.DEFAULT_GOAL := help
.PHONY: help setup deps dev bundled build-plugin-workspaces check unlock sidecar test test-unit test-heavy test-changed type-check lint docs docs-dev docs-capture docs-capture-check reset down clean

BUNDLED := $(CURDIR)/target/bundled
FRESH_ENV := TAJI_STATE_DIR=$(CURDIR)/target/fresh/state TAJI_STORE_DIR=$(CURDIR)/target/fresh/store TAJI_HOME=$(CURDIR)/target/fresh/home TAJI_WIRE=7790

## List targets
help:
	@awk 'BEGIN { FS = ":" } \
		/^## / { desc = substr($$0, 4); next } \
		/^[a-zA-Z0-9_-]+:/ { if (desc) printf "  \033[36m%-14s\033[0m %s\n", $$1, desc; desc = "" }' $(MAKEFILE_LIST)

## Fresh worktree: `deps`, then the window's Electron and the headless browsers the UI tests and gates drive
setup: deps
	cd window/node_modules/electron && node install.js
	pnpm --filter @taji/ui exec playwright-core install chromium-headless-shell webkit

## What the Rust tests read: wasm targets, node_modules, taji-yahoo's Python in .python, the clip tests' Pillow
deps:
	rustup target add wasm32-unknown-unknown
	pnpm install --frozen-lockfile
	bash engine/crates/taji/scripts/python.sh .python
	# Fetched here so the clip tests run offline.
	uv run --with pillow python -I -c 'import PIL'

## Build the page, the window, the kernel and the shipped plugins, then open Taji's window (FRESH=1)
dev:
	pnpm --filter @taji/ui build
	pnpm --filter @taji/window build
	cargo build --locked -p taji-open
	$(MAKE) sidecar bundled
ifeq ($(shell uname -s),Darwin)
	$(MAKE) unlock
endif
ifdef FRESH
	rm -rf target/fresh
endif
	$(if $(FRESH),$(FRESH_ENV) )TAJI_BUNDLED=$(BUNDLED) $(OUT)/taji ui

## The feature plugins Taji ships, built (debug, under OUT) and laid in target/bundled for `make dev`'s TAJI_BUNDLED
bundled:
	rm -rf $(BUNDLED)
	CARGO_TARGET_DIR=$(abspath $(OUT)/..) bash engine/crates/taji/scripts/bundle.sh $(BUNDLED) $(OUT) cargo build --locked

## Build the plugin workspaces taji-open's heavy tests build offline (taji-gex, taji-orderflow)
build-plugin-workspaces:
	for dir in plugins/taji-gex plugins/taji-orderflow; do (cd "$$dir" && cargo build --locked); done

# Where cargo puts the kernel: CARGO_TARGET_DIR, build.target-dir and the default all answer here. JSON escapes Windows'
# backslashes, which the shell would then strip, so they become slashes.
OUT ?= $(shell cargo metadata --no-deps --format-version 1 | sed -n 's/\\\\/\//g; s/.*"target_directory":"\([^"]*\)".*/\1/p')/debug

# The kernel looks for its sidecars as `taji-<name>.exe` on Windows (`std::env::consts::EXE_SUFFIX`); Go's -o adds no suffix, so both paths spell it.
ifeq ($(OS),Windows_NT)
EXE_SUFFIX := .exe
endif

## Everything CI runs on Linux: build, format, clippy, Rust and TypeScript tests, the Python gate
# `cargo test` runs no nextest setup script, so the test clock is set here.
check: export TAJI_CLOCK ?= $(patsubst TAJI_CLOCK=%,%,$(shell bash .config/test_clock.sh))
check:
	pnpm --filter @taji/ui build
	cargo build --locked -p taji-open
	cargo fmt --all --check
	cargo clippy --locked --workspace --all-targets -- -D warnings
	cargo test --locked --no-fail-fast --workspace
	cd substrate && cargo fmt --all --check && cargo clippy --locked --workspace --all-targets -- -D warnings && cargo test --locked --no-fail-fast --workspace
	for d in plugins/outsider plugins/keyed; do (cd $$d && cargo fmt --all --check && cargo clippy --locked --all-targets -- -D warnings) || exit 1; done
	$(MAKE) test type-check lint
	bash engine/crates/taji/scripts/python_gate.sh

## macOS: the Touch ID helper the kernel spawns from its own directory (OUT, default cargo's target dir/debug)
unlock:
	mkdir -p $(OUT) && xcrun swiftc -O -target arm64-apple-macos26.0 engine/crates/taji/unlock/taji-unlock.swift -o $(OUT)/taji-unlock

## The Tailscale and Robinhood window sidecars the kernel's supervisor starts from the kernel's directory (OUT, default cargo's target dir/debug); go.mod's `go` line is the floor an older go downloads
sidecar:
	mkdir -p $(OUT) && cd plugins/tailscale/sidecar && CGO_ENABLED=0 go build -trimpath -o $(abspath $(OUT))/taji-tailscale$(EXE_SUFFIX) .
	CARGO_TARGET_DIR=$(abspath $(OUT)/..) cargo build --locked -p taji-robinhood-window

## TypeScript tests (TEST_ARGS to bun, e.g. --changed=<rev>), then the clip encode through Pillow
test:
	pnpm test $(TEST_ARGS)
	bun test --timeout 90000 engine/crates/taji/scripts/
	pnpm --filter @taji/ui run test:clip

## Rust, stage 1: every test that boots no kernel, spawns no process and compiles no script (FILTER: a nextest filterset narrowing it)
test-unit:
	cargo nextest run --locked --workspace --profile unit --no-tests=warn $(if $(FILTER),-E '$(FILTER)')

## Rust, stage 2: the tests named heavy_ (FILTER as test-unit)
test-heavy:
	cargo nextest run --locked --workspace --profile heavy --no-tests=warn $(if $(FILTER),-E '$(FILTER)')

BASE ?= origin/main

## What the change since BASE (default origin/main) can break, by .github/scripts/changes.py: nextest on the affected crates (workspace features), stage 1 then stage 2, every failure of a stage in one run, then TypeScript: every test when a stylesheet or config changed (ts_full), else the tests importing the changed files; then the type-check, since a test never checks a fixture's type against a regenerated wire.ts
test-changed:
	@set -eu; \
	out=$$(git diff --name-only $$(git merge-base $(BASE) HEAD) | python3 -I .github/scripts/changes.py); \
	pick() { printf '%s\n' "$$out" | sed -n "s/^$$1=//p"; }; \
	if [ "$$(pick rust)" = true ]; then \
		filter=$$(pick filter); \
		$(MAKE) test-unit test-heavy FILTER="$$filter"; \
	fi; \
	if [ "$$(pick ts_full)" = true ]; then \
		$(MAKE) test type-check; \
	elif [ "$$(pick ts)" = true ]; then \
		$(MAKE) test TEST_ARGS=--changed=$$(git merge-base $(BASE) HEAD); \
		$(MAKE) type-check; \
	fi

## TypeScript type-check
type-check:
	pnpm type-check

## TypeScript lint (Biome)
lint:
	pnpm lint

## Docs site: install, build, llms files, tests, type-check (`make docs-dev` serves it)
docs: export NO_UPDATE_NOTIFIER := 1
docs:
	pnpm --dir docs-site install --frozen-lockfile
	pnpm --dir docs-site build
	pnpm --dir docs-site llms
	pnpm --dir docs-site test
	pnpm --dir docs-site type-check

## Serve the docs site with live reload
docs-dev:
	pnpm --dir docs-site start

## Capture the docs' examples, EXAMPLE=<dir> or every docs/*/examples/*/; builds what they run first: the script's header says what
docs-capture:
	bash engine/crates/taji/scripts/docs_capture.sh $(or $(EXAMPLE),$(wildcard docs/*/examples/*/))

## Capture the docs' examples again, EXAMPLE=<dir> or every one, landing nothing; fails naming each JSON output that differs from the committed one
docs-capture-check:
	bash engine/crates/taji/scripts/docs_capture.sh --check $(or $(EXAMPLE),$(wildcard docs/*/examples/*/))

ifeq ($(OS),Windows_NT)
# Forward slashes, as $(CURDIR) is spelled, so reset's guards compare like with like.
WIN_DATA := $(subst \,/,$(LOCALAPPDATA))/Taji
RESET_STATE := $(subst \,/,$(or $(TAJI_STATE_DIR),$(WIN_DATA)))
RESET_STORE := $(subst \,/,$(or $(TAJI_STORE_DIR),$(WIN_DATA)/store))
RESET_HOME := $(subst \,/,$(or $(TAJI_HOME),$(USERPROFILE)/.taji))
# Image names match case-insensitively, so taji.exe is the kernel and Taji.exe the app. MSYS_NO_PATHCONV: Git Bash would read /FI as a path. /F: a console kernel has no window to close.
TAJI_RUNNING := MSYS_NO_PATHCONV=1 tasklist /FI "IMAGENAME eq taji.exe" /NH | grep -qi 'taji\.exe'
TAJI_STOP := MSYS_NO_PATHCONV=1 taskkill /F /IM taji.exe || true
else
RESET_STATE := $(or $(TAJI_STATE_DIR),$(if $(filter Darwin,$(shell uname -s)),$(HOME)/Library/Application Support/Taji,$(or $(XDG_DATA_HOME),$(HOME)/.local/share)/taji))
RESET_STORE := $(or $(TAJI_STORE_DIR),$(if $(filter Darwin,$(shell uname -s)),$(HOME)/.local/share,$(or $(XDG_DATA_HOME),$(HOME)/.local/share))/taji/store)
RESET_HOME := $(or $(TAJI_HOME),$(HOME)/.taji)
TAJI_RUNNING := pgrep -x taji >/dev/null || pgrep -f Taji.app/Contents/MacOS >/dev/null
TAJI_STOP := pkill -x taji || true; pkill -f Taji.app/Contents/MacOS || true
endif

## Wipe this machine's Taji state to start as a new user (YES=1 to delete; lists otherwise)
reset:
	@set -eu; \
	home="$(HOME)"; repo="$(CURDIR)"; \
	[ -n "$$home" ] || { echo "HOME is empty"; exit 1; }; \
	set -- '$(RESET_STATE)' '$(RESET_STORE)' '$(RESET_HOME)' "$$repo/target/fresh"; \
	for p in "$$@"; do \
		q="$${p%/}"; \
		case "$$q" in ""|"$$home"|"$$repo") echo "refusing to delete '$$p'"; exit 1;; esac; \
		case "$$q/" in "$$repo/data/"*|"$$repo/.git/"*) echo "refusing to delete '$$p'"; exit 1;; esac; \
		case "$$q" in "$$repo"/*) [ "$$q" = "$$repo/target/fresh" ] || { echo "refusing to delete '$$p'"; exit 1; };; esac; \
	done; \
	for p in "$$@"; do \
		if [ -e "$$p" ]; then du -sh "$$p"; else echo "absent  $$p"; fi; \
	done; \
	[ "$(YES)" = 1 ] || { echo "rerun with YES=1"; exit 1; }; \
	if $(TAJI_RUNNING); then echo "quit Taji first (taji quit)"; exit 1; fi; \
	bun run agent/src/register.ts remove || echo "warning: agent unregister failed, continuing"; \
	for p in "$$@"; do \
		if [ -e "$$p" ]; then rm -rf "$$p"; echo "removed $$p"; fi; \
	done; \
	rmdir "$$home/.local/share/taji" 2>/dev/null || true

CLEAN_PATHS := $(addprefix $(CURDIR)/,target substrate/target ui/dist window/dist)

## Stop every running Taji (kernel and app)
down:
	@if $(TAJI_RUNNING); then \
		$(TAJI_STOP); \
		n=0; while $(TAJI_RUNNING); do \
			n=$$((n+1)); [ $$n -le 10 ] || { echo "Taji did not exit"; exit 1; }; sleep 1; \
		done; echo "stopped Taji"; \
	fi

## Stop Taji, remove build output and Taji state (YES=1 to delete; lists otherwise)
# `make -n` runs every recipe line containing $(MAKE), so the stop and delete lines stay apart from it.
clean:
	@set -eu; \
	for p in $(CLEAN_PATHS); do \
		if [ -e "$$p" ]; then du -sh "$$p"; else echo "absent  $$p"; fi; \
	done
	@[ "$(YES)" = 1 ] || { $(MAKE) --no-print-directory reset; exit 1; }
	@$(MAKE) --no-print-directory down
	@for p in $(CLEAN_PATHS); do \
		if [ -e "$$p" ]; then rm -rf "$$p"; echo "removed $$p"; fi; \
	done
	@$(MAKE) --no-print-directory reset
