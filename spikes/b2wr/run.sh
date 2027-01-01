#!/bin/sh
# Row 2920: writes shaped like RealWorld's handlers, judged as spikes/b2w does. EF runs each planted case on a fresh copy of one seed; the
# converted app runs the same case; both databases are read the same way. Per case:
# same / different / refused / not built. SQLite, then PostgreSQL (own throwaway container).
#   ./run.sh             check committed EF results, then judge the converted app
#   ./run.sh self        check the judge itself: EF read back through the same path
#   ./run.sh expected    write expected/ anew, three times over, and require equal results
# B2W_WORK (default: a new temporary folder, never inside a project) holds everything built.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work=${B2W_WORK:-$(mktemp -d)}
mkdir -p "$work/out" "$work/nuget" "$work/db"
export NUGET_PACKAGES="$work/nuget" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1 TZ=UTC B2W_HERE="$here"
feed=${B2W_FEED:-$HOME/.nuget/packages}
container=
cleanup() { [ -z "$container" ] || docker rm -f "$container" >/dev/null; container=; }
trap cleanup EXIT
trap 'exit 130' INT TERM

dotnet build "$here/judge" -c Release -v q --source "$feed" \
  --artifacts-path "$work/judge-main" >"$work/out/judge.log" 2>&1 ||
  { cat "$work/out/judge.log"; exit 1; }
judge="$work/judge-main/bin/judge/release/judge.dll"

start_postgres() {
  password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
  container="b2w-pg-$$"
  POSTGRES_PASSWORD="$password" docker run -d --rm --pull never --name "$container" \
    --tmpfs /var/lib/postgresql/data -e POSTGRES_PASSWORD -p 127.0.0.1:0:5432 \
    sha256:3950ad7c3148ca2175ef1b6c36c9efbf78957ae8fbe8b3a5d7c35af50500382f >/dev/null
  port=$(docker port "$container" 5432 | head -1 | sed 's/.*://')
  tries=0; until docker exec "$container" pg_isready -q -h 127.0.0.1; do
    tries=$((tries+1)); [ $tries -lt 60 ] || { echo "PostgreSQL did not start"; exit 1; }; sleep 1; done
  basis="Host=127.0.0.1;Port=$port;Username=postgres;Password=$password"
}

# $1 engine, $2 folder for results.txt and statements.sql
ef() { dotnet "$judge" run "$1" "$basis" "$2/$1.txt" "$2/$1.sql"; }

# The driver: the fixed head, then one function and one arm per case of cases.tsv.
driver() {
  cat "$here/rust_main.rs"
  names=$(cut -f1 "$here/cases.tsv")
  for name in $names; do
    # A "Twice" case runs a first request before the one it is judged by.
    first=; case $name in *Twice) first="ConduitWrites::conv_new(&Scope::default())?.$name().await?;";; esac
    printf '//@case %s\n#[allow(non_snake_case)]\nasync fn %s() {\n    say(async {\n        %s\n        let mut c = ConduitWrites::conv_new(&Scope::default())?;\n        AppResult::Ok(c.%s().await?.to_string())\n    }\n    .await);\n}\n//@end %s\n' "$name" "$name" "$first" "$name" "$name"
  done
  printf '#[tokio::main]\nasync fn main() {\n    match std::env::args().nth(1).unwrap_or_default().as_str() {\n'
  for name in $names; do printf '        "%s" => %s().await,\n' "$name" "$name"; done
  printf '        other => panic!("no case {other}"),\n    }\n}\n'
}

