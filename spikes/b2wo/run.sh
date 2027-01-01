#!/bin/sh
# Row 2942: what EF Core does with the commands of one SaveChanges. EF only; no converted app.
#   ./run.sh            run every case and require the committed expected/ results
#   ./run.sh expected   write expected/ anew, three times over, and require equal results
# B2W_ENGINES="sqlserver" (row 3004) records EF on spikes/b2sql's throwaway SQL Server.
# B2W_WORK (default: a new temporary folder, never inside a project) holds everything built.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=${B2W_WORK:-$(mktemp -d)}
mkdir -p "$work/out" "$work/nuget" "$work/db"
export NUGET_PACKAGES="$work/nuget" DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1 TZ=UTC
feed=${B2W_FEED:-$HOME/.nuget/packages}
container=
server=
db="$here/../b2sql/db.sh"
engines=${B2W_ENGINES:-sqlite postgres}
cleanup() {
  [ -z "$container" ] || docker rm -f "$container" >/dev/null
  [ -z "$server" ] || "$db" stop
  container= server=
}
trap cleanup EXIT
trap 'exit 130' INT TERM

dotnet build "$here/judge" -c Release -v q --source "$feed" --artifacts-path "$work/judge" \
  >"$work/out/build.log" 2>&1 || { cat "$work/out/build.log"; exit 1; }
judge="$work/judge/bin/judge/release/judge.dll"

start_postgres() {
  password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
  container="b2wo-pg-$$"
  POSTGRES_PASSWORD="$password" docker run -d --rm --pull never --name "$container" \
    --tmpfs /var/lib/postgresql/data -e POSTGRES_PASSWORD -p 127.0.0.1:0:5432 \
    sha256:3950ad7c3148ca2175ef1b6c36c9efbf78957ae8fbe8b3a5d7c35af50500382f >/dev/null
  port=$(docker port "$container" 5432 | head -1 | sed 's/.*://')
  tries=0; until docker exec "$container" pg_isready -q -h 127.0.0.1; do
    tries=$((tries+1)); [ $tries -lt 60 ] || { echo "PostgreSQL did not start"; exit 1; }; sleep 1; done
  basis="Host=127.0.0.1;Port=$port;Username=postgres;Password=$password"
}

fail=0
for engine in $engines; do
  case $engine in
    sqlite) basis="$work/db" ;;
    postgres) start_postgres ;;
    sqlserver)
      envfile=$("$db" start)
      server=1
      . "$envfile"
      export B2_ADDRESS="$B2SQL_CONNECTION"
      basis=env ;;
    *) echo "unknown engine: $engine" >&2; exit 2 ;;
  esac
  if [ "${1:-}" = expected ]; then
    for round in 1 2 3; do dotnet "$judge" $engine "$basis" "$work/out/$engine.$round.txt"; done
    cmp "$work/out/$engine.1.txt" "$work/out/$engine.2.txt" && cmp "$work/out/$engine.1.txt" "$work/out/$engine.3.txt" ||
      { echo "$engine: NOT stable over three runs, see $work/out"; exit 1; }
    cp "$work/out/$engine.1.txt" "$here/expected/$engine.txt"
  elif [ ! -f "$here/expected/$engine.txt" ]; then
    dotnet "$judge" $engine "$basis" "$work/out/$engine.txt"
    echo "$engine: no committed results yet, read $work/out/$engine.txt"
  else
    dotnet "$judge" $engine "$basis" "$work/out/$engine.txt"
    diff "$here/expected/$engine.txt" "$work/out/$engine.txt" >"$work/out/$engine.diff" ||
      { echo "$engine: results differ, see $work/out/$engine.diff"; fail=1; }
  fi
  cleanup
done
echo "outputs: $work/out"
exit $fail
