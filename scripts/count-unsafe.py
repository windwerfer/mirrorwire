#!/usr/bin/env python3
"""Count unsafe code lines of a directory of .rs files (D15 reports). usage: scripts/count-unsafe.py [dir]
A site runs from the `unsafe` keyword to the end of its block or statement; an `unsafe fn` counts whole."""
import re,sys,glob
total=0
for f in sorted(glob.glob((sys.argv[1] if len(sys.argv) > 1 else 'crates/mirrorwire-windows/src/sys') + '/*.rs')):
    lines=open(f).read().split('\n')
    i=0
    while i<len(lines):
        l=lines[i]
        code=l.split('//')[0]
        if 'unsafe' in code and not code.strip().startswith('//!'):
            # find extent: until braces balance (from first '{' or until ';' at depth 0)
            depth=0; started=False; j=i; n=0
            while j<len(lines):
                c=lines[j].split('//')[0]
                n+=1
                for ch in c:
                    if ch=='{': depth+=1; started=True
                    elif ch=='}': depth-=1
                if (started and depth<=0) or (not started and c.rstrip().endswith(';')):
                    break
                j+=1
            print(f"{f}:{i+1}  {n} lines  {code.strip()[:70]}")
            total+=n; i=j
        i+=1
print("TOTAL",total)
