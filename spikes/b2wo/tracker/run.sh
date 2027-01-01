#!/bin/sh
# Row 2966: the cases of ../judge that the converter's change tracker can express, done
# through it (driver.rs on the conv_db.rs of a converted app) on SQLite and PostgreSQL,
# against ../expected: statements in order, save result, final rows. Case files and
# expected results are not touched.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
work=${B2W_WORK:-$(mktemp -d)}
mkdir -p "$work/out" "$work/nuget"
export NUGET_PACKAGES="$work/nuget" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1 TZ=UTC
feed=${B2W_FEED:-$HOME/.nuget/packages}
container=
cleanup() { [ -z "$container" ] || docker rm -f "$container" >/dev/null; container=; }
trap cleanup EXIT
trap 'exit 130' INT TERM

dotnet build "$here/judge" -c Release -v q --source "$feed" --artifacts-path "$work/judge-o" \
  >"$work/out/judge.log" 2>&1 || { cat "$work/out/judge.log"; exit 1; }
judge="$work/judge-o/bin/judge/release/judge.dll"
# The cases the driver has, from its match arms.
grep -E '^        "[a-z]+-' "$here/driver.rs" | grep '=>' | grep -oE '"(ins|cas|chg|save|con|join|fix)-[a-z-]+"' | tr -d '"' >"$work/out/names"

# The converted b2wr app gives conv_db.rs for each database; the driver replaces its main.
build() {
  rm -rf "$work/app-$1" "$work/conv-$1" && cp -R "$here/../../b2wr/app" "$work/app-$1"
  [ "$1" = sqlite ] || { sed 's/UseSqlite/UseNpgsql/g' "$work/app-$1/Program.cs" >"$work/p.cs" && mv "$work/p.cs" "$work/app-$1/Program.cs"; }
  cargo run -q --offline --manifest-path "$root/Cargo.toml" -p conv-app -- \
    convert "$work/app-$1" --out "$work/conv-$1" --no-llm >"$work/out/convert-$1.log" 2>&1 || true
  grep -q "new project compiles" "$work/out/convert-$1.log" || { cat "$work/out/convert-$1.log"; exit 1; }
  python3 -I "$here/patch.py" "$work/conv-$1/src/conv_db.rs"
  sed '/^const CONV_PORT/,$d' "$work/conv-$1/src/main.rs" >"$work/main-$1.head"
  cat "$work/main-$1.head" "$here/driver.rs" >"$work/conv-$1/src/main.rs"
  cargo build -q --offline --message-format=short --manifest-path "$work/conv-$1/Cargo.toml" \
    >"$work/out/build-$1.log" 2>&1 || { cat "$work/out/build-$1.log"; exit 1; }
  name=$(sed -n 's/^name = "\(.*\)"/\1/p' "$work/conv-$1/Cargo.toml" | head -1)
  cp "$CARGO_TARGET_DIR/debug/$name" "$work/tracker-$1.bin"
}

start_postgres() {
  password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
  container="row2966-wo-$$"
  POSTGRES_PASSWORD="$password" docker run -d --rm --pull never --name "$container" \
    --tmpfs /var/lib/postgresql/data -e POSTGRES_PASSWORD -p 127.0.0.1:0:5432 \
    sha256:3950ad7c3148ca2175ef1b6c36c9efbf78957ae8fbe8b3a5d7c35af50500382f >/dev/null
  port=$(docker port "$container" 5432 | head -1 | sed 's/.*://')
  tries=0; until docker exec "$container" pg_isready -q -h 127.0.0.1; do
    tries=$((tries+1)); [ $tries -lt 60 ] || { echo "PostgreSQL did not start"; exit 1; }; sleep 1; done
  basis="Host=127.0.0.1;Port=$port;Username=postgres;Password=$password"
}

cargo build -q --offline --manifest-path "$root/Cargo.toml" -p conv-app
build sqlite
build postgres
for e in sqlite postgres; do
  said="$work/out/$e"; rm -rf "$said" "$work/db-$e"; mkdir -p "$said" "$work/db-$e"
  if [ $e = sqlite ]; then basis="$work/db-$e"; else start_postgres; fi
  dotnet "$judge" prepare $e "$basis" "$said" "$work/out/names"
  while read -r name; do
    ( cd "$work" && ConnectionStrings__B2WO="$(cat "$said/$name.address")" \
        perl -e 'alarm shift; exec @ARGV' 60 "$work/tracker-$e.bin" "$name" >"$said/$name.said" 2>"$said/$name.err" ) ||
      echo "crashed $?" >>"$said/$name.said"
  done <"$work/out/names"
  dotnet "$judge" tables $e "$basis" "$said" "$work/out/names"
  python3 -I "$here/compare.py" $e "$here/../expected/$e.txt" "$said" "$work/out/names" | tee "$work/out/$e.verdicts"
  cleanup
done
echo "outputs: $work/out"
