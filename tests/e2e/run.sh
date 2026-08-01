#!/bin/bash
# End-to-end over the release binary, driving the real TUI in a pty.
#
#   cargo build --release && tests/e2e/run.sh
#   BIN=/path/to/fm tests/e2e/run.sh
#
# What this covers that the suite cannot: the whole binary, drawing included.
# The suite sends `AppEvent::Key` to an `App` and reads its state, which is
# faster and more precise; this presses keys on the real thing and reads the
# pixels. Both are worth having, and this one is the reason nothing here mocks
# anything.
#
# What it deliberately leaves out: `T` and `C` actually opening a terminal.
# That opens windows on the desktop of whoever runs it, which is the same
# reason `App::spawn_terminal` exists. Those two get exercised by hand — the
# choice dialog they put up is checked here.
set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
BIN=${BIN:-target/release/fm}
[ -x "$BIN" ] || { echo "no binary at $BIN — cargo build --release first"; exit 1; }
BIN="$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")"
PASS=0
FAIL=0

drive() {   # drive <folder> <dump> <keys...>
    local dir=$1 out=$2
    shift 2
    expect -f "$HERE/drive.exp" "$BIN" "$dir" "$@" > "$out" 2>&1
    pkill -f "$BIN" 2>/dev/null
    return 0
}

check() {   # check <what> <already-evaluated status>
    if [ "$2" = 0 ]; then
        echo "  ok    $1"
        PASS=$((PASS + 1))
    else
        echo "  FAIL  $1"
        FAIL=$((FAIL + 1))
    fi
}

on_screen() { python3 "$HERE/screen.py" "$1" | grep -qF "$2"; }

D=$(mktemp -d)
T=$(mktemp -d)

echo "== t runs a command and the listing shows what it did"
drive "$D" "$T/1" 't' 'touch made-by-fm.txt' '\r' 'wait:1.2'
[ -f "$D/made-by-fm.txt" ]
check "the command ran in the folder of the middle column" $?
on_screen "$T/1" "made-by-fm.txt"
check "the listing was reread and shows the new file" $?

echo "== the output comes back into the box"
drive "$D" "$T/2" 't' 'echo hello-from-the-command' '\r' 'wait:1.2'
on_screen "$T/2" "hello-from-the-command"
check "what the command wrote is in the report" $?

echo "== a command that fails says so"
drive "$D" "$T/3" 't' 'ls /no/such/folder' '\r' 'wait:1.2'
python3 "$HERE/screen.py" "$T/3" | grep -qiE 'exit|failed'
check "the exit status is in the title" $?

echo "== nothing runs until Enter"
drive "$D" "$T/4" 't' 'touch MUST-NOT-EXIST.txt' 'wait:0.8'
[ ! -f "$D/MUST-NOT-EXIST.txt" ]
check "the dialog is open and nothing has run" $?
on_screen "$T/4" "Run command"
check "the dialog is titled Run command" $?

echo "== T and C ask where before opening anything"
drive "$D" "$T/5" 'T' 'wait:0.8'
on_screen "$T/5" "split right"
check "T offers the split to the right" $?
on_screen "$T/5" "split down"
check "T offers the split below" $?
drive "$D" "$T/6" 'C' 'wait:0.8'
on_screen "$T/6" "Claude"
check "C puts up its own choice dialog" $?

echo "== the shortcut box at 90x25, where it barely fits"
ROWS=25 COLS=90 expect -f "$HERE/drive.exp" "$BIN" "$D" '?' 'wait:0.8' > "$T/7" 2>&1
pkill -f "$BIN" 2>/dev/null
ROWS=25 COLS=90 python3 "$HERE/screen.py" "$T/7" | grep -q 'q  \^c'
check "q ^c quit, the last row, is still inside the box" $?

rm -rf "$D" "$T"
echo
echo "== $PASS ok, $FAIL failed"
[ "$FAIL" = 0 ]
