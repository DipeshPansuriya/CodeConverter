#!/bin/sh
# Use: spikes/p2/cycle.sh <test copy of the repository>: converts the sample
# with the login switch on in that copy only, builds it, and runs run.sh.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
copy=$1
cp -R "$repo/crates/conv-backend/src/python" "$copy/crates/conv-backend/src/"
sed -i '' 's/PYTHON_LOGIN_REVIEWED: bool = false/PYTHON_LOGIN_REVIEWED: bool = true/' \
  "$copy/crates/conv-backend/src/python/rustgen/login.rs"
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_PROFILE_TEST_OPT_LEVEL=1 CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=3
cd "$copy"
cargo build -q -p conv-app >/dev/null 2>&1
rm -rf out
./target/debug/codeconverter convert fixtures/cache/fastapi-realworld-example-app --out "$copy/out" --name p2sample --no-llm >/dev/null 2>&1 || true
CARGO_TARGET_DIR="$copy/target" cargo build --offline -q --manifest-path out/Cargo.toml 2>&1 | grep -A20 '^error' || true
P2_LOG="$copy/app.log" "$here/run.sh" "$copy/target/debug/p2sample" >"$copy/compare.txt" 2>&1 || true
grep -v '^stopped\|^closed' "$copy/compare.txt" | sed "s/{'content-type': 'application\/json', 'content-length': '[0-9]*'}/H/g" | cut -c1-330
