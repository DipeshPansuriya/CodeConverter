#!/bin/sh
# Row 3025, set "users": RealWorld's login, registration and own-user change, its own
# handlers, EF and password hasher (host/) against the converted app with
# KARAN_REVIEWED_ACCOUNTS on in a throwaway copy, both over HTTP (users.py).
#   users.sh <sqlite|postgres|sqlserver> <work> [connection base of the server]
# Normally through ../run.sh with RW_SETS=users. USERS_TARGET: a warm cargo target.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
source=${RW_SOURCE:-$root/fixtures/cache/aspnetcore-realworld-example-app}
engine=$1
work=$(cd "$2" && pwd)
mkdir -p "$work/out" "$work/nuget" "$work/users-run-$engine"
export NUGET_PACKAGES="$work/nuget" DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1 TZ=UTC
export CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_TARGET_DIR="${USERS_TARGET:-$work/target-users}"
feed=${B2W_FEED:-$HOME/.nuget/packages}
fail() { tail -30 "$1"; exit 1; }

# the C# side
awk '/public static void AddJwt\(/{on=1} /public static void AddSerilogLogging/{on=0} on' \
  "$source/src/Conduit/ServicesExtensions.cs" >"$work/jwt.body"
grep -q HasRepeatedPattern "$work/jwt.body" || { echo "AddJwt was not found"; exit 2; }
{ sed -n '/^using /p' "$source/src/Conduit/ServicesExtensions.cs" |
    grep -E 'System|JwtBearer|IdentityModel|Infrastructure|Microsoft\.(AspNetCore\.(Http|Builder)|EntityFrameworkCore|Extensions)' | grep -v Serilog
  echo 'namespace Conduit; public static class JwtSetup {'; cat "$work/jwt.body"; echo '}'; } >"$work/Jwt.cs"
dotnet build "$here/host" -c Release -v q --source "$feed" --artifacts-path "$work/judge-users" \
  -p:RwConduit="$source/src/Conduit" -p:RwJwt="$work/Jwt.cs" >"$work/out/users-host.log" 2>&1 || fail "$work/out/users-host.log"

# the converted side: the switch on in a copy of the converter only
rm -rf "$work/users-conv" "$work/users-src-$engine" "$work/users-out-$engine"
mkdir -p "$work/users-conv"
cp -R "$root/Cargo.toml" "$root/Cargo.lock" "$root/crates" "$work/users-conv/"
[ ! -e "$root/.tools" ] || ln -s "$root/.tools" "$work/users-conv/.tools"
switch=$work/users-conv/crates/conv-backend/src/csharp/rules/accounts.rs
sed 's/^\(pub(super) const KARAN_REVIEWED_ACCOUNTS: bool = \)false;/\1true;/' "$switch" >"$work/accounts.rs"
cp "$work/accounts.rs" "$switch"
grep -q '^pub(super) const KARAN_REVIEWED_ACCOUNTS: bool = true;' "$switch" || { echo "the switch was not found"; exit 2; }
# SQL Server is judged with it among the opened databases, in the copy, until it is shipped so.
if [ "$engine" = sqlserver ]; then
  sed 's/^\(const OPEN_DIALECTS: &\[Dialect\] = &\[Dialect::Sqlite, Dialect::Postgres\)\];/\1, Dialect::SqlServer];/' \
    "$switch" >"$work/accounts.rs"
  cp "$work/accounts.rs" "$switch"
  grep -q '^const OPEN_DIALECTS.*Dialect::SqlServer' "$switch" || { echo "the databases were not found"; exit 2; }
fi
find "$work/users-conv/crates" -type f -exec touch {} +
(cd "$work/users-conv" && cargo build -q --offline -p conv-app) >"$work/out/users-conv.log" 2>&1 || fail "$work/out/users-conv.log"
cp -R "$source" "$work/users-src-$engine"
# PostgreSQL has no branch in the sample, so its calls are renamed. SQL Server has one:
# only the default provider changes, as a deployment would set it.
case $engine in
  postgres)
    grep -rl UseSqlite "$work/users-src-$engine" --include='*.cs' | while read -r f; do
      sed 's/UseSqlite/UseNpgsql/g' "$f" >"$f.new" && mv "$f.new" "$f"; done ;;
  sqlserver)
    f=$work/users-src-$engine/src/Conduit/ServicesExtensions.cs
    sed 's/?? "sqlite";/?? "sqlserver";/' "$f" >"$f.new" && mv "$f.new" "$f"
    grep -q '?? "sqlserver";' "$f" || { echo "the default provider was not found"; exit 2; } ;;
esac
"$CARGO_TARGET_DIR/debug/codeconverter" convert "$work/users-src-$engine" --out "$work/users-out-$engine" \
  --no-llm >"$work/out/users-convert-$engine.log" 2>&1 || true
grep -q "new project compiles" "$work/out/users-convert-$engine.log" || fail "$work/out/users-convert-$engine.log"
cargo build -q --offline --manifest-path "$work/users-out-$engine/Cargo.toml" >"$work/out/users-app-$engine.log" 2>&1 ||
  fail "$work/out/users-app-$engine.log"
name=$(sed -n 's/^name = "\(.*\)"/\1/p' "$work/users-out-$engine/Cargo.toml" | head -1)
cp "$CARGO_TARGET_DIR/debug/$name" "$work/users-app-$engine.bin"

if [ "$engine" = sqlite ]; then B2W_BASIS="$work/users-run-$engine"; else B2W_BASIS=$3; fi
export B2W_BASIS
python3 -I "$here/users.py" "$work/users-app-$engine.bin" "$work/judge-users/bin/host/release/host.dll" \
  "$work/users-run-$engine" "$engine"
