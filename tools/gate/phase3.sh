#!/usr/bin/env bash
# The Phase 3 gate (docs/phases/phase-3-review.md), run in one go, with a table
# of what was measured at the end.
#
#   bash tools/gate/phase3.sh            # everything
#   bash tools/gate/phase3.sh --core     # the Rust tests only
#   bash tools/gate/phase3.sh --ui       # the browser tests only
#
# Item 1, speed budgets on a 90-minute service with 1,500 lines:
#   core:      ss-app phase3::budgets (optimised: --cargo-profile startup, as the
#              app ships; a debug build gets headroom for opening)
#   interface: ui phase3-gate.e2e.ts @timing, and transcript.e2e.ts's keystroke
#              test, on the same fixture (?mockFixture=service90)
# Item 2, boundary changes never lose text: ss-app phase3::boundaries, P3-04's
#   ss-store nudge-and-back test and ss-app cuts::tests.
# Item 3, kill tests while editing: ss-app phase3::kill, P3-05's typing kill test.
# Item 5, keyboard only, import to Publish: ui phase3-gate.e2e.ts (browser project).
#
# The browser tests build the interface with the mock core and serve it on
# PW_PORT (default 4398 here). Memory is measured on Linux as the core's peak
# resident set and the page's JS heap; the real check is on Windows, with the
# whole app and WebView2.
set -uo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root" || exit 1
logs="$(mktemp -d)"
trap 'rm -rf "$logs"' EXIT
export CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
export PW_PORT="${PW_PORT:-4398}"

core=1
ui=1
case "${1:-}" in
--core) ui=0 ;;
--ui) core=0 ;;
"") ;;
*)
	echo "usage: $0 [--core | --ui]" >&2
	exit 2
	;;
esac

failed=0
run() {
	local name="$1"
	shift
	echo "== $name"
	if "$@" >"$logs/$name.log" 2>&1; then
		echo "   passed"
	else
		echo "   FAILED (log below)"
		tail -n 60 "$logs/$name.log"
		failed=1
	fi
}

if [ "$core" = 1 ]; then
	run core-budgets cargo nextest run -p ss-app --cargo-profile startup --locked --no-capture \
		-E 'test(/^phase3::budgets::/)'
	run core-boundaries cargo nextest run -p ss-app --cargo-profile startup --locked --no-capture \
		-E 'test(/^phase3::boundaries::/) | test(/^phase3::fixture::/) | test(/^cuts::tests::/)'
	run store-boundaries cargo nextest run -p ss-store --cargo-profile startup --locked --no-capture \
		--test cuts
	run core-kill cargo nextest run -p ss-app --cargo-profile startup --locked --no-capture \
		-E 'test(/^phase3::kill::/) | test(typing_killed_loses_at_most_the_keystroke_being_saved)'
fi

if [ "$ui" = 1 ]; then
	run ui-timing pnpm --dir ui exec playwright test --project timing --no-deps --reporter=line \
		phase3-gate.e2e.ts transcript.e2e.ts -g '@timing'
	run ui-keyboard pnpm --dir ui exec playwright test --project browser --reporter=line \
		phase3-gate.e2e.ts
fi

# The table: every `GATE3 |` row the tests printed, and the passes they reported.
echo
echo "Phase 3 gate: measured"
cat "$logs"/*.log 2>/dev/null |
	grep -o 'GATE3 |.*' |
	sed 's/^GATE3 | //' |
	awk -F' [|] ' '{ printf "%-11s | %-62s |", $1, $2; for (i = 3; i <= NF; i++) printf " %s |", $i; printf "\n" }'
echo
grep -h "keystroke at 1,500 lines (ms)" "$logs"/*.log 2>/dev/null | sed 's/^/interface   | /'
echo
echo "Tests:"
for log in "$logs"/*.log; do
	[ -e "$log" ] || continue
	name="$(basename "$log" .log)"
	summary="$(grep -E 'Summary \[|^ +[0-9]+ (passed|failed)' "$log" | tail -n 2 | tr -s ' ' | tr '\n' ' ')"
	echo "  $name: $summary"
done
exit "$failed"
