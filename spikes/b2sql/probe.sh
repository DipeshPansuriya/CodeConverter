#!/bin/sh
# Row 3004: the generated `Db` module against the throwaway SQL Server: transaction after a
# deadlock, tables with triggers, the command limit. About two minutes once built.
#   CONV_DB_TARGET  cargo target folder of the probe (default: a new one)
# Cargo's own CARGO_TARGET_DIR is for the test build, as usual.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
db="$here/db.sh"
trap '"$db" stop' EXIT
trap 'exit 130' INT TERM
envfile=$("$db" start)
. "$envfile"
export ConnectionStrings__Probe="$B2SQL_CONNECTION;Database=probe"
export ConnectionStrings__Short="$B2SQL_CONNECTION;Database=probe;Command Timeout=3"
cargo test -q --offline --manifest-path "$here/../../Cargo.toml" -p conv-backend --lib -- \
  --ignored --nocapture db_module_on_sqlserver
