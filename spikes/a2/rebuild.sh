#!/bin/sh
# Row 3050: the runtime in hand put into the looked-at output, and built again.
cd "$(dirname "$0")" || exit 1
cp ../../crates/conv-angular/runtime/*.ts ../../crates/conv-angular/runtime/*.tsx "$1"/src/ng/ 2>/dev/null || cp ../../crates/conv-angular/runtime/*.ts ../../crates/conv-angular/runtime/*.tsx "$1"/src/
cd "$1" && npx --no-install tsc --noEmit; npx --no-install vite build 2>&1 | tail -1
