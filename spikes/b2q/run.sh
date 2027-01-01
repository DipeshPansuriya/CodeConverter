#!/bin/sh
# Row 2905: the same rows from EF and from the converted handlers, on SQLite and
# PostgreSQL (throwaway container, removed at the end). Rust makes no table.
#   ./run.sh            B2Q_WORK (default: a new temporary folder) holds everything built
# B2Q_ENGINES="sqlserver" (row 3004) judges SQL Server too, on spikes/b2sql's throwaway one;
# the default is "sqlite postgres". Never run PostgreSQL and SQL Server side by side.
# Needs fixtures/cache for the RealWorld part.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work=${B2Q_WORK:-$(mktemp -d)}
mkdir -p "$work/out" "$work/nuget" "$work/db"
export NUGET_PACKAGES="$work/nuget" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"
export DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1 MSBUILDDISABLENODEREUSE=1
# Restored from this Mac's own package folder: nothing is downloaded.
feed=${B2Q_FEED:-$HOME/.nuget/packages}
container=
engines=${B2Q_ENGINES:-sqlite postgres}
db="$root/spikes/b2sql/db.sh"
server=
cleanup() {
  [ -z "$container" ] || docker rm -f "$container" >/dev/null
  [ -z "$server" ] || "$db" stop
  server=
}
trap cleanup EXIT
trap 'exit 130' INT TERM

for judge in judge judge-built judge-rw judge-json judge-layers judge-specs; do
  dotnet build "$here/$judge" -c Release -v q --source "$feed" \
    --artifacts-path "$work/$judge" >"$work/out/$judge-build.log" 2>&1 ||
    { cat "$work/out/$judge-build.log"; exit 1; }
done
cargo build -q --offline --manifest-path "$root/Cargo.toml" -p conv-app

# Converts $1 into $2, puts $3 in place of the generated `main`, and runs it.
converted() {
  rm -rf "$2"
  cargo run -q --offline --manifest-path "$root/Cargo.toml" -p conv-app -- \
    convert "$1" --out "$2" --no-llm >"$work/out/convert.log" 2>&1 || true
  # The command also ends with a failure when functions are left for a person.
  grep -q "new project compiles" "$work/out/convert.log" || { cat "$work/out/convert.log"; exit 1; }
  # A stand-in for the login rules, in this copy only: the claim comes from the run.
  perl -0pi -e 's/(pub fn signed_in_claims\([^\n]*\{\n)    SIGNED_IN\.try_with\(Clone::clone\)\.unwrap_or_default\(\)\n/$1    std::env::var("B2Q_CLAIM").ok().map(|v| ("sub".to_owned(), v)).into_iter().collect()\n/' "$2/src/conv_db.rs"
  # Only a project with login has the function: there the stand-in must have gone in.
  ! grep -q "fn signed_in_claims" "$2/src/conv_db.rs" || grep -q B2Q_CLAIM "$2/src/conv_db.rs" ||
    { echo "the sign-in stand-in did not match the generated conv_db.rs"; exit 1; }
  perl -pi -e 's/^async fn conv_on_error/pub async fn conv_on_error/' "$2/src/conv_routes.rs"
  sed '/^const CONV_PORT/,$d' "$2/src/main.rs" >"$2/main.head"
  cat "$2/main.head" "$3" >"$2/src/main.rs"
  cargo run -q --offline --manifest-path "$2/Cargo.toml"
}

fail=0
compare() {
  if diff "$work/out/$1.ef" "$work/out/$1.rust" >"$work/out/$1.diff"; then
    echo "$1: same as EF ($(wc -l <"$work/out/$1.ef" | tr -d ' ') lines)"
  else
    echo "$1: DIFFERENT"; cat "$work/out/$1.diff"; fail=1
  fi
}

# Row 2930: built queries. A case the converter refuses is a stub: it is printed
# as `refused`, taken out of the compare and listed with its reason.
built() { # engine address
  name="built-$1"
  B2_ADDRESS="$2" dotnet "$work/judge-built/bin/judge/release/judge.dll" "$1" env >"$work/out/$name.ef-all"
  rm -rf "$work/built" && cp -R "$here/app-built" "$work/built"
  [ "$1" = sqlite ] || of "$1" "$work/built"
  (export ConnectionStrings__Shop="$2"
   converted "$work/built" "$work/out/$name" "$here/built_main.rs") >"$work/out/$name.rust-all"
  for side in ef rust; do
    awk 'NR==FNR { if (/: refused [A-Za-z]+$/) skip[FNR] = 1; next } !(FNR in skip)' \
      "$work/out/$name.rust-all" "$work/out/$name.$side-all" >"$work/out/$name.$side"
  done
  compare "$name"
  sed -n 's/.*: refused \([A-Za-z]*\)$/\1/p' "$work/out/$name.rust-all" | sort | uniq -c |
    while read -r cases method; do
      why=$(sed -n "s/.*unimplemented!(\"\(BE-[A-Z0-9]*\): ReadsController\.$method .*/\1/p" "$work/out/$name/src/Reads.rs")
      echo "$method $why $cases"
    done >"$work/out/$name.refused"
  if diff "$here/built-refused.txt" "$work/out/$name.refused" >"$work/out/$name.refused.diff"; then
    echo "$name: refused as listed in built-refused.txt (method, reason, cases)"
  else
    echo "$name: REFUSED LIST CHANGED"; cat "$work/out/$name.refused.diff"; fail=1
  fi
}

# Row 2996: controller, service, repository, context. Every call must be answered.
layers() { # engine address
  name="layers-$1"
  B2_ADDRESS="$2" dotnet "$work/judge-layers/bin/judge/release/judge.dll" "$1" env >"$work/out/$name.ef"
  rm -rf "$work/layers" && cp -R "$here/app-layers" "$work/layers"
  [ "$1" = sqlite ] || of "$1" "$work/layers"
  (export ConnectionStrings__Shop="$2"
   converted "$work/layers" "$work/out/$name" "$here/layers_main.rs") >"$work/out/$name.rust"
  compare "$name"
}

