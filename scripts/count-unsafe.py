#!/usr/bin/env python3
"""Count unsafe code lines of a directory of .rs files (D15 reports). usage: scripts/count-unsafe.py [dir]
A site runs from the `unsafe` keyword to the end of its block or statement; an `unsafe fn` counts whole."""
import os,re,sys,tempfile
from pathlib import Path

def safe_path(arg, want_dir=False):
    """Resolve a command-line path and accept it only inside an allowed base directory.

    Allowed: the current directory, the repository, the system temp directory and any directory
    listed in MIRRORWIRE_SCRIPT_BASE (os.pathsep separated). Anything else, or a path of the
    wrong kind, ends the script with an error (same rule as scripts/run-stats.py).
    """
    bases = [Path.cwd(), Path(__file__).resolve().parent.parent, Path(tempfile.gettempdir())]
    bases += [Path(b) for b in os.environ.get("MIRRORWIRE_SCRIPT_BASE", "").split(os.pathsep) if b]
    resolved = Path(arg).resolve()
    if not any(resolved.is_relative_to(b.resolve()) for b in bases):
        sys.exit(f"{arg}: outside the allowed directories (cwd, repo, temp, MIRRORWIRE_SCRIPT_BASE)")
    if not (resolved.is_dir() if want_dir else resolved.is_file()):
        sys.exit(f"{arg}: not a {'directory' if want_dir else 'regular file'}")
    return resolved

total=0
root=safe_path(sys.argv[1] if len(sys.argv) > 1 else 'crates/mirrorwire-windows/src/sys', want_dir=True)
for f in sorted(root.glob('*.rs')):
    lines=f.read_text().split('\n')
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
