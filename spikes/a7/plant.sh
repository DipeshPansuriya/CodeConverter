#!/bin/sh
# Row 3067: four differences planted in a copy of the converted sample, to show
# that compare.mjs finds each one: a text, a missing header, a wrong redirect,
# an extra request.
#   spikes/a7/plant.sh <converted sample with node_modules> <new folder>
set -eu
cp -cR "$1" "$2"
cd "$2"
# $1 file pattern, $2 what to find, $3 what to put
plant() {
  file=$(grep -rlF -- "$2" src | grep -E "$1" | head -1)
  [ -n "$file" ] || { echo "not found: $2"; exit 1; }
  PLANT_FROM="$2" PLANT_TO="$3" perl -0pi -e 's/\Q$ENV{PLANT_FROM}\E/$ENV{PLANT_TO}/' "$file"
  echo "planted in $file"
}
plant 'footer' 'RealWorld OSS Project' 'RealWorld Project'
plant 'token\.interceptor' 'Authorization:' "'X-Planted':"
plant 'auth\.component' "navigate(['/'])" "navigate(['/settings'])"
printf "\nvoid fetch('http://127.0.0.1:4310/api/tags?planted=1');\n" >> src/main.ts
npx --no-install vite build 2>&1 | grep -E 'built in|rror'
