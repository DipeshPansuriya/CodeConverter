#!/bin/sh
# Row 2935: the converted RealWorld GET /api/tags against an EF Core judge with default settings,
# then the same converted copy with the proposed database settings (trial.py).
#   ./run.sh            rows 1000 and 100000; 1, 10, 60, 200 calls at once; SQLite and PostgreSQL
#   ./run.sh million    the same on 1000000 rows (long; a memory guard stops a server)
#   ./run.sh follow     two follows at once, as is and from one start point; then under a held lock
# B2_WORK keeps builds between runs (default: a new temporary folder, removed at the end).
# B2_ENGINES "sqlite postgres", B2_ROWS, B2_CALLS (first is the cold burst), B2_SIDES "ef before trial".
# RealWorld is converted from a copy and never built or run. Nothing is downloaded.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
mode=${1:-normal}
own=
[ -n "${B2_WORK:-}" ] || own=1
work=${B2_WORK:-$(mktemp -d)}
mkdir -p "$work/out" "$work/nuget" "$work/db"
export NUGET_PACKAGES="$work/nuget" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}" CARGO_TARGET_DIR="$work/target"
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1 TZ=UTC
feed=${B2_FEED:-$HOME/.nuget/packages}
source=${RW_SOURCE:-$root/fixtures/cache/aspnetcore-realworld-example-app}
engines=${B2_ENGINES:-sqlite postgres}
sides=${B2_SIDES:-ef before trial}
calls=${B2_CALLS:-60,1,10,60,200}
rows_list=${B2_ROWS:-1000 100000}
[ "$mode" != million ] || rows_list=1000000
port=${B2_PORT:-18735}
container=
cleanup() {
  [ -z "$container" ] || docker rm -f "$container" >/dev/null; container=
  [ -z "$own" ] || rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 130' INT TERM
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }

converter() {
  [ -x "$work/codeconverter" ] && return 0
  CARGO_TARGET_DIR="${B2_CONVERTER_TARGET:-$work/target}" cargo build -q --offline \
    --manifest-path "${B2_TREE:-$root}/Cargo.toml" -p conv-app >"$work/out/converter.log" 2>&1 ||
    { cat "$work/out/converter.log"; exit 1; }
  cp "${B2_CONVERTER_TARGET:-$work/target}/debug/codeconverter" "$work/codeconverter"
}

# $1 engine: converted copy in $work/conv-$1
convert() {
  [ -d "$work/conv-$1" ] && return 0
  converter
  rm -rf "$work/src-$1" && cp -R "$source" "$work/src-$1"
  if [ "$1" = postgres ]; then
    grep -rl UseSqlite "$work/src-$1" --include='*.cs' | while read -r f; do
      sed 's/UseSqlite/UseNpgsql/g' "$f" >"$f.new" && mv "$f.new" "$f"; done
  fi
  "$work/codeconverter" convert "$work/src-$1" --out "$work/conv-$1" --no-llm >"$work/out/convert-$1.log" 2>&1 || true
  grep -q "new project compiles" "$work/out/convert-$1.log" || { cat "$work/out/convert-$1.log"; exit 1; }
}

# $1 project folder, $2 binary to write
release() {
  # The copies share a package name and a target folder: newer files, or cargo keeps the last build.
  find "$1/src" -name '*.rs' -exec touch {} +
  cargo build -q --release --offline --message-format=short --manifest-path "$1/Cargo.toml" \
    >"$work/out/build.log" 2>&1 || { cat "$work/out/build.log"; exit 1; }
  name=$(sed -n 's/^name = "\(.*\)"/\1/p' "$1/Cargo.toml" | head -1)
  cp "$work/target/release/$name" "$2"
}

# $1 engine, $2 before|trial
server() {
  [ -x "$work/$1-$2.bin" ] && return 0
  convert "$1"
  rm -rf "$work/p-$1-$2" && cp -R "$work/conv-$1" "$work/p-$1-$2"
  if [ "$2" = trial ]; then python3 -I "$here/trial.py" "$work/p-$1-$2/src/conv_db.rs" trial; fi
  python3 -I "$here/trial.py" "$work/p-$1-$2/src/conv_db.rs" trace
  release "$work/p-$1-$2" "$work/$1-$2.bin"
}

start_postgres() {
  [ -z "$container" ] || return 0
  password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
  container="row2935-pg-$$"
  POSTGRES_PASSWORD="$password" docker run -d --rm --pull never --name "$container" --cpus "${B2_DB_CPUS:-2}" \
    --tmpfs /var/lib/postgresql/data -e POSTGRES_PASSWORD -p 127.0.0.1:0:5432 \
    sha256:3950ad7c3148ca2175ef1b6c36c9efbf78957ae8fbe8b3a5d7c35af50500382f >/dev/null
  pgport=$(docker port "$container" 5432 | head -1 | sed 's/.*://')
  tries=0; until docker exec "$container" pg_isready -q -h 127.0.0.1; do
    tries=$((tries+1)); [ $tries -lt 60 ] || { echo "PostgreSQL did not start"; exit 1; }; sleep 1; done
  pg="Host=127.0.0.1;Port=$pgport;Username=postgres;Password=$password"
}

