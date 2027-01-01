#!/bin/sh
# Row 3010: FastEndpoints classes (rule 2.15b) judged against FastEndpoints 9.0.0
# from the local package cache; nothing is downloaded. B2F_TOOL is a `codeconverter` binary; with
# the switch of `rules/fast.rs` off every converted case answers 501.
#   same / stricter / lenient / refused (501) / different, per line of cases.txt
# B2F_WORK (default: a new temporary folder) holds everything built.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=${B2F_WORK:-$(mktemp -d)}
tool=${B2F_TOOL:?set B2F_TOOL to a codeconverter binary}
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1
rm -rf "$work/converted" "$work/source"
mkdir -p "$work/source"
cp "$here"/app/app.csproj "$here"/app/*.cs "$work/source/"
mkdir -p "$work/build"
printf '<configuration><packageSources><clear/><add key="local" value="%s/.nuget/packages"/></packageSources></configuration>\n' "$HOME" >"$work/build/nuget.config"
cp "$here"/app/app.csproj "$here"/app/*.cs "$work/build/"
dotnet build "$work/build" -c Release -v q --artifacts-path "$work/dotnet" >"$work/dotnet.log" 2>&1 ||
  { cat "$work/dotnet.log"; exit 1; }
"$tool" convert "$work/source" --out "$work/converted" --no-llm >"$work/convert.log" 2>&1 || true
cargo build -q --offline --manifest-path "$work/converted/Cargo.toml" >"$work/build.log" 2>&1 ||
  { cat "$work/convert.log" "$work/build.log"; exit 1; }
net=${B2F_PORT:-5391}
rust=$((net + 1))
ASPNETCORE_ENVIRONMENT=Production ASPNETCORE_URLS="http://127.0.0.1:$net" \
  dotnet "$work/dotnet/bin/app/release/app.dll" >"$work/net.log" 2>&1 &
netpid=$!
binary=$(find "$work/converted/target/debug" -maxdepth 1 -type f -perm +111 | head -1)
ADDR="127.0.0.1:$rust" "$binary" >"$work/rust.log" 2>&1 &
rustpid=$!
trap 'kill "$netpid" "$rustpid" 2>/dev/null || true' EXIT
for port in $net $rust; do
  i=0
  until curl -s -o /dev/null "http://127.0.0.1:$port/"; do
    i=$((i + 1)); [ $i -lt 100 ] || { echo "no answer on $port"; exit 1; }; sleep 0.2
  done
done

# status, content type, location and body of one request
ask() {
  : >"$work/body"
  if [ "$2" = HEAD ]; then set -- "$1" "$2" "$3" "$4" "$5" -I; else set -- "$1" "$2" "$3" "$4" "$5" -X "$2"; fi
  port=$1 path=$3 kind=$4 data=$5
  shift 5
  said=$(curl -s -g -o "$work/body" -w '%{http_code}|%{content_type}|%header{location}' "$@" \
    -H "Content-Type:${kind:+ $kind}" ${data:+--data-binary "$data"} "http://127.0.0.1:$port$path")
  case $1 in -I) : >"$work/body" ;; esac
  printf '%s|%s' "$said" "$(cat "$work/body")"
}
same=0 stricter=0 lenient=0 refused=0 different=0
while IFS='|' read -r method path kind data; do
  case $method in '#'*) continue ;; esac
  a=$(ask "$net" "$method" "$path" "$kind" "$data")
  b=$(ask "$rust" "$method" "$path" "$kind" "$data")
  x=${a%%|*} y=${b%%|*}
  if [ "$a" = "$b" ]; then same=$((same + 1)); continue; fi
  if [ "$y" = 501 ]; then refused=$((refused + 1)); what=refused
  elif [ "$y" -ge 400 ] && [ "$x" -lt 400 ]; then stricter=$((stricter + 1)); what=stricter
  elif [ "$y" -lt 400 ] && [ "$x" -ge 400 ]; then lenient=$((lenient + 1)); what=LENIENT
  else different=$((different + 1)); what=different; fi
  printf '%s: %s %s %s %s\n  .NET %s\n  Rust %s\n' "$what" "$method" "$path" "$kind" "$data" "$a" "$b"
done <"$here/cases.txt"
printf 'same %d, stricter %d, lenient %d, refused %d, different %d\n' \
  $same $stricter $lenient $refused $different