# Converts the app for engine $1 and builds it with the driver. A case whose function does
# not compile is set aside and reported "not built".
build_converted() {
  rm -rf "$work/app" "$work/converted-$1" && cp -R "$here/app" "$work/app"
  [ "$1" = sqlite ] || { sed -i.bak 's/UseSqlite/UseNpgsql/g' "$work/app/Program.cs" && rm "$work/app/Program.cs.bak"; }
  out="$work/converted-$1"
  cargo run -q --offline --manifest-path "$root/Cargo.toml" -p conv-app -- \
    convert "$work/app" --out "$out" --no-llm >"$work/out/convert-$1.log" 2>&1 || true
  grep -q "new project compiles" "$work/out/convert-$1.log" || { cat "$work/out/convert-$1.log"; return 1; }
  sed '/^const CONV_PORT/,$d' "$out/src/main.rs" >"$work/main.head"
  drop=
  for attempt in 1 2 3 4; do
    driver >"$work/driver.all"
    awk -v drop="$drop" -f "$here/../b2w/strip.awk" "$work/driver.all" >"$work/driver.rs"
    cat "$work/main.head" "$work/driver.rs" >"$out/src/main.rs"
    cargo build -q --offline --message-format=short --manifest-path "$out/Cargo.toml" \
      >"$work/out/build-$1.log" 2>&1 && return 0
    # The case functions that hold an error line.
    bad=$(awk -F: 'NR==FNR { if ($0 ~ /^src\/main\.rs:[0-9]+:[0-9]+: error/) e[$2] = 1; next }
      /^\/\/@case / { split($0, w, " "); name = w[2] } /^\/\/@end / { name = "" }
      (FNR in e) && name != "" { print name }' "$work/out/build-$1.log" "$out/src/main.rs" | sort -u | tr '\n' ' ')
    [ -n "$bad" ] || break
    echo "not built for $1, the driver does not compile: $bad"
    drop="$drop $bad"
  done
  cat "$work/out/build-$1.log"; return 1
}

# Runs every case of the converted app and prints the verdicts.
converted() {
  dotnet "$judge" prepare "$1" "$basis" "$work/out/$1.list"
  said="$work/out/$1-said"; rm -rf "$said"; mkdir -p "$said"
  built=1; build_converted "$1" || built=0
  binary=$(sed -n 's/^name = "\(.*\)"/\1/p' "$work/converted-$1/Cargo.toml" | head -1)
  tab=$(printf '\t')
  while IFS="$tab" read -r name address; do
    if [ $built = 0 ]; then
      printf 'return: -\nerror: not built (the converted app does not compile)\n' >"$said/$name"
    else
      ( cd "$work" && ConnectionStrings__Shop="$address" B2W_EXEC="$judge|$1|$address" \
          "$CARGO_TARGET_DIR/debug/$binary" "$name" >"$said/$name" 2>"$said/$name.err" ) || {
        reason="crashed: $(grep -m1 . "$said/$name.err" || true)"
        # A function the converter left to a person: refused, with its code.
        code=$(grep -oE 'BE-X[0-9]+' "$said/$name.err" | head -1)
        [ -z "$code" ] || reason="refused $code"
        printf 'return: -\nerror: %s\n' "$reason" >"$said/$name"
      }
    fi
  done <"$work/out/$1.list"
  dotnet "$judge" report "$1" "$basis" "$said" "$work/out/$1.rust"
  verdicts "$1" "$work/out/$1.rust"
}

# $1 engine, $2 the converted side's results
verdicts() {
  awk -v engine="$1" '
    FNR == 1 { file++ }
    /^## / { name = $2; if (file == 1) order[++n] = name; next }
    file == 1 { want[name] = want[name] $0 "\n"; next }
    { got[name] = got[name] $0 "\n" }
    /^error: not built/ { nb[name] = 1 }
    /^error: refused/ { rf[name] = 1 }
    END {
      for (i = 1; i <= n; i++) { k = order[i]
        v = (k in nb) ? "not built" : (k in rf) ? "refused" : (got[k] == want[k]) ? "same" : "different"
        count[v]++; printf "%s %s: %s\n", engine, k, v }
      printf "%s: %d cases, same %d, different %d, refused %d, not built %d\n", engine, n,
        count["same"], count["different"], count["refused"], count["not built"]
      exit count["different"] > 0
    }' "$work/out/$1.ef/$1.txt" "$2" || fail=1
}

# The judge judged by itself: EF's own answers, read back by the converted side's reader
# from the databases EF left, must all be "same".
self() {
  said="$work/out/$1-self"; rm -rf "$said"; mkdir -p "$said"
  awk -v dir="$said" '/^## /{f = dir "/" $2; next} /^(return|error): /{print > f}' "$work/out/$1.ef/$1.txt"
  dotnet "$judge" report "$1" "$basis" "$said" "$work/out/$1.self"
  verdicts "$1" "$work/out/$1.self"
}

fail=0
if [ "${1:-}" = expected ]; then
  for engine in sqlite postgres; do
    if [ $engine = sqlite ]; then basis="$work/db"; else start_postgres; fi
    for round in 1 2 3; do mkdir -p "$work/out/round$round"; ef $engine "$work/out/round$round"; done
    for file in $engine.txt $engine.sql; do
      cmp "$work/out/round1/$file" "$work/out/round2/$file" && cmp "$work/out/round1/$file" "$work/out/round3/$file" ||
        { echo "$file: NOT stable over three runs"; exit 1; }
      cp "$work/out/round1/$file" "$here/expected/$file"
    done
    echo "$engine: $(grep -c '^## ' "$here/expected/$engine.txt") cases, equal over three runs"
    cleanup
  done
  exit 0
fi

[ "${1:-}" = self ] || cargo build -q --offline --manifest-path "$root/Cargo.toml" -p conv-app
# SQL Server: no server here, so the converted app is only compiled.
sqlserver_compiles() {
  rm -rf "$work/app" "$work/converted-sqlserver" && cp -R "$here/app" "$work/app"
  sed -i.bak 's/UseSqlite/UseSqlServer/g' "$work/app/Program.cs" && rm "$work/app/Program.cs.bak"
  cargo run -q --offline --manifest-path "$root/Cargo.toml" -p conv-app -- \
    convert "$work/app" --out "$work/converted-sqlserver" --no-llm >"$work/out/convert-sqlserver.log" 2>&1 || true
  if grep -q "new project compiles" "$work/out/convert-sqlserver.log"; then echo "sqlserver: compiled, not run"
  else echo "sqlserver: does NOT compile, see $work/out/convert-sqlserver.log"; fail=1; fi
}
for engine in sqlite postgres; do
  if [ $engine = sqlite ]; then basis="$work/db"; else start_postgres; fi
  mkdir -p "$work/out/$engine.ef"
  ef $engine "$work/out/$engine.ef"
  diff "$here/expected/$engine.txt" "$work/out/$engine.ef/$engine.txt" >"$work/out/$engine.expected.diff" ||
    { echo "$engine: EF no longer gives the committed results, see $work/out/$engine.expected.diff"; fail=1; }
  if [ "${1:-}" = self ]; then self $engine; else converted $engine; fi
  cleanup
done
[ "${1:-}" = self ] || sqlserver_compiles
echo "outputs: $work/out (per engine: .ef/ = EF, .rust = converted, -said/ = messages)"
exit $fail