judge_build() {
  dotnet build "$here/judge" -c Release -v q --source "$feed" --artifacts-path "$work/judge" \
    >"$work/out/judge.log" 2>&1 || { cat "$work/out/judge.log"; exit 1; }
  judge="$work/judge/bin/judge/release/judge.dll"
}

load() {
  judge_build
  dotnet "$judge" defaults
  memory=$(( $(sysctl -n hw.memsize) / 1048576 ))
  guard=${B2_RSS_MB:-$((memory / 4))}
  echo "machine: $(sysctl -n hw.ncpu) cores, $memory MB, load$(uptime | sed 's/.*load averages*://'); memory guard $guard MB"
  for engine in $engines; do
    for side in $sides; do [ $side = ef ] || server $engine $side; done
    [ $engine = sqlite ] || start_postgres
    for rows in $rows_list; do
      if [ $engine = sqlite ]; then cs="Data Source=$work/db/tags-$rows.db"; else cs="$pg;Database=tags_$rows"; fi
      if [ $engine = postgres ] || [ ! -f "$work/db/tags-$rows.db" ]; then
        B2_ENGINE=$engine B2_CS="$cs" dotnet "$judge" seed "$rows"
      fi
      for side in $sides; do
        label="$engine	$rows	$side"
        if [ $side = ef ]; then
          B2_ENGINE=$engine B2_CS="$cs" ASPNETCORE_URLS="http://127.0.0.1:$port" \
            python3 -I "$here/load.py" "$label" $port $guard $calls "$work/out/$engine-$rows-$side.log" -- dotnet "$judge"
        else
          # RealWorld chooses by the word "sqlite", which the copy keeps after UseSqlite became UseNpgsql.
          ConnectionStrings__Conduit="$cs" Database__Provider=sqlite ADDR="127.0.0.1:$port" \
            python3 -I "$here/load.py" "$label" $port $guard $calls "$work/out/$engine-$rows-$side.log" -- "$work/$engine-$side.bin"
          # The causes, from the server's own log.
          { grep -o 'CONVDB [A-Za-z]*' "$work/out/$engine-$rows-$side.log" || true; } | sort | uniq -c |
            sed "s/^/  causes $engine $rows $side: /"
          { grep -o 'acquired_after_secs=[0-9.]*' "$work/out/$engine-$rows-$side.log" || true; } | cut -d= -f2 | sort -n |
            awk -v l="  pool waits over 2 s, $engine $rows $side" '{ n++; top = $1 } END { if (n) printf "%s: %d, longest %.1f s\n", l, n, top }'
        fi
      done
    done
  done
}

follow() {
  rw="$root/spikes/b2wr/rw2966"
  rm -rf "$work/judge-follow" && cp -R "$rw/judge" "$work/judge-follow" && rm -rf "$work/judge-follow/bin" "$work/judge-follow/obj"
  for engine in $engines; do
    convert $engine
    out="$work/follow-$engine"
    rm -rf "$out" "$work/jf-$engine" && cp -R "$work/conv-$engine" "$out" && cp -R "$work/judge-follow" "$work/jf-$engine"
    sed '/^const CONV_PORT/,$d' "$out/src/main.rs" >"$work/main.head"
    { cat "$work/main.head"; grep -v ConduitWrites "$rw/../rust_main.rs"; cat "$rw/driver.rs"; } >"$out/src/main.rs"
    python3 -I "$here/gate.py" "$work/jf-$engine" "$out" "$out/src/main.rs"
    python3 -I "$here/trial.py" "$out/src/conv_db.rs" trace
    rm -rf "$work/out-trial-$engine" && cp -R "$out" "$work/out-trial-$engine"
    # The trial copy: the proposal under the same driver.
    cp "$work/conv-$engine/src/conv_db.rs" "$work/out-trial-$engine/src/conv_db.rs"
    python3 -I "$here/trial.py" "$work/out-trial-$engine/src/conv_db.rs" trial
    python3 -I "$here/trial.py" "$work/out-trial-$engine/src/conv_db.rs" trace
    python3 -I -c 'import sys,pathlib
p=pathlib.Path(sys.argv[1]); a="        if order.is_empty() {\n            return Ok(0);\n        }\n"
p.write_text(p.read_text().replace(a, a+"        crate::b2_gate();\n",1))' "$work/out-trial-$engine/src/conv_db.rs"
    release "$out" "$work/follow-$engine.bin"
    release "$work/out-trial-$engine" "$work/follow-$engine-trial.bin"
    dotnet build "$work/jf-$engine" -c Release -v q --source "$feed" --artifacts-path "$work/jfb-$engine" \
      >"$work/out/judge-follow.log" 2>&1 || { cat "$work/out/judge-follow.log"; exit 1; }
    judge=$(find "$work/jfb-$engine/bin" -name '*.dll' -path '*release/*' ! -name 'Microsoft*' ! -name 'Npgsql*' ! -name 'SQLite*' | head -1)
    db="$work/db/follow-$engine"; rm -rf "$db"; mkdir -p "$db"
    if [ $engine = sqlite ]; then basis="$db"; serial=1; address="Data Source=$db/race.db;Pooling=False"
    else start_postgres; basis="$pg"; serial=; address="$pg;Database=race;Pooling=false"; fi
    grep -E '^fol-(same-user|two-users)' "$rw/follow-races.tsv" >"$work/races.tsv"
    for gate in 0 1; do
      export B2_GATE=$gate RW_CASES=follow-cases.tsv RW_PAYLOADS="$rw/payloads.json" B2W_HERE="$rw"
      echo "--- $engine follow twice, start point shared: $gate"
      dotnet "$judge" race $engine "$basis" "$work/races.tsv" "$work/out/race-ef" bare 2>"$work/out/ef-$engine-$gate.err"
      sed "s/^/EF         /" "$work/out/race-ef" | grep -v 'favourites left'
      { grep -o 'EFDB .*' "$work/out/ef-$engine-$gate.err" || true; } | sort | uniq -c
      for side in "" -trial; do
        dotnet "$judge" race $engine "$basis" /dev/null /dev/null
        ( cd "$work" && ConnectionStrings__Conduit="$address" RW_SERIALIZABLE="$serial" \
            limit 120 "$work/follow-$engine$side.bin" race bare "$work/races.tsv" 2>"$work/out/conv-$engine-$gate$side.err" ) |
          sed "s/^/converted$side /"
        { grep -o 'CONVDB .*' "$work/out/conv-$engine-$gate$side.err" || true; } |
          sed 's/.*\(code: *[0-9]*\), *message: *\("[^"]*"\).*/\1 \2/' | cut -c1-140 | sort | uniq -c
      done
    done
    unset B2_GATE
    if [ $engine = sqlite ]; then locked_sqlite; else locked_postgres; fi
  done
}

