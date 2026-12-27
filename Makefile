# OnerOS DE developer commands. Cargo owns Rust builds and dependencies.

CARGO ?= cargo
RUSTUP ?= rustup
PYTHON ?= python3

TARGET_x86_64 := x86_64-unknown-linux-gnu
TARGET_x86    := i686-unknown-linux-gnu
TARGET_arm64  := aarch64-unknown-linux-gnu
TARGET_armhf  := armv7-unknown-linux-gnueabihf
ARCHES := x86_64 x86 arm64 armhf

.DEFAULT_GOAL := build
.PHONY: help build release run test fmt lint check test-run test-mcp test-prototypes test-panel wallpapers clean \
	$(ARCHES:%=target-%) $(ARCHES:%=build-%) $(ARCHES:%=test-%)

help: ## Show this help
	@awk -F ':.*## ' '/^[a-z0-9-]+:.*## / {printf "  %-16s %s\n", $$1, $$2}' $(firstword $(MAKEFILE_LIST))
	@echo "  target-ARCH    Install the Rust target; ARCH is one of: $(ARCHES)"
	@echo "  build-ARCH     Build for ARCH (cross shells: nix develop .#x86, .#arm64, .#armhf)"
	@echo "  test-ARCH      Run tests for ARCH, under QEMU for ARM"

build: ## Debug build (default)
	$(CARGO) build --workspace --locked

release: ## Optimised build
	$(CARGO) build --workspace --locked --release

run: build ## Open the desktop in a nested window
	$(PYTHON) scripts/dev-run.py

test: ## Run all Rust tests
	$(CARGO) test --workspace --locked

fmt: ## Format the code
	$(CARGO) fmt --all

lint: ## Check formatting and run clippy
	$(CARGO) fmt --all --check
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings

check: lint test ## Everything to run before a commit

test-run: build ## Start the session headless and test crash recovery
	$(PYTHON) scripts/dev-run.py --check

test-panel: build release ## Check the panel in a nested session, including idle wakeups
	$(PYTHON) prototypes/check.py panel target/release

test-mcp: ## Test the nested session MCP server
	$(PYTHON) .claude/mcp/oneros-nested/test_server.py

test-prototypes: build ## Build and check the backend prototypes
	cd prototypes && $(CARGO) fmt --all --check
	cd prototypes && $(CARGO) clippy --workspace --all-targets --locked -- -D warnings
	cd prototypes && $(CARGO) build --workspace --locked --release
	$(PYTHON) prototypes/check.py x1 prototypes/target/release
	$(PYTHON) prototypes/check.py w1 prototypes/target/release
	$(PYTHON) prototypes/check.py p1 prototypes/target/release

wallpapers: ## Render the supplied wallpapers from SVG to PNG
	for name in lake-sunset aurora misty-forest dunes hills; do for width in 960 1920; do \
		resvg -w $$width assets/wallpapers/$$name.svg assets/wallpapers/$$name-$$width.png || exit 1; \
	done; \
		resvg -w 192 assets/wallpapers/$$name.svg assets/wallpapers/thumbnails/$$name.png || exit 1; \
	done

clean: ## Remove build output
	$(CARGO) clean
	cd prototypes && $(CARGO) clean

$(ARCHES:%=target-%): target-%:
	$(RUSTUP) target add $(TARGET_$*)

$(ARCHES:%=build-%): build-%:
	$(CARGO) build --workspace --locked --target $(TARGET_$*)

$(ARCHES:%=test-%): test-%:
	$(CARGO) test --workspace --locked --target $(TARGET_$*)