# Row 3028: Ardalis specifications run through the package's repository.
specs() { # engine address
  name="specs-$1"
  B2_ADDRESS="$2" dotnet "$work/judge-specs/bin/judge/release/judge.dll" "$1" env >"$work/out/$name.ef"
  rm -rf "$work/specs" && cp -R "$here/app-specs" "$work/specs"
  [ "$1" = sqlite ] || of "$1" "$work/specs"
  (export ConnectionStrings__Shop="$2"
   converted "$work/specs" "$work/out/$name" "$here/specs_main.rs") >"$work/out/$name.rust"
  compare "$name"
}

# Whether `B2Q_ONLY` leaves this part in.
wants() { case "${B2Q_ONLY:-}" in ""|realworld|"$1") return 0 ;; *) return 1 ;; esac; }

sqlserver() {
  sed -i.bak 's/UseSqlite/UseSqlServer/' "$1/Program.cs" && rm "$1/Program.cs.bak"
  sed -i.bak 's/EntityFrameworkCore.Sqlite"/EntityFrameworkCore.SqlServer"/' "$1/app.csproj" && rm "$1/app.csproj.bak"
}

npgsql() {
  sed -i.bak 's/UseSqlite/UseNpgsql/' "$1/Program.cs" && rm "$1/Program.cs.bak"
  sed -i.bak 's/Microsoft.EntityFrameworkCore.Sqlite" Version="10.0.15"/Npgsql.EntityFrameworkCore.PostgreSQL" Version="10.0.4"/' \
    "$1/app.csproj" && rm "$1/app.csproj.bak"
}

of() { if [ "$1" = postgres ]; then npgsql "$2"; else sqlserver "$2"; fi; }

# The JSON text of single values, through the writer every answer goes through.
rm -rf "$work/app" && cp -R "$here/app" "$work/app"
dotnet "$work/judge-json/bin/judge/release/judge.dll" >"$work/out/json.ef"
converted "$work/app" "$work/out/json" "$here/json_main.rs" >"$work/out/json.rust"
compare json

[ "${B2Q_ONLY:-}" != json ] || exit $fail

# B2Q_ONLY=realworld: skip the planted models. B2Q_ONLY=built|layers|specs: that one only.
[ "${B2Q_ONLY:-}" = realworld ] || for engine in $engines; do
  rm -rf "$work/app" && cp -R "$here/app" "$work/app"
  if [ "$engine" = sqlserver ]; then
    sqlserver "$work/app"
    server=1
    envfile=$("$db" start)
    . "$envfile"
    address="$B2SQL_CONNECTION;Database=shop"
  elif [ "$engine" = postgres ]; then
    npgsql "$work/app"
    password=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
    container="b2q-pg-$$"
    POSTGRES_PASSWORD="$password" docker run -d --rm --pull never --name "$container" \
      --tmpfs /var/lib/postgresql/data -e POSTGRES_PASSWORD -p 127.0.0.1:0:5432 \
      sha256:3950ad7c3148ca2175ef1b6c36c9efbf78957ae8fbe8b3a5d7c35af50500382f >/dev/null
    port=$(docker port "$container" 5432 | head -1 | sed 's/.*://')
    tries=0; until docker exec "$container" pg_isready -q -h 127.0.0.1; do
      tries=$((tries+1)); [ $tries -lt 60 ] || { echo "PostgreSQL did not start"; exit 1; }; sleep 1; done
    address="Host=127.0.0.1;Port=$port;Username=postgres;Password=$password;Database=shop"
  else
    rm -f "$work/db/"*.db
    address="Data Source=$work/db/shop.db"
  fi
  if wants planted; then
    B2_ADDRESS="$address" dotnet "$work/judge/bin/judge/release/judge.dll" "$engine" env \
      "$work/out/planted-$engine.sql" >"$work/out/planted-$engine.ef"
    (export ConnectionStrings__Shop="$address"
     converted "$work/app" "$work/out/planted-$engine" "$here/rust_main.rs") >"$work/out/planted-$engine.rust"
    compare "planted-$engine"
  fi
  if [ "$engine" != sqlite ]; then
    ! wants built || built "$engine" "$(echo "$address" | sed 's/Database=shop/Database=built/')"
    ! wants layers || layers "$engine" "$(echo "$address" | sed 's/Database=shop/Database=layers/')"
    ! wants specs || specs "$engine" "$(echo "$address" | sed 's/Database=shop/Database=specs/')"
  else
    ! wants built || built sqlite "Data Source=$work/db/built.db"
    ! wants layers || layers sqlite "Data Source=$work/db/layers.db"
    ! wants specs || specs sqlite "Data Source=$work/db/specs.db"
  fi
  cleanup; container=
done

wants planted || { echo "outputs: $work/out"; exit $fail; }

# RealWorld names SQLite, so its handler runs there only.
case " $engines " in *" sqlite "*) ;; *) echo "outputs: $work/out"; exit $fail ;; esac
rm -f "$work/db/realworld.db"
address="Data Source=$work/db/realworld.db"
dotnet "$work/judge-rw/bin/judge/release/judge.dll" "$address" >"$work/out/realworld-sqlite.ef"
(export ConnectionStrings__Conduit="$address"
 converted "$root/fixtures/cache/aspnetcore-realworld-example-app" "$work/out/realworld" "$here/rw_main.rs") >"$work/out/realworld-sqlite.rust"
compare realworld-sqlite
echo "outputs: $work/out"
exit $fail
