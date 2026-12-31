SHELL := /bin/sh
.DEFAULT_GOAL := build

CARGO ?= cargo
RUSTC ?= rustc
PYTHON ?= python3
TARGET ?=
VERSION ?=
DIST_DIR ?= dist
CARGO_TARGET_DIR ?= target

shell-quote = '$(subst ','"'"',$(1))'
target-arg = $(if $(TARGET),--target $(call shell-quote,$(TARGET)))
package-target = $(or $(TARGET),$(shell $(RUSTC) -vV | sed -n 's/^host: //p'))
package-ext = $(if $(findstring -windows-,$(package-target)),.exe)
package-version = $(or $(VERSION),$(shell $(PYTHON) -c 'import tomllib; print(tomllib.load(open("Cargo.toml", "rb"))["package"]["version"])'))

.PHONY: build check test package release release-check clean help

build:
	$(CARGO) build --release --locked --target-dir $(call shell-quote,$(CARGO_TARGET_DIR)) $(target-arg)

check:
	$(CARGO) fmt --all -- --check
	$(CARGO) clippy --locked --all-targets -- -D warnings
	$(MAKE) test

test:
	$(CARGO) test --locked --all-targets
	$(PYTHON) -B -m unittest discover -s scripts -p 'test_*.py'

package:
	@test -n $(call shell-quote,$(package-target)) || { printf '%s\n' 'Cannot determine the Rust host. Set TARGET explicitly.' >&2; exit 2; }
	$(MAKE) build TARGET=$(call shell-quote,$(package-target))
	$(PYTHON) scripts/package.py archive \
		--version $(call shell-quote,$(package-version)) \
		--target $(call shell-quote,$(package-target)) \
		--binary $(call shell-quote,$(CARGO_TARGET_DIR)/$(package-target)/release/cntrace$(package-ext)) \
		--output $(call shell-quote,$(DIST_DIR))

release:
	$(PYTHON) scripts/tag.py --version=$(call shell-quote,$(VERSION))

release-check:
	$(PYTHON) scripts/tag.py --dry-run --version=$(call shell-quote,$(VERSION))

clean:
	$(CARGO) clean --target-dir $(call shell-quote,$(CARGO_TARGET_DIR))
	rm -f -- $(call shell-quote,$(DIST_DIR))/cntrace-*-linux-*.tar.gz \
		$(call shell-quote,$(DIST_DIR))/cntrace-*-macos-*.tar.gz \
		$(call shell-quote,$(DIST_DIR))/cntrace-*-windows-*.zip

help:
	@printf '%s\n' \
		'make build                         Build the release binary (optional TARGET)' \
		'make check                         Check formatting, lint, and run tests' \
		'make test                          Run Rust and release-tool tests' \
		'make package                       Package the host build (optional TARGET)' \
		'make release-check VERSION=$(package-version)   Check release prerequisites without writing refs' \
		'make release VERSION=$(package-version)         Push an annotated tag to trigger GitHub Release' \
		'make clean                         Remove the build directory and packaged archives'
