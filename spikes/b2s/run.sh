#!/bin/sh
# Spike B2s. EF makes the schema and judges; each way runs the same ten steps on a fresh seed,
# then the judge reads the stored rows.
#   ./run.sh                      SQLite and PostgreSQL (throwaway container, removed at the end)
#   B2S_MSSQL_ADO='...' ./run.sh sqlserver     against a SQL Server test database that may be dropped
# B2S_WORK (default: a new temporary folder) holds builds, packages and outputs.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=${B2S_WORK:-$(mktemp -d)}
mkdir -p "$work/out" "$work/nuget" "$work/target"
export NUGET_PACKAGES="$work/nuget" CARGO_TARGET_DIR="$work/target" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1
engines=${*:-"sqlite postgres"}
container=
cleanup() { [ -z "$container" ] || docker rm -f "$container" >/dev/null; }
trap cleanup EXIT INT TERM

dotnet build "$here/ef" -c Release -v q >"$work/out/ef-build.log" 2>&1 || { cat "$work/out/ef-build.log"; exit 1; }
ef() { dotnet "$here/ef/bin/Release/net10.0/ef.dll" "$@"; }
cargo build --release --manifest-path "$here/Cargo.toml" -p b2s-thin

fail=0
for engine in $engines; do
  case $engine in
    sqlite) feature=sqlite; export B2S_SQLITE="$work/trial.db" ;;
    postgres)
      feature=postgres
      password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
      container="b2s-pg-$$"
      POSTGRES_PASSWORD="$password" docker run -d --rm --pull never --name "$container" \
        --tmpfs /var/lib/postgresql/data -e POSTGRES_PASSWORD -p 127.0.0.1:0:5432 \
        sha256:3950ad7c3148ca2175ef1b6c36c9efbf78957ae8fbe8b3a5d7c35af50500382f >/dev/null
      port=$(docker port "$container" 5432 | head -1 | sed 's/.*://')
      # pg_isready over TCP: the first server of the image listens on the socket only
      tries=0; until docker exec "$container" pg_isready -q -h 127.0.0.1; do
        tries=$((tries+1)); [ $tries -lt 60 ] || { echo "PostgreSQL did not start"; exit 1; }; sleep 1; done
      export B2S_PG_ADO="Host=127.0.0.1;Port=$port;Database=b2s;Username=postgres;Password=$password"
      export B2S_PG_URL="postgres://postgres:$password@127.0.0.1:$port/b2s" ;;
    sqlserver) feature=mssql; : "${B2S_MSSQL_ADO:?set B2S_MSSQL_ADO}" ;;
    *) echo "unknown engine $engine"; exit 2 ;;
  esac
  cargo build --release --manifest-path "$here/Cargo.toml" -p b2s-welds --no-default-features --features "$feature"
  cp "$work/target/release/b2s-welds" "$work/out/b2s-welds-$engine"
  for way in ef thin welds; do
    ef seed "$engine"
    case $way in
      ef) ef run "$engine" "$work/out/$way-$engine.txt" "$work/out/sql-$engine.sql" ;;
      thin) "$work/target/release/b2s-thin" "$engine" "$work/out/$way-$engine.txt" || { echo "$way $engine: stopped with an error"; fail=1; } ;;
      welds) "$work/out/b2s-welds-$engine" "$engine" "$work/out/$way-$engine.txt" || { echo "$way $engine: stopped with an error"; fail=1; } ;;
    esac
    ef dump "$engine" "$work/out/$way-$engine.rows"
  done
  ef kinds "$engine" "$work/out/kinds-$engine.txt"
  for way in thin welds; do
    for kind in txt rows; do
      if diff "$work/out/ef-$engine.$kind" "$work/out/$way-$engine.$kind" >"$work/out/diff-$way-$engine.$kind" 2>&1
      then echo "$engine $way $kind: same as EF ($(wc -l <"$work/out/ef-$engine.$kind" | tr -d ' ') lines)"
      else echo "$engine $way $kind: DIFFERENT ($(grep -c '^<' "$work/out/diff-$way-$engine.$kind" || true) EF lines differ)"; fail=1; fi
    done
  done
  cleanup; container=
done
ef sqltext sqlserver "$work/out/sql-sqlserver.sql" "$work/out/schema-sqlserver.sql"
echo "outputs: $work/out"
exit $fail
