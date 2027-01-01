#!/bin/sh
# Row 2988: converts RealWorld with KARAN_REVIEWED_SAVING on (in a throwaway copy of HEAD only),
# builds the new app and runs the live checks of cases.json against it on loopback and SQLite.
# Row 3025: the copy has KARAN_REVIEWED_ACCOUNTS on too, and accounts.py runs after them (on
# SQLite, with no group named or the group "accounts").
#   sh spikes/b2live/run.sh [group ...]      exit 0 only when every check is as expected
#   B2LIVE_ENGINE=sqlserver  (row 3024) on spikes/b2sql's throwaway SQL Server: in the copies only,
#                RealWorld's default database is SQL Server and that dialect is opened for writing. Groups
#                writes, tokens and ownership know this engine.
#   B2LIVE_REV   commit to test, default HEAD
#   B2LIVE_WORK  folder to keep between runs (build cache); default a temp folder, removed at the end
#   RW_SOURCE    the RealWorld folder; read only, copied, never built or run
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
source=${RW_SOURCE:-$root/fixtures/cache/aspnetcore-realworld-example-app}
rev=${B2LIVE_REV:-HEAD}
if [ -n "${B2LIVE_WORK:-}" ]; then
  work=$B2LIVE_WORK
  mkdir -p "$work"
  work=$(cd "$work" && pwd)
else
  work=$(mktemp -d)
fi
server=
cleanup() {
  [ -z "$server" ] || "$here/../b2sql/db.sh" stop
  [ -n "${B2LIVE_WORK:-}" ] || rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM
export CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"

rm -rf "$work/src" "$work/rw" "$work/out" "$work/run"
mkdir -p "$work/src" "$work/run"
git -C "$root" archive "$rev" -- . ':(exclude)fixtures/heldout' | tar -x -C "$work/src"
ln -s "$root/.tools" "$work/src/.tools"
ln -s "$root/fixtures/cache" "$work/src/fixtures/cache"
saving=$work/src/crates/conv-backend/src/csharp/rules/saving.rs
sed 's/^\(pub(super) const KARAN_REVIEWED_SAVING: bool = \)false;/\1true;/' "$saving" >"$work/saving.rs"
cp "$work/saving.rs" "$saving"
grep -q '^pub(super) const KARAN_REVIEWED_SAVING: bool = true;' "$saving" ||
  { echo "the switch was not found in $saving" >&2; exit 2; }
accounts=$work/src/crates/conv-backend/src/csharp/rules/accounts.rs
sed 's/^\(pub(super) const KARAN_REVIEWED_ACCOUNTS: bool = \)false;/\1true;/' "$accounts" >"$work/accounts.rs"
cp "$work/accounts.rs" "$accounts"
grep -q '^pub(super) const KARAN_REVIEWED_ACCOUNTS: bool = true;' "$accounts" ||
  { echo "the switch was not found in $accounts" >&2; exit 2; }
if [ "${B2LIVE_ENGINE:-}" = sqlserver ]; then
  sed 's/^\(const OPEN_DIALECTS: &\[Dialect\] = &\[Dialect::Sqlite, Dialect::Postgres\)\];/\1, Dialect::SqlServer];/' \
    "$saving" >"$work/saving.rs"
  cp "$work/saving.rs" "$saving"
  grep -q '^const OPEN_DIALECTS.*Dialect::SqlServer' "$saving" ||
    { echo "the dialect list was not found in $saving" >&2; exit 2; }
fi
# cargo goes by file times: without this it reuses the build of another copy
find "$work/src/crates" -type f -exec touch {} +

echo "building the converter ($(git -C "$root" rev-parse --short "$rev"), switch on in the copy)"
(cd "$work/src" && CARGO_TARGET_DIR="$work/target" cargo build -q --offline -p conv-app) >"$work/build.log" 2>&1 ||
  { tail -30 "$work/build.log" >&2; exit 2; }
cp -R "$source/." "$work/rw"
if [ "${B2LIVE_ENGINE:-}" = sqlserver ]; then
  # the app has both databases itself: the copy's own default is turned to SQL Server
  chooses=$work/rw/src/Conduit/ServicesExtensions.cs
  sed 's/?? "sqlite";/?? "sqlserver";/' "$chooses" >"$work/chooses.cs"
  cp "$work/chooses.cs" "$chooses"
  grep -q '?? "sqlserver";' "$chooses" || { echo "the default was not found in $chooses" >&2; exit 2; }
fi
# the converter's exit code is not 0 while routes are closed
CARGO_NET_OFFLINE=true CARGO_TARGET_DIR="$work/target" "$work/target/debug/codeconverter" \
  convert "$work/rw" --out "$work/out" --no-llm >"$work/convert.log" 2>&1 || true
grep -q "new project compiles" "$work/convert.log" || { tail -30 "$work/convert.log" >&2; exit 2; }
grep '^Routes:' "$work/convert.log"
echo "building the new app"
CARGO_TARGET_DIR="$work/apptarget" cargo build -q --offline --manifest-path "$work/out/Cargo.toml" >"$work/build-app.log" 2>&1 ||
  { tail -30 "$work/build-app.log" >&2; exit 2; }
if [ "${B2LIVE_ENGINE:-}" = sqlserver ]; then
  envfile=$("$here/../b2sql/db.sh" start)
  server=1
  . "$envfile"
  export B2SQL_CONNECTION
fi
name=$(sed -n 's/^name = "\(.*\)"/\1/p' "$work/out/Cargo.toml" | head -1)
app=$work/apptarget/debug/$name
groups=
accounts=
for group in "$@"; do
  if [ "$group" = accounts ]; then accounts=1; else groups="$groups $group"; fi
done
[ $# -gt 0 ] || accounts=1
[ "${B2LIVE_ENGINE:-sqlite}" = sqlite ] || accounts=
status=0
if [ $# -eq 0 ] || [ -n "$groups" ]; then
  # group names have no spaces
  python3 -I "$here/live.py" "$app" "$work/run" $groups || status=1
fi
if [ -n "$accounts" ]; then
  python3 -I "$here/accounts.py" "$app" "$work/run" || status=1
fi
exit $status
