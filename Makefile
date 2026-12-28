# OnerOS DE developer commands. Cargo owns Rust builds and dependencies.

CARGO ?= cargo
RUSTUP ?= rustup
PYTHON ?= python3

TARGET_x86_64 := x86_64-unknown-linux-gnu
TARGET_x86    := i686-unknown-linux-gnu
TARGET_arm64  := aarch64-unknown-linux-gnu
TARGET_armhf  := armv7-unknown-linux-gnueabihf
ARCHES := x86_64 x86 arm64 armhf

# Where `make install` puts things. Packages set DESTDIR as well.
PREFIX ?= /usr/local
DESTDIR ?=
# Not below PREFIX: most login screens look only here.
XSESSIONS ?= /usr/share/xsessions
BUILT ?= target/release
BIN = $(PREFIX)/bin
SHARE = $(PREFIX)/share/oneros
PROGRAMS := $(addprefix oneros-,session wm panel wallpaper lock files logs tasks rescue agent)
FILL = sed -e 's|@BIN@|$(BIN)|g' -e 's|@SHARE@|$(SHARE)|g'

.DEFAULT_GOAL := build
.PHONY: help build release run test fmt lint check test-run test-mcp test-prototypes test-panel test-install test-nixos licences \
	install uninstall wallpapers clean \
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

run: build ## Open the desktop in a nested window; SOUND=1 lets it use your sound
	$(PYTHON) scripts/dev-run.py $(if $(SOUND),--sound)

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

install: ## Copy a release build to PREFIX; scripts/install.sh does the rest too
	install -d "$(DESTDIR)$(BIN)" "$(DESTDIR)$(SHARE)/wallpapers" "$(DESTDIR)$(XSESSIONS)"
	install -m 755 $(PROGRAMS:%=$(BUILT)/%) "$(DESTDIR)$(BIN)"
	install -m 644 assets/wallpapers/*.svg assets/wallpapers/*.png "$(DESTDIR)$(SHARE)/wallpapers"
	install -m 644 LICENSE "$(DESTDIR)$(SHARE)/LICENSE"
	$(FILL) data/oneros-start.in > "$(DESTDIR)$(BIN)/oneros-start"
	chmod 755 "$(DESTDIR)$(BIN)/oneros-start"
	$(FILL) data/session.conf.in > "$(DESTDIR)$(SHARE)/session.conf"
	$(FILL) data/oneros.desktop.in > "$(DESTDIR)$(XSESSIONS)/oneros.desktop"
	chmod 644 "$(DESTDIR)$(SHARE)/session.conf" "$(DESTDIR)$(XSESSIONS)/oneros.desktop"

uninstall: ## Remove what `make install` copied, with the same variables
	rm -f $(PROGRAMS:%="$(DESTDIR)$(BIN)/%") "$(DESTDIR)$(BIN)/oneros-start"
	rm -f "$(DESTDIR)$(XSESSIONS)/oneros.desktop" "$(DESTDIR)$(SHARE)/session.conf" "$(DESTDIR)$(SHARE)/LICENSE"
	rm -f $(patsubst assets/%,"$(DESTDIR)$(SHARE)/%",$(wildcard assets/wallpapers/*.svg assets/wallpapers/*.png))
	-rmdir "$(DESTDIR)$(SHARE)/wallpapers" "$(DESTDIR)$(SHARE)"

test-install: build ## Test the installer in a temporary directory
	$(PYTHON) scripts/test-install.py

test-nixos: ## Log in, lock and unlock in a virtual machine; needs KVM
	nix build --no-link -L "git+file://$(CURDIR)#checks.$(shell uname -m)-linux.login"

licences: ## Check that the licences of all dependencies fit ours
	cargo deny --offline check licenses sources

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
