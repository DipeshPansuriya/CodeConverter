#!/bin/sh
# Row 3024: EF only, on spikes/b2sql's throwaway SQL Server. Nothing is downloaded.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
db="$here/../db.sh"
work=$(mktemp -d "${TMPDIR:-/tmp}/b2sql-ef13.XXXXXX")
trap '"$db" stop; rm -rf "$work"' EXIT
trap 'exit 130' INT TERM
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1
export NUGET_PACKAGES="$work/nuget"
dotnet build "$here" -c Release -v q --source "$HOME/.nuget/packages" --artifacts-path "$work/out" \
  >"$work/build.log" 2>&1 || { cat "$work/build.log"; exit 1; }
envfile=$("$db" start)
. "$envfile"
B2_ADDRESS="$B2SQL_CONNECTION" dotnet "$work/out/bin/ef13/release/ef13.dll"
