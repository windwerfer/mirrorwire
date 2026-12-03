#!/usr/bin/env bash
# Assert how a macOS Mach-O binary links ScreenCaptureKit and what minimum macOS it keeps.
# The framework does not exist before macOS 12.3, so it must be a WEAK load command
# (LC_LOAD_WEAK_DYLIB): a normal one makes the whole app fail to launch on 10.13 / 11, viewer
# included (docs/agents/macos-presenter-plan.md section 9.2, decision D27).
# usage: scripts/macos-link-check.sh <binary> <x86_64|arm64> <min-macos>
set -euo pipefail
BIN=$1; ARCH=$2; MIN=$3

LOADS=$(otool -arch "$ARCH" -l "$BIN" | awk '
  /^Load command/ { cmd = "" }
  $1 == "cmd" { cmd = $2 }
  $1 == "name" && (cmd == "LC_LOAD_DYLIB" || cmd == "LC_LOAD_WEAK_DYLIB" || cmd == "LC_REEXPORT_DYLIB" || cmd == "LC_LAZY_LOAD_DYLIB") { print cmd, $2 }')
echo "== $ARCH dylib load commands"
echo "$LOADS"

if ! echo "$LOADS" | grep -q '^LC_LOAD_WEAK_DYLIB .*ScreenCaptureKit'; then
  echo "error: $ARCH: ScreenCaptureKit is not a weak load command" >&2
  exit 1
fi
if echo "$LOADS" | grep -v '^LC_LOAD_WEAK_DYLIB' | grep -q 'ScreenCaptureKit'; then
  echo "error: $ARCH: ScreenCaptureKit is also loaded strongly (it would stop the app launching before macOS 12.3)" >&2
  exit 1
fi


# Strongly linked frameworks that do not exist on macOS 10.13 would stop the x86_64 slice from
# launching there (UniformTypeIdentifiers arrived in macOS 11, Network and UserNotifications in
# 10.14). The objc2 bindings pull some of them in through default features.
if [[ "$ARCH" == x86_64 ]]; then
  if echo "$LOADS" | grep '^LC_LOAD_DYLIB' | grep -E '/(UniformTypeIdentifiers|Network|UserNotifications|CoreHaptics|SwiftUI|Combine)\.framework/'; then
    echo "error: $ARCH: a framework newer than macOS 10.13 is linked strongly" >&2
    exit 1
  fi
fi

MINOS=$(otool -arch "$ARCH" -l "$BIN" | awk '
  $1 == "cmd" { cmd = $2 }
  cmd == "LC_BUILD_VERSION" && $1 == "minos" { print $2; exit }
  cmd == "LC_VERSION_MIN_MACOSX" && $1 == "version" { print $2; exit }')
echo "== $ARCH minimum macOS: ${MINOS:-?} (expected $MIN)"
# otool prints 11.0 as "11.0" and 10.13 as "10.13"; compare the major.minor prefix.
if [[ "${MINOS:-}" != "$MIN" && "${MINOS:-}" != "$MIN.0" ]]; then
  echo "error: $ARCH: minimum macOS is ${MINOS:-unknown}, expected $MIN" >&2
  exit 1
fi

# Chained fixups bind every import when the program loads, so one symbol missing on an older
# system (for example a 10.15+ CoreGraphics call) would stop the launch. Below macOS 12 the
# linker uses classic lazy binding; make sure that stays so.
if otool -arch "$ARCH" -l "$BIN" | grep -q LC_DYLD_CHAINED_FIXUPS; then
  case "$MIN" in
    10.*|11.*)
      echo "error: $ARCH: LC_DYLD_CHAINED_FIXUPS with minimum macOS $MIN (a missing symbol would stop the launch)" >&2
      exit 1 ;;
  esac
fi
echo "== $ARCH ok"
