#!/bin/sh
# Row 3024 (M3): a caller that hangs up, on SQLite and on a throwaway PostgreSQL. SQL Server
# has the same case in probe.sh. No image is pulled here.
#   ./hangup.sh               both
#   ./hangup.sh sqlite        only the one named
# Row 3030: B2SQL_TEST=db_time_limit runs the `Command Timeout` probe instead.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/b2sql-hangup.XXXXXX")
container=b2sql-hangup-pg-$$
started=

cleanup() {
  [ -z "$started" ] || docker rm -f -v "$container" >/dev/null
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

run() {
  cargo test -q --offline --manifest-path "$here/../../Cargo.toml" -p conv-backend --lib -- \
    --ignored --nocapture "${B2SQL_TEST:-db_hang_up}_on_$1"
}

postgres() {
  password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
  POSTGRES_PASSWORD="$password" docker run -d --pull never --name "$container" \
    --tmpfs /var/lib/postgresql/data -e POSTGRES_PASSWORD -p 127.0.0.1:0:5432 \
    sha256:3950ad7c3148ca2175ef1b6c36c9efbf78957ae8fbe8b3a5d7c35af50500382f >/dev/null
  started=1
  tries=0
  until docker exec "$container" pg_isready -q -h 127.0.0.1; do
    tries=$((tries + 1))
    [ $tries -lt 60 ] || { echo "PostgreSQL did not start" >&2; exit 1; }
    sleep 1
  done
  port=$(docker port "$container" 5432 | head -1 | sed 's/.*://')
  CONV_TEST_DB="Host=127.0.0.1;Port=$port;Username=postgres;Password=$password" run postgresql
}

fail=0
: >"$work/probe.db"
[ $# -gt 0 ] || set -- sqlite postgresql
for engine in "$@"; do
  echo "== $engine"
  case $engine in
    sqlite) CONV_TEST_DB="Data Source=$work/probe.db" run sqlite || fail=1 ;;
    postgresql) postgres || fail=1 ;;
    *) echo "unknown engine: $engine" >&2; exit 2 ;;
  esac
done
exit $fail
