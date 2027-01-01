#!/bin/sh
# Row 2920: converts RealWorld, calls its delete and favourite handlers on SQLite and PostgreSQL and compares the
# rows and writes with what EF gave for the b2wr case of the same name. The databases
# are the judge's own (EF made, same seed), with RealWorld's extra columns added: the
# converted app never creates or changes a table. RealWorld is read from a copy and
# never built or run; for PostgreSQL (own throwaway container) the copy's UseSqlite
# becomes UseNpgsql. RW_ENGINES picks the databases. The "return:" line is left out: the handlers answer nothing.
#   RW_SOURCE  the RealWorld folder, default fixtures/cache/aspnetcore-realworld-example-app
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
source=${RW_SOURCE:-$root/fixtures/cache/aspnetcore-realworld-example-app}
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
cases="ArticleDelete ArticleDeleteNotOwner ArticleDeleteMissing ArticleDeleteTwice ArticleDeleteHalfFailed
CommentDelete CommentDeleteNotOwner CommentDeleteMissing CommentDeleteNoArticle CommentDeleteTwice
FavoriteHandler FavoriteRemove"

dotnet build "$here/judge" -c Release -v q --source "$feed" \
  --artifacts-path "$work/judge-main" >"$work/out/judge.log" 2>&1 || { cat "$work/out/judge.log"; exit 1; }
judge="$work/judge-main/bin/judge/release/judge.dll"

start_postgres() {
  password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
  container="b2wr-rw-pg-$$"
  POSTGRES_PASSWORD="$password" docker run -d --rm --pull never --name "$container" \
    --tmpfs /var/lib/postgresql/data -e POSTGRES_PASSWORD -p 127.0.0.1:0:5432 \
    sha256:3950ad7c3148ca2175ef1b6c36c9efbf78957ae8fbe8b3a5d7c35af50500382f >/dev/null
  port=$(docker port "$container" 5432 | head -1 | sed 's/.*://')
  tries=0; until docker exec "$container" pg_isready -q -h 127.0.0.1; do
    tries=$((tries+1)); [ $tries -lt 60 ] || { echo "PostgreSQL did not start"; exit 1; }; sleep 1; done
  basis="Host=127.0.0.1;Port=$port;Username=postgres;Password=$password"
}

# $1 engine: a converted copy of RealWorld with the driver; sets $binary.
build() {
  rm -rf "$work/realworld" "$work/realworld-out-$1" && cp -R "$source" "$work/realworld"
  if [ "$1" = postgres ]; then
    grep -rl UseSqlite "$work/realworld" --include='*.cs' | while read -r f; do
      sed 's/UseSqlite/UseNpgsql/g' "$f" >"$f.new" && mv "$f.new" "$f"; done
  fi
  out="$work/realworld-out-$1"
  cargo run -q --offline --manifest-path "$root/Cargo.toml" -p conv-app -- \
    convert "$work/realworld" --out "$out" --no-llm >"$work/out/realworld-$1.log" 2>&1 || true
  grep -q "new project compiles" "$work/out/realworld-$1.log" || { cat "$work/out/realworld-$1.log"; exit 1; }
  sed '/^const CONV_PORT/,$d' "$out/src/main.rs" >"$work/main.head"
  { cat "$work/main.head"; grep -v ConduitWrites "$here/rust_main.rs"; cat "$here/realworld_main.rs"; } >"$out/src/main.rs"
  cargo build -q --offline --message-format=short --manifest-path "$out/Cargo.toml" \
    >"$work/out/realworld-build-$1.log" 2>&1 || { cat "$work/out/realworld-build-$1.log"; exit 1; }
  binary=$(sed -n 's/^name = "\(.*\)"/\1/p' "$out/Cargo.toml" | head -1)
}

# RealWorld's extra columns, added to one case's database. $1 engine, $2 its address
extend() {
  if [ "$1" = sqlite ]; then
    file=${2#Data Source=}; file=${file%%;*}; blob=BLOB; empty="x''"; time=TEXT; date="'2001-01-01 00:00:00'"
  else
    database=$(printf '%s' "$2" | sed -n 's/.*Database=\([^;]*\).*/\1/p')
    blob=bytea; empty="''::bytea"; time=timestamptz; date="'2001-01-01 00:00:00+00'"
  fi
  for add in 'Persons" ADD "Image" TEXT' "Persons\" ADD \"Hash\" $blob NOT NULL DEFAULT $empty" \
    "Persons\" ADD \"Salt\" $blob NOT NULL DEFAULT $empty" 'Articles" ADD "Description" TEXT' \
    'Articles" ADD "Body" TEXT' "Articles\" ADD \"CreatedAt\" $time NOT NULL DEFAULT $date" \
    "Articles\" ADD \"UpdatedAt\" $time NOT NULL DEFAULT $date" \
    "Comments\" ADD \"UpdatedAt\" $time NOT NULL DEFAULT $date"; do
    if [ "$1" = sqlite ]; then sqlite3 "$file" "ALTER TABLE \"$add"
    else docker exec "$container" psql -q -v ON_ERROR_STOP=1 -U postgres -d "$database" -c "ALTER TABLE \"$add"; fi
  done
}

# Per case: the block of $1 named $2, without the return line.
block() { awk -v n="$2" '/^## /{on = ($2 == n); next} on && !/^return: /' "$1"; }

cargo build -q --offline --manifest-path "$root/Cargo.toml" -p conv-app
fail=0
for engine in ${RW_ENGINES:-sqlite postgres}; do
  if [ $engine = sqlite ]; then basis="$work/db"; else start_postgres; fi
  build $engine
  dotnet "$judge" prepare $engine "$basis" "$work/out/rw-$engine.list"
  said="$work/out/rw-said-$engine"; rm -rf "$said"; mkdir -p "$said"
  tab=$(printf '\t')
  while IFS="$tab" read -r name address; do
    case " $(echo $cases) " in
      *" $name "*) ;;
      *) echo "not run" >"$said/$name"; continue ;;
    esac
    extend $engine "$address" </dev/null
    ( cd "$work" && ConnectionStrings__Conduit="$address" "$CARGO_TARGET_DIR/debug/$binary" "$name" \
        >"$said/$name" 2>"$said/$name.err" </dev/null ) ||
      printf 'return: -\nerror: crashed: %s\n' "$(grep -m1 . "$said/$name.err" || true)" >"$said/$name"
  done <"$work/out/rw-$engine.list"
  dotnet "$judge" report $engine "$basis" "$said" "$work/out/rw-$engine.rust"
  same=0; different=0
  for name in $cases; do
    block "$here/expected/$engine.txt" "$name" >"$work/out/want"
    block "$work/out/rw-$engine.rust" "$name" >"$work/out/got"
    if [ -s "$work/out/want" ] && diff "$work/out/want" "$work/out/got" >"$work/out/$engine-$name.diff"; then
      same=$((same+1)); echo "realworld $engine $name: same"
    else
      different=$((different+1)); echo "realworld $engine $name: different"; cat "$work/out/$engine-$name.diff"
    fi
  done
  echo "realworld $engine: $((same+different)) cases, same $same, different $different"
  [ $different = 0 ] || fail=1
  cleanup
done
echo "outputs: $work/out"
exit $fail
