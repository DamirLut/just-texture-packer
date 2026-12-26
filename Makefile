# The frequent commands of the two workspaces: the CLI here, the GUI in gui/.
# `make` alone lists them.

GUI := --manifest-path gui/Cargo.toml

.PHONY: help fetch build build-gui test test-gui lint check run run-gui clean

help:
	@echo 'build       release build of the CLI'
	@echo 'build-gui   release build of jtp-gui, fetching Raven first'
	@echo 'test        tests of the CLI: units, pipeline, the parity corpus'
	@echo 'test-gui    the window test of jtp-gui, needs a display'
	@echo 'lint        fmt --check and clippy -D warnings, both crates'
	@echo 'check       lint, test and test-gui: what CI runs'
	@echo 'run         jtp with ARGS, e.g. make run ARGS="pack ./assets"'
	@echo 'run-gui     jtp-gui with ARGS, e.g. make run-gui ARGS="./assets"'
	@echo 'fetch       the Raven library into target/raven'
	@echo 'clean       the build folders of both crates'

fetch:
	scripts/fetch-raven.sh

build:
	cargo build --release

build-gui: fetch
	cargo build --release $(GUI)

test:
	cargo test

test-gui: fetch
	cargo test $(GUI)

lint:
	cargo fmt --check
	cargo clippy --all-targets -- -D warnings
	cargo fmt --check $(GUI)
	cargo clippy $(GUI) --all-targets -- -D warnings

check: lint test test-gui

run:
	cargo run --release -- $(ARGS)

run-gui: fetch
	cargo run --release $(GUI) -- $(ARGS)

clean:
	cargo clean
	cargo clean $(GUI)
