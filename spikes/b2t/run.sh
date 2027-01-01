#!/bin/sh
# Cross-check of the converted token writer and password hasher with .NET.
#   sh spikes/b2t/run.sh <converted RealWorld, both switches on> <empty work folder>
# Offline: packages from this Mac's NuGet folder and cargo cache.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
OUT=$1
WORK=$2
mkdir -p "$WORK/judge" "$WORK/app"
cp "$HERE/judge/App.csproj" "$HERE/judge/Program.cs" "$WORK/judge/"
dotnet build "$WORK/judge/App.csproj" -c Release -o "$WORK/judge/bin-out" \
  --source "$HOME/.nuget/packages" -v q --nologo >"$WORK/judge.log" 2>&1 || { cat "$WORK/judge.log"; exit 1; }
(cd "$OUT" && tar -cf - --exclude target .) | (cd "$WORK/app" && tar -xf -)
cp "$HERE/probe.rs" "$WORK/app/src/probe.rs"
python3 -I - "$WORK/app/src" <<'PY'
import sys, pathlib
src = pathlib.Path(sys.argv[1])
main = (src / "main.rs").read_text()
start = "async fn main() -> Result<(), Box<dyn std::error::Error>> {\n"
assert start in main
main = main.replace(start, start + '    if std::env::args().nth(1).as_deref() == Some("probe") {\n        return probe::run().await;\n    }\n')
(src / "main.rs").write_text(main.replace("pub mod src;\n", "mod probe;\npub mod src;\n"))
routes = src / "conv_routes.rs"
routes.write_text(routes.read_text() + """
pub fn conv_probe_read(token: &str, now_ms: i64) -> Option<crate::conv_auth::Principal> {
    let header = format!("Bearer {token}");
    crate::conv_auth::identify(conv_login_options(), &[header.as_bytes()], now_ms)
}
""")
PY
cargo build --offline --release -q --manifest-path "$WORK/app/Cargo.toml" >"$WORK/app.log" 2>&1 || { grep -m20 -A8 '^error' "$WORK/app.log"; exit 1; }
NAME=$(sed -n 's/^name = "\(.*\)"/\1/p' "$WORK/app/Cargo.toml" | head -1)
python3 -I "$HERE/cross.py" "${CARGO_TARGET_DIR:-$WORK/app/target}/release/$NAME" "$WORK/judge/bin-out/App.dll"
