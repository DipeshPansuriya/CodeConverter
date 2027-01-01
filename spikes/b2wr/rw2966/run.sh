#!/bin/sh
# Row 2966: the converted RealWorld handlers against EF Core running a synthetic copy
# of the same model and handler logic (judge/), on SQLite and PostgreSQL. Compares the
# answer, the writes (by triggers) and all rows; then two requests at once.
# RealWorld is read from a copy and never built or run. For PostgreSQL the copy's UseSqlite
# calls are turned into UseNpgsql, as spikes/b2w does for its app. RW_ENGINES=sqlserver
# (row 3036) turns the copy's default provider to the sample's own SQL Server branch; there the
# write log is read from the database's log and the four faults that need a trigger are not run.
# Case sets (RW_SETS, default all): cases (article/comment delete, favourites), follow,
# create (comment and article create), edit (article edit; refused until converted).
# probe (row 2986, not in the default): a later read of a new article's tags; a null tag.
# users (row 3025, not in the default): login, registration and own-user change against the
# C#'s own handlers and hasher, over HTTP (users/users.sh).
# A date made during the run
# is compared by rule (judge/Program.cs, Dates). "refused" and "different" are counted apart.
#   RW_SOURCE  the RealWorld folder, default fixtures/cache/aspnetcore-realworld-example-app
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
source=${RW_SOURCE:-$root/fixtures/cache/aspnetcore-realworld-example-app}
work=${B2W_WORK:-$(mktemp -d)}
mkdir -p "$work/out" "$work/nuget"
export NUGET_PACKAGES="$work/nuget" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1 TZ=UTC B2W_HERE="$here" RW_PAYLOADS="$here/payloads.json"
feed=${B2W_FEED:-$HOME/.nuget/packages}
container=
server=
cleanup() { [ -z "$container" ] || docker rm -f "$container" >/dev/null; container=
  [ -z "$server" ] || "$root/spikes/b2sql/db.sh" stop; server=; }
trap cleanup EXIT
trap 'exit 130' INT TERM
# No step may hang: a lock is a result.
limit() { perl -e 'alarm shift; exec @ARGV' "$@"; }

dotnet build "$here/judge" -c Release -v q --source "$feed" --artifacts-path "$work/judge-2966" \
  >"$work/out/judge.log" 2>&1 || { cat "$work/out/judge.log"; exit 1; }
judge="$work/judge-2966/bin/judge/release/judge.dll"

# $1 engine: a converted copy of RealWorld with the driver, built as $work/rw-$1.bin
build() {
  rm -rf "$work/src-$1" "$work/out-$1" && cp -R "$source" "$work/src-$1"
  if [ "$1" = sqlserver ]; then
    # The sample has its own SQL Server branch: only the default provider changes.
    f=$work/src-$1/src/Conduit/ServicesExtensions.cs
    sed 's/?? "sqlite";/?? "sqlserver";/' "$f" >"$f.new" && mv "$f.new" "$f"
    grep -q '?? "sqlserver";' "$f" || { echo "the default provider was not found"; exit 2; }
  fi
  if [ "$1" = postgres ]; then
    grep -rl UseSqlite "$work/src-$1" --include='*.cs' | while read -r f; do
      sed 's/UseSqlite/UseNpgsql/g' "$f" >"$f.new" && mv "$f.new" "$f"; done
  fi
  cargo run -q --offline --manifest-path "$root/Cargo.toml" -p conv-app -- \
    convert "$work/src-$1" --out "$work/out-$1" --no-llm >"$work/out/convert-$1.log" 2>&1 || true
  grep -q "new project compiles" "$work/out/convert-$1.log" || { cat "$work/out/convert-$1.log"; exit 1; }
  sed '/^const CONV_PORT/,$d' "$work/out-$1/src/main.rs" >"$work/main-$1.head"
  { cat "$work/main-$1.head"; grep -v ConduitWrites "$here/../rust_main.rs"; cat "$here/driver.rs"; } >"$work/out-$1/src/main.rs"
  cargo build -q --offline --message-format=short --manifest-path "$work/out-$1/Cargo.toml" \
    >"$work/out/build-$1.log" 2>&1 || { cat "$work/out/build-$1.log"; exit 1; }
  name=$(sed -n 's/^name = "\(.*\)"/\1/p' "$work/out-$1/Cargo.toml" | head -1)
  cp "$CARGO_TARGET_DIR/debug/$name" "$work/rw-$1.bin"
}

start_postgres() {
  password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
  container="row2986-pg-$$"
  POSTGRES_PASSWORD="$password" docker run -d --rm --pull never --name "$container" \
    --tmpfs /var/lib/postgresql/data -e POSTGRES_PASSWORD -p 127.0.0.1:0:5432 \
    sha256:3950ad7c3148ca2175ef1b6c36c9efbf78957ae8fbe8b3a5d7c35af50500382f >/dev/null
  port=$(docker port "$container" 5432 | head -1 | sed 's/.*://')
  tries=0; until docker exec "$container" pg_isready -q -h 127.0.0.1; do
    tries=$((tries+1)); [ $tries -lt 60 ] || { echo "PostgreSQL did not start"; exit 1; }; sleep 1; done
  basis="Host=127.0.0.1;Port=$port;Username=postgres;Password=$password"
}

# A burst tally as requests per outcome.
each() {
  awk -F'\t' '$2 != "favourites left" { if ($3 == "TIMEOUT") c["TIMEOUT"] += $2
      else { n = split($3, a, / \| /); for (i = 1; i <= n; i++) c[a[i]] += $2 } }
    END { for (k in c) print c[k] " x " k }' | sort -rn
}

