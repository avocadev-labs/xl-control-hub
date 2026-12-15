#!/bin/zsh
# Local gate: format, lint (warnings are errors), tests, release build. Exits nonzero on failure.
set -euo pipefail
cd "$(dirname "$0")/.."

step() { echo "check: $1"; }

step "format";  cargo fmt --all --check
step "lint";    cargo clippy --workspace --all-targets --quiet -- -D warnings
step "tests"
if ! out=$(cargo test --workspace --quiet 2>&1); then
  echo "$out" | tail -n 40
  exit 1
fi
echo "$out" | grep -c "test result: ok" | xargs -I{} echo "check: {} test binaries passed"
step "build";   cargo build --release --workspace --quiet
echo "check: OK"
