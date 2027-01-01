#!/bin/sh
# Row 3067: fixtures/angular/hooks built by the real Angular (in the box of
# spikes/a2/old.sh), and the converted one, each with a door to its HTML
# cleaner for spikes/a7/cleaner.mjs. Test copies only.
#   spikes/a7/hooks.sh <work folder with node_modules> <converted hooks folder>
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(cd "$1" && pwd -P)
new=$(cd "$2" && pwd -P)
rm -rf "$work/src"
cp -R "$root/fixtures/angular/hooks/src" "$work/src"
# The package the converter does not know: a guard that says no.
printf 'export const allow = () => false;\n' > "$work/src/company-auth.ts"
python3 -I - "$work" <<'P'
import json, pathlib, re, sys
w = pathlib.Path(sys.argv[1])
build = {'builder': '@angular/build:application', 'options': {'outputPath': {'base': 'dist/hooks'}, 'index': 'src/index.html', 'polyfills': [], 'tsConfig': 'tsconfig.app.json', 'browser': 'src/main.ts'}, 'configurations': {'production': {'optimization': {'fonts': False}, 'outputHashing': 'all'}}}
(w / 'angular.json').write_text(json.dumps({'version': 1, 'cli': {'analytics': False}, 'projects': {'hooks': {'projectType': 'application', 'root': '', 'sourceRoot': 'src', 'architect': {'build': build}}}}))
(w / 'tsconfig.json').write_text(json.dumps({'compilerOptions': {'strict': True, 'target': 'ES2022', 'module': 'ES2022', 'moduleResolution': 'bundler', 'experimentalDecorators': True, 'useDefineForClassFields': False, 'skipLibCheck': True, 'lib': ['ES2022', 'dom'], 'paths': {'company-auth': ['./src/company-auth']}}}))
(w / 'tsconfig.app.json').write_text(json.dumps({'extends': './tsconfig.json', 'compilerOptions': {'types': []}, 'files': ['src/main.ts']}))
main = (w / 'src/main.ts').read_text()
main = main.replace('bootstrapApplication(AppComponent, { providers: [provideRouter(routes)] });', 'bootstrapApplication(AppComponent, { providers: [provideRouter(routes)] }).then((app) => {\n  const clean = app.injector.get(DomSanitizer);\n  (window as any).theirClean = (html: string) => clean.sanitize(SecurityContext.HTML, html);\n});')
(w / 'src/main.ts').write_text("import { SecurityContext } from '@angular/core';\nimport { DomSanitizer } from '@angular/platform-browser';\n" + main)
P
mkdir -p "$work/home" "$work/tmp"
node=$(command -v node)
(cd "$work" && env -i PATH="${node%/*}:/usr/bin:/bin" HOME="$work/home" TMPDIR="$work/tmp" NG_CLI_ANALYTICS=false CI=1 \
  sandbox-exec -f "$root/spikes/a2/old.sb" -D WORK="$work" -D NODE="$node" \
  "$node" node_modules/@angular/cli/bin/ng.js build --configuration production | grep -iE 'error|complete')
printf "import { sanitizeHtml } from './ng/html';\n(window as any).ourClean = sanitizeHtml;\n" >> "$new/src/main.ts"
cd "$new" && npx --no-install vite build 2>&1 | grep -E 'built in|rror'
