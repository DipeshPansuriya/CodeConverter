#!/bin/sh
# Row 3050: the changed converter into the test copy, both outputs made again.
cd "$(dirname "$0")/../.." || exit 1
T=$(ls -d "$TMPDIR"/arjun3050/copy.*)
rm -rf "$T/crates/conv-angular"; cp -cR crates/conv-angular "$T/crates/"; find "$T/crates/conv-angular" -type f -exec touch {} +
(cd "$T" && CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_OPT_LEVEL=1 CARGO_NET_OFFLINE=true CARGO_BUILD_JOBS=2 cargo build -p conv-app 2>&1 | grep -E '^error|-->.*rs|Finished')
spikes/a2/look.sh "$T/target/debug/codeconverter" 2>&1 | grep -E '^(Comp|Temp|Serv|Rout)|TS[0-9]|exit|rror' | head -30
