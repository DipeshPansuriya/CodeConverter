#!/bin/sh
# Row 3038: convert both Angular projects, then type check and build each.
#   spikes/a2/run.sh <codeconverter binary> <folder holding fixtures/>
# Downloads only what the generated package.json names, with no install scripts.
set -u
here=$(cd "$(dirname "$0")" && pwd)
for pair in "sample fixtures/cache/angular-realworld-example-app" "shapes fixtures/angular/shapes/web"; do
  set -- "$1" "$2" $pair
  out="$here/$3"
  echo "== $3"
  "$1" convert "$2/$4" --out "$out"
  echo "convert exit $?"
  (
    cd "$out" || exit 1
    if [ -f package-lock.json ]; then npm ci --ignore-scripts --no-audit --no-fund
    else npm install --ignore-scripts --save-exact --no-audit --no-fund; fi
    npx --no-install tsc --noEmit; echo "tsc exit $?"
    npx --no-install vite build; echo "vite build exit $?"
  )
done
