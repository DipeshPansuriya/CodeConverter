#!/bin/sh
# CI entry point. Stops at the first failing gate.
set -eu
cd "$(dirname "$0")/.."

deny=./.tools/bin/cargo-deny
if [ ! -x "$deny" ]; then
    echo "check.sh: FAILED: $deny is missing, so licences cannot be checked." >&2
    echo "Install: cargo install cargo-deny --version 0.22.3 --locked --root ./.tools" >&2
    exit 1
fi

cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked

"$deny" --locked check licenses bans sources

echo "check.sh: fmt, clippy, test and licence gate passed"
