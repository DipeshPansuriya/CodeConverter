#!/bin/sh
# Rows 3050 and 3057: the planted app in Chrome, then every screen of the
# sample against the converted API (which must listen on 127.0.0.1:4310).
cd "$(dirname "$0")" || exit 1
node look.mjs look/hooks/dist 4301 & planted=$!
node look.mjs look/web/dist 4300 http://127.0.0.1:4310 & web=$!
sleep 1
node planted.mjs
[ "$1" = screens ] && node screens.mjs > look/screens.jsonl && python3 -I screens.py
kill $planted $web
