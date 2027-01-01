#!/bin/sh
# Row 2987: validators and setter binding against .NET with FluentValidation 12.2.0,
# the same bodies through both. No server, no network: packages from the NuGet folder.
# B2V_WORK (default: a new temporary folder) holds everything built.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work=${B2V_WORK:-$(mktemp -d)}
mkdir -p "$work/nuget"
export NUGET_PACKAGES="$work/nuget" CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1
feed=${B2V_FEED:-$HOME/.nuget/packages}

dotnet build "$here/judge" -c Release -v q --source "$feed" --artifacts-path "$work/judge" \
  >"$work/judge.log" 2>&1 || { cat "$work/judge.log"; exit 1; }
rm -rf "$work/converted"
cargo run -q --offline --manifest-path "$root/Cargo.toml" -p conv-app -- \
  convert "$here/app" --out "$work/converted" --no-llm >"$work/convert.log" 2>&1 || true
grep -q "new project compiles" "$work/convert.log" || { cat "$work/convert.log"; exit 1; }
main="$work/converted/src/main.rs"
# The converted main is dropped; its modules stay.
sed '/^const CONV_PORT/,$d' "$main" >"$work/main.head"
{ cat "$work/main.head"; echo 'use crate::Models as src_models;'; cat "$here/rust_main.rs"; } >"$main"
cargo build -q --offline --message-format=short --manifest-path "$work/converted/Cargo.toml" \
  >"$work/build.log" 2>&1 || { grep -E 'error' "$work/build.log" | head -20; exit 1; }

python3 -I "$here/cases.py" >"$work/cases.tsv"
dotnet "$work/judge/bin/judge/release/judge.dll" <"$work/cases.tsv" >"$work/dotnet.txt"
"$CARGO_TARGET_DIR"/debug/converted <"$work/cases.tsv" >"$work/rust.txt"
python3 -I "$here/compare.py" "$work/cases.tsv" "$work/dotnet.txt" "$work/rust.txt"
