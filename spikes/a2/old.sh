#!/bin/sh
# Row 3067: builds the old Angular app, on a copy, in a box. The theme and the
# pictures are in a submodule that is not fetched: both apps get an empty one.
#   spikes/a2/old.sh <angular project> <work folder holding node_modules> [api]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=$(cd "$2" && pwd -P)
cp -R "$1/src" "$1/angular.json" "$1/tsconfig.json" "$1/tsconfig.app.json" "$work/"
mkdir -p "$work/realworld/assets/media" "$work/realworld/assets/theme" "$work/home" "$work/tmp"
: > "$work/realworld/assets/theme/styles.css"
[ -z "${3:-}" ] || sed -i '' "s#https://api.realworld.show/api#$3/api#" "$work/src/app/core/interceptors/api.interceptor.ts"
# No fonts fetched into the build, no usage numbers sent.
python3 -I - "$work/angular.json" <<'P'
import json, sys
d = json.load(open(sys.argv[1]))
d['cli'] = {'analytics': False}
for p in d['projects'].values():
    p['architect']['build']['configurations']['production']['optimization'] = {'fonts': False}
    p['architect']['build']['configurations']['production'].pop('budgets', None)
json.dump(d, open(sys.argv[1], 'w'), indent=1)
P
cd "$work"
node=$(command -v node)
env -i PATH="${node%/*}:/usr/bin:/bin" HOME="$work/home" TMPDIR="$work/tmp" NG_CLI_ANALYTICS=false CI=1 \
  sandbox-exec -f "$here/old.sb" -D WORK="$work" -D NODE="$node" \
  "$node" node_modules/@angular/cli/bin/ng.js build --configuration production