# $1 engine, $2 set: "cases" = the four handlers of the first run; "follow", "create".
judge_engine() {
  e=$1; set_=$2; db="$work/db-$e"; said="$work/out/$e-said"
  case $set_ in cases) RW_CASES=cases.tsv; races=races.tsv ;;
    *) RW_CASES=$set_-cases.tsv; races=$set_-races.tsv ;; esac
  export RW_CASES
  out="$work/out/$e-$set_"
  rm -rf "$db" "$said"; mkdir -p "$db" "$said"
  if [ "$e" = sqlite ]; then basis="$db"; serial=1; else serial=; fi
  tab=$(printf '\t')
  # bare = as the handlers run today; tx = inside the planned transaction.
  for tx in bare tx; do
    rm -rf "$said"; mkdir -p "$said"
    # EF in the same way: in a transaction article create leaves no tags behind.
    dotnet "$judge" run "$e" "$basis" "$out.ef-$tx" - $tx
    dotnet "$judge" prepare "$e" "$basis" "$out.list"
    while IFS="$tab" read -r name address steps; do
      ( cd "$work" && ConnectionStrings__Conduit="$address" RW_SERIALIZABLE="$serial" limit 60 "$work/rw-$e.bin" steps $tx "$steps" \
          >"$said/$name" 2>"$out-$name.err" ) || echo "error: crashed $?" >>"$said/$name"
    done <"$out.list"
    dotnet "$judge" report "$e" "$basis" "$said" "$out.rust-$tx"
    awk -v engine="$e $set_ $tx" '
      FNR == 1 { file++ }
      /^## / { name = $2; if (file == 1) order[++n] = name; next }
      file == 1 { want[name] = want[name] $0 "\n"; next }
      { got[name] = got[name] $0 "\n" }
      /^error: .*(refused|BE-X)/ { rf[name] = 1 }
      END { for (i = 1; i <= n; i++) { k = order[i]
          v = (k in rf) ? "refused" : (got[k] == want[k]) ? "same" : "different"; count[v]++
          if (v != "same") printf "%s %s: %s\n", engine, k, v }
        printf "%s: %d cases, same %d, different %d, refused %d\n", engine, n, count["same"], count["different"], count["refused"] }' \
      "$out.ef-$tx" "$out.rust-$tx"
  done
  if [ "$e" = sqlite ]; then address="Data Source=$db/race.db;Pooling=False"; else address="$basis;Database=race;Pooling=false"; fi
  # Two at once, both sides, bare and in the transaction; then the rows left, by count.
  for tx in bare tx; do
    dotnet "$judge" race "$e" "$basis" "$here/$races" "$out.race-ef-$tx" $tx
    dotnet "$judge" left "$e" "$basis" "$out.left-ef-$tx"
    echo "--- $e $set_ races, EF, $tx"; cat "$out.race-ef-$tx"
    dotnet "$judge" race "$e" "$basis" /dev/null /dev/null   # a fresh race database
    echo "--- $e $set_ races, converted, $tx"
    ( cd "$work" && ConnectionStrings__Conduit="$address" RW_SERIALIZABLE="$serial" \
        limit 300 "$work/rw-$e.bin" race $tx "$here/$races" 2>"$out-race-$tx.err" | tee "$out.race-$tx" ) ||
      echo "$e race $tx: ended with an error or the time limit"
    dotnet "$judge" left "$e" "$basis" "$out.left-$tx"
    echo "--- $e $set_ rows left after the races, $tx: EF | converted"; paste -d'|' "$out.left-ef-$tx" "$out.left-$tx"
    [ $set_ = cases ] || continue
    # 40 requests at once on one article, five times over; counted per request.
    dotnet "$judge" race "$e" "$basis" "$here/burst.tsv" "$out.burst-ef-$tx" $tx
    each <"$out.burst-ef-$tx" | sed "s/^/--- $e burst, EF, $tx: /"
    dotnet "$judge" race "$e" "$basis" /dev/null /dev/null
    ( cd "$work" && ConnectionStrings__Conduit="$address" RW_SERIALIZABLE="$serial" \
        limit 300 "$work/rw-$e.bin" race $tx "$here/burst.tsv" 2>"$out-burst-$tx.err" >"$out.burst-$tx" ) ||
      echo "$e burst $tx: ended with an error or the time limit"
    each <"$out.burst-$tx" | sed "s/^/--- $e burst, converted, $tx: /"
  done
}

[ -n "${RW_SKIP_BUILD:-}" ] || [ "${RW_SETS:-}" = users ] || { cargo build -q --offline --manifest-path "$root/Cargo.toml" -p conv-app
  for engine in ${RW_ENGINES:-sqlite postgres}; do [ $engine = sqlserver ] || build $engine; done; }
for engine in ${RW_ENGINES:-sqlite postgres}; do
  case $engine in
    sqlite) ;;
    # The server is spikes/b2sql's throwaway one.
    sqlserver) server=1; envfile=$("$root/spikes/b2sql/db.sh" start); . "$envfile"; basis=$B2SQL_CONNECTION
      [ -n "${RW_SKIP_BUILD:-}" ] || [ "${RW_SETS:-}" = users ] || build sqlserver ;;
    *) start_postgres ;;
  esac
  for set_name in ${RW_SETS:-cases follow create edit}; do
    if [ $set_name = users ]; then sh "$here/users/users.sh" $engine "$work" "${basis:-}" || true
    else judge_engine $engine $set_name; fi
  done
  cleanup
done
echo "outputs: $work/out (.ef-* = EF, .rust-* = converted)"
