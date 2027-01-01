#!/bin/sh
# Row 3009: the planted project's own C# beside its conversion, with KARAN_REVIEWED_PROGRAM on
# (in a throwaway copy of HEAD only), on loopback and SQLite. About a minute on a warm build.
#   sh spikes/b2e/run.sh              exit 0 only when nothing is more lenient or different
#   B2E_WORK   folder to keep between runs (build cache); default a temp folder, removed at the end
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
if [ -n "${B2E_WORK:-}" ]; then
  mkdir -p "$B2E_WORK"
  work=$(cd "$B2E_WORK" && pwd)
else
  work=$(mktemp -d)
fi
cleanup() { [ -n "${B2E_WORK:-}" ] || rm -rf "$work"; }
trap cleanup EXIT
trap 'exit 130' INT TERM
export CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}" CARGO_NET_OFFLINE=true
export DOTNET_CLI_TELEMETRY_OPTOUT=1

rm -rf "$work/src" "$work/app" "$work/cs" "$work/out"
mkdir -p "$work/src"
git -C "$root" archive HEAD -- . ':(exclude)fixtures/heldout' | tar -x -C "$work/src"
ln -s "$root/.tools" "$work/src/.tools"
switch=$work/src/crates/conv-backend/src/csharp/rules/setup/program.rs
sed 's/^\(pub(in super::super) const KARAN_REVIEWED_PROGRAM: bool = \)false;/\1true;/' "$switch" >"$work/program.rs"
cp "$work/program.rs" "$switch"
grep -q 'const KARAN_REVIEWED_PROGRAM: bool = true;' "$switch" ||
  { echo "the switch was not found in $switch" >&2; exit 2; }
# cargo goes by file times: without this it reuses the build of another copy
find "$work/src/crates" -type f -exec touch {} +
(cd "$work/src" && CARGO_TARGET_DIR="$work/target" cargo build -q --offline -p conv-app) >"$work/build.log" 2>&1 ||
  { tail -30 "$work/build.log" >&2; exit 2; }

cp -R "$here/app" "$work/app"
cp -R "$here/app" "$work/cs"
dotnet build "$work/cs" -c Release -v q --source "$HOME/.nuget/packages" -o "$work/cs/out" >"$work/cs.log" 2>&1 ||
  { tail -30 "$work/cs.log" >&2; exit 2; }
# the converter's exit code is not 0 while routes are closed
"$work/target/debug/codeconverter" convert "$work/app" --out "$work/out" --no-llm >"$work/convert.log" 2>&1 || true
(cd "$work/out" && CARGO_TARGET_DIR="$work/target-new" cargo build -q --offline) >"$work/new.log" 2>&1 ||
  { tail -30 "$work/new.log" >&2; exit 2; }
grep 'Routes:' "$work/out/REPORT.md"
new=$(find "$work/target-new/debug" -maxdepth 1 -type f -perm +111 | head -1)
python3 -I "$here/judge.py" "$work" "$work/cs/out/app.dll" "$new"
