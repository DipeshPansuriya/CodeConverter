#!/bin/sh
# Row 2994: class hierarchies, judged by what they print. .NET runs app/; the converted
# classes run the same cases from a driver. Per case: same / different / not built.
# Packages come from this Mac's NuGet folder only; the app needs none.
#   ./run.sh             check the committed .NET output, then judge the converted app
#   ./run.sh expected    write expected.tsv anew
# B2C_WORK (default: a new temporary folder) holds everything built.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work=${B2C_WORK:-$(mktemp -d)}
mkdir -p "$work/nuget"
export NUGET_PACKAGES="$work/nuget" DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1
dotnet build "$here/app" -c Release -v q --source "${B2C_FEED:-$HOME/.nuget/packages}" \
  --artifacts-path "$work/dotnet" >"$work/dotnet.log" 2>&1 || { cat "$work/dotnet.log"; exit 1; }
dotnet "$work/dotnet/bin/app/release/app.dll" >"$work/dotnet.tsv"
if [ "${1:-}" = expected ]; then cp "$work/dotnet.tsv" "$here/expected.tsv"; exit 0; fi
diff "$here/expected.tsv" "$work/dotnet.tsv" || { echo "the .NET output changed"; exit 1; }

rm -rf "$work/source" "$work/converted"
mkdir -p "$work/source"
# The tool takes web projects; the classes are read the same.
sed "s/\"Microsoft.NET.Sdk\"/\"Microsoft.NET.Sdk.Web\"/" "$here/app/app.csproj" >"$work/source/app.csproj"
cp "$here/app/Classes.cs" "$work/source/"
cargo run -q --offline --manifest-path "$root/Cargo.toml" -p conv-app -- \
  convert "$work/source" --out "$work/converted" --no-llm >"$work/convert.log" 2>&1 || true
grep -q "new project compiles" "$work/convert.log" || { cat "$work/convert.log"; exit 1; }
# The rules translate no `new T(..)` of a class with a constructor, so rust_main.rs
# does what Cases.cs does, on the converted classes. The template's `main` gives way.
{
  sed '/^const CONV_PORT/,$d' "$work/converted/src/main.rs"
  cat "$here/rust_main.rs"
} >"$work/main.rs"
cp "$work/main.rs" "$work/converted/src/main.rs"
cargo build -q --offline --manifest-path "$work/converted/Cargo.toml" >"$work/build.log" 2>&1 ||
  { cat "$work/build.log"; exit 1; }
cargo run -q --offline --manifest-path "$work/converted/Cargo.toml" >"$work/rust.tsv"
awk -F'\t' 'NR==FNR { said[$1] = $2; next }
  { if (said[$1] == $2) same++; else if (said[$1] == "not built") { missing++; print "not built: " $1 }
    else { different++; print "different: " $1 " .NET [" $2 "] Rust [" said[$1] "]" } }
  END { printf "same %d, different %d, not built %d, of %d\n", same, different, missing, NR - FNR }' \
  "$work/rust.tsv" "$here/expected.tsv"
