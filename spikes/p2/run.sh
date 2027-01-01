#!/bin/sh
# Row 3035 (PLAN-V2 P2): the real Python sample runs in the locked box and the
# converted app is compared with it, on one throw-away PostgreSQL database.
# The sample's code runs only in the box. Its own migrations make the tables.
# Use: spikes/p2/run.sh <converted app binary> [sample folder]
# Before: make spikes/p2/venv from requirements.in (the versions of the comparison).
set -eu
here=$(cd "$(dirname "$0")" && pwd)
converted=$1
sample=${2:-$here/../../fixtures/cache/fastapi-realworld-example-app}
work=$(mktemp -d /private/tmp/p2.XXXXXX)
outside=$(mktemp -d /private/tmp/p2out.XXXXXX)
echo made-up >"$outside/secret"
container=p2-$$
app= rust= guard=
cleanup() {
  [ -z "$guard" ] || kill "$guard" 2>/dev/null || true
  [ -z "$app" ] || kill "$app" 2>/dev/null || true
  [ -z "$rust" ] || kill "$rust" 2>/dev/null || true
  docker rm -f "$container" >/dev/null 2>&1 || true
  rm -rf "$work" "$outside"
}
trap cleanup EXIT
trap 'exit 1' INT TERM

# The interpreter and the packages are copied in: the box reads no home folder.
python=$(UV_PYTHON_DOWNLOADS=never uv python find --no-project 3.12)
python=$(dirname "$(dirname "$(realpath "$python")")")
cp -cR "$python" "$work/python"
"$work/python/bin/python3.12" -I -m venv --without-pip "$work/venv"
site=$work/venv/lib/python3.12/site-packages
cp -cR "$here/venv/lib/python3.12/site-packages/." "$site/"
cp "$here/pkg_resources.py" "$site/pkg_resources.py"
mkdir "$work/home" "$work/tmp" "$work/src"
(cd "$sample" && tar -cf - --exclude .git --exclude .env --exclude prod.env .) | tar -xf - -C "$work/src"

password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
key=$(od -An -N24 -tx1 /dev/urandom | tr -d ' \n')
POSTGRES_PASSWORD="$password" docker run -d --rm --pull never --name "$container" \
  --memory 1g --tmpfs /var/lib/postgresql/data:size=512m -e POSTGRES_PASSWORD -p 127.0.0.1:0:5432 \
  sha256:3950ad7c3148ca2175ef1b6c36c9efbf78957ae8fbe8b3a5d7c35af50500382f >/dev/null
dbport=$(docker port "$container" 5432 | head -1 | sed 's/.*://')
tries=0
until docker exec "$container" pg_isready -q -h 127.0.0.1; do
  tries=$((tries + 1))
  [ $tries -lt 60 ] || { echo "PostgreSQL did not start"; exit 1; }
  sleep 1
done
sql() { docker exec -i "$container" psql -q -v ON_ERROR_STOP=1 -h 127.0.0.1 -U postgres -d postgres "$@"; }
url=postgresql://postgres:$password@127.0.0.1:$dbport/postgres
appport=$("$work/python/bin/python3.12" -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')

# Runs its arguments in the box, with a fresh environment and size limits.
boxed() {
  ( cd "$work/src"
    ulimit -t 120; ulimit -f 204800; ulimit -n 256
    exec env -i PATH="$work/venv/bin:/usr/bin:/bin" HOME="$work/home" TMPDIR="$work/tmp" \
      PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1 LANG=en_US.UTF-8 \
      DATABASE_URL="$url" SECRET_KEY="$key" MAX_CONNECTION_COUNT=2 MIN_CONNECTION_COUNT=1 $extra \
      /usr/bin/sandbox-exec -D WORK="$work" -p "$profile" "$@" )
}
extra=
profile="$(cat "$here/box.sb")
(allow network-outbound (remote ip \"localhost:$dbport\"))"

# 1. The planted package: everything it tries must be refused.
cp "$here/planted.py" "$site/planted.py"
echo 'import planted' >"$site/planted.pth"
: >"$work/tmp/planted.txt"
extra="PLANT_REPORT=$work/tmp/planted.txt PLANT_HOME=$HOME PLANT_OUTSIDE=$outside PLANT_PORT=$appport"
boxed "$work/venv/bin/python" -c 'pass'
extra=
cat "$work/tmp/planted.txt"
rm "$site/planted.py" "$site/planted.pth"
[ "$(grep -c '^stopped ' "$work/tmp/planted.txt")" = 9 ] && [ ! -e "$outside/written" ] ||
  { echo "FAIL the box let something out; the sample is not run"; exit 1; }

# 2. The sample's own migrations, by its own tool.
boxed "$work/venv/bin/python" -m alembic upgrade head >"$work/migrate.log" 2>&1 ||
  { echo "FAIL migrations"; tail -30 "$work/migrate.log"; exit 1; }
echo "ok   migrations: $(sql -At -c "SELECT string_agg(tablename, ' ' ORDER BY tablename) FROM pg_tables WHERE schemaname='public'")"

# 3. The sample, started in the box.
profile="$profile
(allow network-bind (local ip \"localhost:$appport\"))
(allow network-inbound (local ip \"localhost:$appport\"))"
boxed "$work/venv/bin/python" -m uvicorn --host 127.0.0.1 --port "$appport" app.main:app \
  >"$work/app.log" 2>&1 &
app=$!
# Time and size of the work folder, watched from outside.
( n=0
  while [ $n -lt 300 ] && [ "$(du -sk "$work" | cut -f1)" -lt 2097152 ]; do sleep 2; n=$((n + 2)); done
  kill "$app" 2>/dev/null ) >/dev/null 2>&1 &
guard=$!
up() { # <port> <log>
  tries=0
  until curl -s -o /dev/null "http://127.0.0.1:$1/api/tags"; do
    tries=$((tries + 1))
    [ $tries -lt 100 ] || { echo "FAIL not started"; tail -30 "$2"; exit 1; }
    sleep 0.2
  done
}
up "$appport" "$work/app.log"
echo "ok   the sample answers in the box"

DATABASE_URL="$url" SECRET_KEY="$key" ADDR=127.0.0.1:0 "$converted" >"$work/rust.log" 2>&1 &
rust=$!
tries=0
until base=$(sed -n 's/^Listening on \(http:[^ ]*[0-9]\)\..*/\1/p' "$work/rust.log") && [ -n "$base" ]; do
  tries=$((tries + 1))
  [ $tries -lt 50 ] || { echo "FAIL the converted app did not start"; cat "$work/rust.log"; exit 1; }
  sleep 0.2
done

# 4. The same requests to both, on the same rows.
failed=0
ask() { SPIKE_KEY="$key" python3 -I "$here/ask.py" "http://127.0.0.1:$appport" "$base" "$1" || failed=1; }
ask empty
sql <"$here/seed.sql"
sql -c "INSERT INTO tags VALUES ('tag1'),('tag2'),(''),('ünï 日本 \"q\"'),(E'a\\nb\\u2028\\u007f</x>\\\\')"
ask unicode
ask login
sql -c "INSERT INTO tags SELECT 'many' || n FROM generate_series(1, 2000) n"
ask many
[ -z "${P2_LOG:-}" ] || cp "$work/app.log" "$P2_LOG"
exit $failed
