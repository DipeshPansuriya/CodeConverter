#!/bin/sh
# Row 3001: a throwaway SQL Server for the judges (Developer edition: development and test only).
#   ./db.sh start    start, wait until a query answers, print the path of the env file
#   ./db.sh status   exit 0 and the port when it answers, 1 otherwise
#   ./db.sh stop     remove this container and the env file; safe to run at any time
# The env file (0600) sets B2SQL_HOST B2SQL_PORT B2SQL_USER B2SQL_PASSWORD B2SQL_CONNECTION:
#   trap './db.sh stop' EXIT; trap 'exit 130' INT TERM; envfile=$(./db.sh start); . "$envfile"
#   B2SQL_DIR      folder of the env file (default: in this user's temporary folder)
#   B2SQL_TIMEOUT  seconds to wait for the first answer (default 180)
# One at a time: a second start is refused. Data lives in the container only (no volume).
# Microsoft does not support this amd64 image under emulation (Apple silicon).
set -eu
image=mcr.microsoft.com/mssql/server:2022-CU28-GDR1-ubuntu-22.04@sha256:aa8b3d8c1fcfbc2613c30c9f47df4cdb83cca7d1af3793809be23d9268dc8aff
name=b2sql-mssql
label=codeconverter.b2sql
dir=${B2SQL_DIR:-${TMPDIR:-/tmp}}
[ -n "${B2SQL_DIR:-}" ] || dir=${dir%/}/b2sql-$(id -u)
limit=${B2SQL_TIMEOUT:-180}

# the id of our container, running or not; empty when there is none
ours() { docker ps -aq --filter "name=^/$name\$" --filter "label=$label"; }

# asked inside the container, so the password is on no command line
query() {
  docker exec "$name" sh -c 'SQLCMDPASSWORD=$MSSQL_SA_PASSWORD exec /opt/mssql-tools18/bin/sqlcmd \
    -S localhost -U sa -C -b -h -1 -l 2 -t 10 \
    -Q "SET NOCOUNT ON; IF EXISTS (SELECT 1 FROM sys.databases WHERE state <> 0) THROW 50000, N'"'"'starting'"'"', 1; SELECT 1"'
}

stop() {
  id=$(ours)
  [ -z "$id" ] || docker rm -f -v "$id" >/dev/null
  rm -f "$dir/env" "$dir/password"
  [ ! -d "$dir" ] || rmdir "$dir" 2>/dev/null || true
}

failed() {
  id=$(docker ps -aq --filter "label=$label=$$")
  [ -z "$id" ] || docker rm -f -v "$id" >/dev/null
  rm -f "$dir/env" "$dir/password"
  rmdir "$dir" 2>/dev/null || true
}

start() {
  docker image inspect "$image" >/dev/null 2>&1 ||
    { echo "image not here (it is never pulled by this script): $image" >&2; exit 1; }
  [ -z "$(ours)" ] || { echo "$name exists already; run: $0 stop" >&2; exit 1; }
  umask 077
  mkdir -p "$dir"
  # the password file is also the lock: it is made only when there is none
  (set -C; : >"$dir/password") 2>/dev/null ||
    { echo "$dir is in use or left over; run: $0 stop" >&2; exit 1; }
  # a failed start removes only what this very run made
  trap 'failed' EXIT
  trap 'exit 130' INT TERM
  chmod 700 "$dir"
  # upper, lower, digit and symbol, as SQL Server demands
  password=Aa1-$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
  printf '%s\n' "$password" >"$dir/password"
  ACCEPT_EULA=Y MSSQL_SA_PASSWORD="$password" docker run -d --pull never --platform linux/amd64 \
    --name "$name" --label "$label=$$" --memory 2560m --memory-swap 2560m --cpus 1.5 \
    -e ACCEPT_EULA -e MSSQL_SA_PASSWORD -e MSSQL_PID=Developer -e MSSQL_MEMORY_LIMIT_MB=2048 \
    -p 127.0.0.1:0:1433 "$image" >/dev/null
  began=$(date +%s)
  until query >/dev/null 2>&1; do
    state=$(docker inspect -f '{{.State.Running}}' "$name")
    if [ "$state" != true ] || [ $(($(date +%s) - began)) -ge "$limit" ]; then
      echo "no answer from SQL Server (running: $state, limit ${limit}s); its last lines:" >&2
      docker logs --tail 60 "$name" 2>&1 | grep -vF -f "$dir/password" >&2 || true
      exit 1
    fi
    sleep 2
  done
  port=$(docker port "$name" 1433 | head -1 | sed 's/.*://')
  cat >"$dir/env" <<END
B2SQL_HOST=127.0.0.1
B2SQL_PORT=$port
B2SQL_USER=sa
B2SQL_PASSWORD='$password'
B2SQL_CONNECTION='Server=127.0.0.1,$port;User ID=sa;Password=$password;TrustServerCertificate=True'
END
  trap - EXIT INT TERM
  echo "SQL Server answers after $(($(date +%s) - began))s on 127.0.0.1:$port" >&2
  echo "$dir/env"
}

status() {
  [ -n "$(ours)" ] || { echo "not there"; return 1; }
  query >/dev/null 2>&1 || { echo "there, but no answer"; return 1; }
  echo "answers on $(docker port "$name" 1433 | head -1), env file $dir/env"
}

case "${1:-}" in
  start) start ;;
  stop) stop ;;
  status) status ;;
  *) echo "usage: $0 start|stop|status" >&2; exit 2 ;;
esac