# One follow while another program holds the write lock for B2_HOLD seconds.
one() {
  label=$1; shift
  began=$(python3 -I -c 'import time;print(time.time())')
  said=$("$@" 2>"$work/out/one.err" | tr '\n' ' ' | cut -c1-90) || said="ended with an error"
  python3 -I -c 'import sys,time;print(f"  {sys.argv[1]}: after {time.time()-float(sys.argv[2]):.1f} s: {sys.argv[3]}")' "$label" "$began" "$said"
}

locked_sqlite() {
  hold=${B2_HOLD:-10}
  for side in ef converted converted-trial; do
    dotnet "$judge" race sqlite "$db" /dev/null /dev/null
    python3 -I -c 'import sqlite3,sys,time
c=sqlite3.connect(sys.argv[1],isolation_level=None);c.execute("BEGIN IMMEDIATE");open(sys.argv[3],"w").close();time.sleep(float(sys.argv[2]));c.execute("ROLLBACK")' \
      "$db/race.db" "$hold" "$work/held" &
    holder=$!
    while [ ! -f "$work/held" ] && kill -0 $holder 2>/dev/null; do sleep 0.1; done
    echo "SQLite, write lock held $hold s ($side)"
    step "$side"
    wait $holder; rm -f "$work/held"
  done
}

locked_postgres() {
  hold=${B2_HOLD:-35}
  for side in ef converted converted-trial; do
    dotnet "$judge" race postgres "$pg" /dev/null /dev/null
    docker exec "$container" psql -q -U postgres -d race -c \
      "BEGIN; LOCK TABLE \"FollowedPeople\" IN EXCLUSIVE MODE; SELECT pg_sleep($hold); ROLLBACK" >/dev/null &
    holder=$!
    sleep 2
    echo "PostgreSQL, table lock held $hold s ($side, started 2 s after the lock)"
    step "$side"
    wait $holder
  done
}

step() {
  case $1 in
    ef) # one follow through the judge's race mode, one round
      printf 'one\t1\tfolad,{a},0,1\n' >"$work/one.tsv"
      began=$(python3 -I -c 'import time;print(time.time())')
      B2_NOSEED=1 dotnet "$judge" race "${engine}" "$basis" "$work/one.tsv" "$work/out/one-ef" bare >/dev/null 2>&1 || true
      python3 -I -c 'import sys,time;print(f"  EF: after {time.time()-float(sys.argv[1]):.1f} s (with seeding): {sys.argv[2]}")' \
        "$began" "$(grep -v 'favourites left' "$work/out/one-ef" | cut -f3)" ;;
    *) suffix=; [ $1 = converted ] || suffix=-trial
      ( cd "$work" && export ConnectionStrings__Conduit="$address" RW_SERIALIZABLE="$serial" &&
        one $1 limit 90 "$work/follow-$engine$suffix.bin" steps bare 'folad,k1,0,1' ) ;;
  esac
}

if [ "$mode" = follow ]; then follow; else load; fi
