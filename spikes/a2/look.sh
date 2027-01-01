#!/bin/sh
# Row 3050: convert the sample and the planted app, point the sample's one
# outside address at the loopback API (in this test copy only), and build both.
#   spikes/a2/look.sh <codeconverter binary>
cd "$(dirname "$0")" || exit 1
rm -rf look/web look/hooks
"$1" convert ../../fixtures/cache/angular-realworld-example-app --out "$PWD/look/web" | grep -E '^(Components|Template|Services|Routes)'
"$1" convert ../../fixtures/angular/hooks --out "$PWD/look/hooks" | grep -E '^(Components|Template|Services)'
sed -i '' 's#https://api.realworld.show/api#http://127.0.0.1:4310/api#' look/web/src/app/core/interceptors/api.interceptor.ts
for d in web hooks; do
  (
    cd "look/$d" || exit 1
    if [ -f package-lock.json ]; then npm ci --ignore-scripts --no-audit --no-fund | tail -1
    else npm install --ignore-scripts --save-exact --no-audit --no-fund | tail -1; fi
    npx --no-install tsc --noEmit; echo "tsc exit $?"
    npx --no-install vite build | grep -E 'built|rror'
  )
done
