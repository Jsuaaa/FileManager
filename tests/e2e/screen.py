#!/usr/bin/env python3
"""Rebuilds the final screen out of what `fm` wrote to the pty.

    screen.py <dump>              prints the screen
    screen.py <dump> <text>...    prints SI/NO per text, looked up on that screen

It is needed because ratatui redraws by differences: it only sends the cells
that changed, so looking a string up in the raw stream fails as soon as one of
its cells already matched whatever was underneath, and the text arrives split
by a cursor move. Applying the positioning is what gives back what is really on
screen.

ROWS and COLS have to match the ones `drive.exp` gave the pty.
"""
import os
import re
import sys

ROWS = int(os.environ.get('ROWS', 30))
COLS = int(os.environ.get('COLS', 100))
CSI = re.compile(r'\x1b\[([0-9;?]*)([a-zA-Z])')


def render(data: str, rows: int = ROWS, cols: int = COLS) -> list[str]:
    grid = [[' '] * cols for _ in range(rows)]
    row = col = 0
    i = 0
    while i < len(data):
        ch = data[i]
        if ch == '\x1b':
            m = CSI.match(data, i)
            if not m:
                i += 2      # ESC ( B and friends: two bytes and move on
                continue
            args, cmd = m.group(1), m.group(2)
            nums = [int(x) for x in args.split(';') if x.isdigit()]
            if cmd == 'H':          # cursor position
                row = (nums[0] - 1) if nums else 0
                col = (nums[1] - 1) if len(nums) > 1 else 0
            elif cmd == 'J' and nums and nums[0] == 2:      # clear screen
                grid = [[' '] * cols for _ in range(rows)]
            elif cmd == 'K':                                # clear to end of line
                for x in range(col, cols):
                    grid[row][x] = ' '
            i = m.end()
            continue
        if ch == '\n':
            row, col = row + 1, 0
        elif ch == '\r':
            col = 0
        elif ch >= ' ':
            if 0 <= row < rows and 0 <= col < cols:
                grid[row][col] = ch
            col += 1
        i += 1
    return [''.join(r).rstrip() for r in grid]


def main() -> None:
    raw = open(sys.argv[1], 'rb').read().decode('utf-8', 'replace')
    screen = '\n'.join(render(raw))
    terms = sys.argv[2:]
    if not terms:
        print(screen)
        return
    for term in terms:
        print(('SI  ' if term in screen else 'NO  ') + term)


if __name__ == '__main__':
    main()
