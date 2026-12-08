#!/usr/bin/env bash
# Verifies that the repository rule's generated applet headers match the
# canonical APPLETS data: applet_tables.h and NUM_APPLETS.h are byte-identical
# to the pinned 1.38.0 goldens, and applets.h contains exactly the same 404
# applet names (no stale IF_* gating or hand-edited copies).
set -euo pipefail

applets_h="$1"
tables_h="$2"
num_h="$3"
golden_tables="$4"
golden_num="$5"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

cmp "$tables_h" "$golden_tables"
cmp "$num_h" "$golden_num"

if ! grep -qx '#define NUM_APPLETS 404' "$num_h"; then
    echo "NUM_APPLETS.h must define NUM_APPLETS 404" >&2
    exit 1
fi

count="$(grep -cE '^APPLET(_ODDNAME|_NOEXEC|_NOFORK|_SCRIPTED)?\(' "$applets_h" || true)"
if [ "$count" -ne 404 ]; then
    echo "applets.h must contain 404 APPLET entries, got $count" >&2
    exit 1
fi

sed -nE 's/^APPLET(_ODDNAME|_NOEXEC|_NOFORK|_SCRIPTED)?\(([^,]+),.*/\2/p' "$applets_h" |
    sort >"$work/applets.names"
sed -nE 's/^"([^"]*)" "\\0"$/\1/p' "$golden_tables" |
    sort >"$work/golden.names"

if ! diff -u "$work/golden.names" "$work/applets.names"; then
    echo "applets.h names do not match applet_tables.h" >&2
    exit 1
fi
