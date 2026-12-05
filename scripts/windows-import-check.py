#!/usr/bin/env python3
"""Assert that a built Windows exe imports nothing that needs a newer Windows than the viewer.

The Windows presenter (decision D28) needs Windows 10 build 19041, but the same exe is also the
viewer and must still START on every Windows 10 the viewer supports (1507 and later). A Win32
function the exe imports statically that the OS does not have stops the whole exe from loading,
viewer included, so this reads the PE import table (normal and delay-load) and fails when:

  * a DLL outside the known system / bundled list is imported, or
  * a function that arrived after Windows 10 1507 is imported (DENY below).

WinRT classes are activated by name at run time and never appear here. The `windows` crate
imports Win32 functions through raw-dylib, so every function it uses is in this table.
Prints the whole table (also to $GITHUB_STEP_SUMMARY) so a reviewer can read it.

usage: scripts/windows-import-check.py <exe> [--print-only]
"""
import os
import re
import struct
import sys
import tempfile
from pathlib import Path

# Imported by name. Everything here exists on Windows 10 1507 (or earlier) - checked against the
# Microsoft "Requirements" tables when the list was written. Patterns, case-insensitive.
ALLOWED_DLLS = [
    r"kernel32", r"user32", r"gdi32", r"advapi32", r"shell32", r"ole32", r"oleaut32", r"ntdll",
    r"ws2_32", r"mswsock", r"bcrypt", r"bcryptprimitives", r"crypt32", r"secur32", r"userenv",
    r"dwmapi", r"shcore", r"d3d11", r"dxgi", r"d3d12", r"d3dcompiler_47", r"combase", r"imm32",
    r"comdlg32", r"winmm", r"iphlpapi", r"setupapi", r"version", r"uxtheme", r"opengl32",
    r"propsys", r"dnsapi", r"netapi32", r"ncrypt", r"wintrust", r"cfgmgr32", r"hid", r"msimg32",
    r"shlwapi", r"comctl32", r"dbghelp", r"powrprof", r"rpcrt4", r"wldap32", r"normaliz",
    r"api-ms-win-[a-z0-9-]+", r"vcruntime140(_1)?", r"msvcp140", r"ucrtbase",
    r"(av[a-z]+|sw[a-z]+)-\d+",  # the bundled FFmpeg DLLs
]

# Functions that were added after Windows 10 1507 (build 10240): importing one statically would
# stop the exe from loading there. Add to this list when a new Win32 call is used.
DENY = {
    # Windows 10 1607
    "SetProcessDpiAwarenessContext", "GetDpiForWindow", "GetDpiForSystem", "GetSystemMetricsForDpi",
    "AdjustWindowRectExForDpi", "EnableNonClientDpiScaling", "SetThreadDpiAwarenessContext",
    "GetThreadDpiAwarenessContext", "GetAwarenessFromDpiAwarenessContext",
    "IsValidDpiAwarenessContext", "AreDpiAwarenessContextsEqual", "GetWindowDpiAwarenessContext",
    "SetThreadDescription", "GetThreadDescription",
    # Windows 10 1703 and later
    "SetProcessDpiAwarenessContext", "GetDpiAwarenessContextForProcess",
    # Windows 10 1809
    "InjectSyntheticPointerInput", "CreateSyntheticPointerDevice", "DestroySyntheticPointerDevice",
    "CreatePseudoConsole", "ClosePseudoConsole", "ResizePseudoConsole",
}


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


def read_pe(path):
    data = safe_path(path).read_bytes()
    if data[:2] != b"MZ":
        raise SystemExit(f"{path}: not a PE file")
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe:pe + 4] != b"PE\0\0":
        raise SystemExit(f"{path}: no PE header")
    nsec, = struct.unpack_from("<H", data, pe + 6)
    opt_size, = struct.unpack_from("<H", data, pe + 20)
    opt = pe + 24
    magic, = struct.unpack_from("<H", data, opt)
    if magic == 0x20B:
        ptr_size, dd = 8, opt + 112
    elif magic == 0x10B:
        ptr_size, dd = 4, opt + 96
    else:
        raise SystemExit(f"{path}: unknown optional header {magic:#x}")
    sections = []
    sec = opt + opt_size
    for i in range(nsec):
        vsize, va, rsize, raw = struct.unpack_from("<IIII", data, sec + i * 40 + 8)
        sections.append((va, max(vsize, rsize), raw))
    return data, dd, ptr_size, sections


def rva(sections, r):
    for va, size, raw in sections:
        if va <= r < va + size:
            return raw + (r - va)
    raise SystemExit(f"bad RVA {r:#x}")


def cstr(data, off):
    end = data.index(b"\0", off)
    return data[off:end].decode("ascii", "replace")


def imports(path):
    """[(dll, [function names], delay_loaded)]"""
    data, dd, ptr, sections = read_pe(path)
    out = []
    # (directory index, descriptor size, name field offset, thunk offset)
    for index, delay in ((1, False), (13, True)):
        r, size = struct.unpack_from("<II", data, dd + index * 8)
        if not r:
            continue
        pos = rva(sections, r)
        step = 20 if not delay else 32
        while True:
            desc = data[pos:pos + step]
            if len(desc) < step or not any(desc):
                break
            if not delay:
                name_rva, thunk = desc_fields(desc, 12), desc_fields(desc, 0) or desc_fields(desc, 16)
            else:
                name_rva, thunk = desc_fields(desc, 4), desc_fields(desc, 16)
            dll = cstr(data, rva(sections, name_rva))
            funcs = []
            t = rva(sections, thunk)
            while True:
                v, = struct.unpack_from("<Q" if ptr == 8 else "<I", data, t)
                if not v:
                    break
                ordinal = v & (1 << (ptr * 8 - 1))
                if ordinal:
                    funcs.append(f"#{v & 0xFFFF}")
                else:
                    funcs.append(cstr(data, rva(sections, v & 0x7FFFFFFF) + 2))
                t += ptr
            out.append((dll, funcs, delay))
            pos += step
    return out


def desc_fields(desc, off):
    return struct.unpack_from("<I", desc, off)[0]


def check(table):
    problems = []
    allowed = [re.compile(p + r"(\.dll)?$", re.I) for p in ALLOWED_DLLS]
    for dll, funcs, _ in table:
        if not any(a.match(dll) for a in allowed):
            problems.append(f"imports from an unlisted DLL: {dll}")
        for fn in funcs:
            if fn in DENY:
                problems.append(f"{dll}: imports {fn}, which is newer than Windows 10 1507")
    return problems


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if len(args) != 1:
        raise SystemExit(__doc__)
    table = imports(args[0])
    lines = ["| DLL | functions | delay-load |", "|---|---|---|"]
    for dll, funcs, delay in sorted(table, key=lambda t: t[0].lower()):
        lines.append(f"| {dll} | {len(funcs)} | {'yes' if delay else ''} |")
    report = "\n".join(lines)
    print(report)
    for dll, funcs, _ in sorted(table, key=lambda t: t[0].lower()):
        if dll.lower().startswith(("api-ms-win-core-winrt", "api-ms-win-shcore", "d3d11", "dxgi", "combase", "ntdll")):
            print(f"  {dll}: {', '.join(funcs)}")
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as f:
            f.write("### Windows exe imports\n\n" + report + "\n")
    problems = check(table)
    for p in problems:
        print("error:", p, file=sys.stderr)
    if problems and "--print-only" not in sys.argv:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
