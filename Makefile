# Shortcuts for working on kit. `make check` is what CI runs.

.PHONY: check test fmt clippy snapshots demo screenshots install

check: fmt clippy test

fmt:
	cargo fmt --check

clippy:
	cargo clippy --all-targets -- -D warnings

test:
	cargo test

# Accept changed UI snapshots; read `git diff src/snapshots` afterwards.
snapshots:
	INSTA_UPDATE=always cargo test

demo:
	cargo run -- --demo

screenshots:
	cargo test screenshots -- --ignored
	python3 docs/render_screenshots.py

install:
	cargo install --path .
