#!/bin/sh
# Row 3040: the converted FastAPI reads answer from a PostgreSQL database we
# fill ourselves. No Python of a project runs; no image is pulled.
# Use: spikes/p5/run.sh <codeconverter> <cargo target folder>
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
tool=$1
target=$2
here=$root/spikes/p5
work=$(mktemp -d "${TMPDIR:-/tmp}/p5.XXXXXX")
container=p5-$$
server=
cleanup() {
  [ -z "$server" ] || kill "$server" 2>/dev/null || true
  docker rm -f "$container" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT INT TERM

password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
POSTGRES_PASSWORD="$password" docker run -d --rm --pull never --name "$container" \
  --tmpfs /var/lib/postgresql/data -e POSTGRES_PASSWORD -p 127.0.0.1:0:5432 \
  sha256:3950ad7c3148ca2175ef1b6c36c9efbf78957ae8fbe8b3a5d7c35af50500382f >/dev/null
port=$(docker port "$container" 5432 | head -1 | sed 's/.*://')
tries=0
until docker exec "$container" pg_isready -q -h 127.0.0.1; do
  tries=$((tries + 1))
  [ $tries -lt 60 ] || { echo "PostgreSQL did not start"; exit 1; }
  sleep 1
done
sql() { docker exec -i "$container" psql -q -v ON_ERROR_STOP=1 -h 127.0.0.1 -U postgres "$@"; }
sql <"$here/seed.sql"

start() { # <source> <name> <database>
  "$tool" convert "$1" --out "$work/$2" --name "$2" --no-llm >"$work/$2.log" 2>&1 || true
  CARGO_TARGET_DIR="$target" cargo build --offline -q --manifest-path "$work/$2/Cargo.toml"
  [ -z "$server" ] || kill "$server" 2>/dev/null || true
  DATABASE_URL="postgresql://postgres:$password@127.0.0.1:$port/$3" ADDR=127.0.0.1:0 \
    "$target/debug/$2" >"$work/$2.server" 2>&1 &
  server=$!
  tries=0
  until base=$(sed -n 's/^Listening on \(http:[^ ]*[0-9]\)\..*/\1/p' "$work/$2.server") && [ -n "$base" ]; do
    tries=$((tries + 1))
    [ $tries -lt 50 ] || { echo "the server did not start"; exit 1; }
    sleep 0.2
  done
}
failed=0
ask() { python3 -I "$here/check.py" "$base" "$@" || failed=1; }

# The made-up key of this run; a converted app with a login does not start without it.
key=$(od -An -N24 -tx1 /dev/urandom | tr -d ' \n')
export SECRET_KEY="$key"
start "$root/fixtures/cache/fastapi-realworld-example-app" p5sample sample
ask /api/tags '{"tags":[]}' 200
sql -d sample -c "INSERT INTO tags VALUES ('tag1'),('tag2'),('tag3'),('tag4'),(''),('ünï 日本 \"q\"')"
ask /api/tags '{"tags":["tag1","tag2","tag3","tag4","","ünï 日本 \"q\""]}' 200 unordered
sql -d sample -c "INSERT INTO tags SELECT 'many' || n FROM generate_series(1, 2000) n"
count=$(curl -s "$base/api/tags" | python3 -I -c 'import json,sys; print(len(json.load(sys.stdin)["tags"]))' 2>/dev/null) || count=none
[ "$count" = 2006 ] && echo "ok   2006 tags" || { echo "FAIL tags: $count"; failed=1; }
ask /api/articles '' 501

# Row 3041: the login check, with tokens the test makes with a made-up key.
# With PYTHON_LOGIN_REVIEWED off the address is closed.
if grep -q 'mod py_login;' "$work/p5sample/src/main.rs"; then
  kill "$server" 2>/dev/null || true
  if SECRET_KEY= DATABASE_URL="postgresql://postgres:$password@127.0.0.1:$port/sample" ADDR=127.0.0.1:0 \
    "$target/debug/p5sample" >"$work/nokey.log" 2>&1; then
    echo "FAIL started without a secret"; failed=1
  elif grep -q 'SECRET_KEY is not set' "$work/nokey.log"; then
    echo "ok   no start without a secret"
  else
    echo "FAIL start: $(head -c 200 "$work/nokey.log")"; failed=1
  fi
  DATABASE_URL="postgresql://postgres:$password@127.0.0.1:$port/sample" ADDR=127.0.0.1:0 \
    "$target/debug/p5sample" >"$work/login.server" 2>&1 &
  server=$!
  tries=0
  until base=$(sed -n 's/^Listening on \(http:[^ ]*[0-9]\)\..*/\1/p' "$work/login.server") && [ -n "$base" ]; do
    tries=$((tries + 1))
    [ $tries -lt 50 ] || { echo "the server did not start"; exit 1; }
    sleep 0.2
  done
  SPIKE_KEY="$key" python3 -I "$here/login.py" "$base" || failed=1
  ! grep -rq "$key" "$work/p5sample/src" && echo "ok   the key is not in the output" || failed=1
else
  ask /api/user '' 501
fi

start "$root/fixtures/python/reads" p5reads planted
ask /items '{"names":[]}' 200
sql -d planted -c "INSERT INTO items (name, note, seen) VALUES ('b', NULL, NULL), ('a ü', '', '2020-01-02 08:34:05.000007+05:30'), ('', 'n', '2020-01-02 03:04:05+00')"
ask /items '{"names":["b","a ü",""]}' 200
ask /items/b '{"name":"b","note":null,"others":2,"seen":null}' 200
ask /items/a%20%C3%BC '{"name":"a ü","note":"","others":2,"seen":"2020-01-02T03:04:05.000007+00:00"}' 200
ask /items/nope '{"detail":"no such item"}' 404
ask "/items/x'%20OR%20'1'='1" '{"detail":"no such item"}' 404
sql -d planted -c "INSERT INTO items (name) VALUES (NULL)"
# Python: pydantic refuses None in the list and answers 500; here 501, said so.
ask /items '' 501

tables=$(sql -At -d planted -c "SELECT string_agg(tablename, ',') FROM pg_tables WHERE schemaname = 'public'")
[ "$tables" = items ] && echo "ok   no table made" || { echo "FAIL tables: $tables"; failed=1; }
exit $failed
