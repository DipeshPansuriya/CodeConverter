#!/bin/sh
# Row 3004: every judge that has a SQL Server side, in one go, from a throwaway copy of HEAD
# with KARAN_REVIEWED_SAVING on (in the copy only). One SQL Server at a time: each judge starts
# its own with db.sh and stops it. The image is never pulled here.
#   ./all.sh            all three: b2q (reads), b2w (saves), b2wo (what EF does in one save)
#   ./all.sh b2w        only the ones named
#   B2SQL_TARGET        a warm cargo target folder to clone instead of building from nothing
# The copy and its build are removed at the end; logs and outputs stay in the printed folder.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
keep=$(mktemp -d "${TMPDIR:-/tmp}/b2sql-results.XXXXXX")
copy=$(mktemp -d "${TMPDIR:-/tmp}/b2sql-copy.XXXXXX")
trap 'rm -rf "$copy"' EXIT
trap 'exit 130' INT TERM

mkdir "$copy/src"
[ -z "${B2SQL_TARGET:-}" ] || cp -cR "$B2SQL_TARGET" "$copy/target"
git -C "$root" archive HEAD | tar -x -C "$copy/src"
[ ! -d "$root/.tools" ] || cp -R "$root/.tools" "$copy/src/.tools"
# `git archive` gives old times: cargo would take an older build for these files.
find "$copy/src/crates" -type f -exec touch {} +
saving=$copy/src/crates/conv-backend/src/csharp/rules/saving.rs
sed 's/^\(pub(super) const KARAN_REVIEWED_SAVING: bool = \)false;/\1true;/' "$saving" >"$copy/saving.rs"
cp "$copy/saving.rs" "$saving"
grep -q '^pub(super) const KARAN_REVIEWED_SAVING: bool = true;' "$saving" ||
  { echo "the switch was not found in $saving" >&2; exit 2; }

export CARGO_TARGET_DIR="$copy/target" CARGO_NET_OFFLINE=true
fail=0
for judge in ${*:-b2q b2w b2wo}; do
  case $judge in
    b2q) set_to="B2Q_ENGINES=sqlserver B2Q_WORK=$keep/b2q" ;;
    b2w) set_to="B2W_ENGINES=sqlserver B2W_WORK=$keep/b2w" ;;
    b2wo) set_to="B2W_ENGINES=sqlserver B2W_WORK=$keep/b2wo" ;;
    *) echo "unknown judge: $judge" >&2; exit 2 ;;
  esac
  mkdir -p "$keep/$judge"
  # shellcheck disable=SC2086
  env $set_to sh "$copy/src/spikes/$judge/run.sh" >"$keep/$judge.log" 2>&1 || fail=1
  echo "== $judge"
  grep -E 'same as|DIFFERENT|CHANGED|cases|no committed' "$keep/$judge.log" || tail -20 "$keep/$judge.log"
done
echo "logs and outputs: $keep"
exit $fail
