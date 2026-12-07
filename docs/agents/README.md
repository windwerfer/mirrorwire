# Agent and contributor docs

Start at [../../AGENTS.md](../../AGENTS.md) for the rules. These files are the maps.

| File | Contents |
|---|---|
| [decisions.md](decisions.md) | **Fixed decisions** (D1–D28) and the decision log. What must stay true and why. |
| [architecture.md](architecture.md) | Crates, layering and allowed dependency directions, the pipeline, threads, files on disk |
| [protocol.md](protocol.md) | Wire format, control messages, URI, mDNS record, versioning rules |
| [testing.md](testing.md) | Gates, loopback test, how to measure latency/quality, real-hardware testing, CI and artifacts |
| [debugging.md](debugging.md) | Checklist for "viewer finds presenter but can't connect", blurry picture, lag; stats overlay fields |
| [filmcraft.md](filmcraft.md) | Where FilmCraft is used, how to upgrade it, the measured numbers, the hardware-decoder plan |
| [windows-presenter-plan.md](windows-presenter-plan.md) | Windows presenter plan (D28): WGC capture and backend seam, encoders, SendInput, protocol 15 (P15), milestones W1 to W8, owner answers |
| [macos-presenter-plan.md](macos-presenter-plan.md) | macOS presenter plan (D27): ScreenCaptureKit, input, milestones M1 to M7 |
| [hardware-tests.md](hardware-tests.md) | Open real-hardware checks per device combination, as a tick-off list (quick checks vs. needs a Claude session on the machine) |
| [handoff-archive.md](handoff-archive.md) | Older `HANDOFF.md` sections, word for word; history only (AGENTS.md §4 has the 300-line rule) |
| [roadmap.md](roadmap.md) | Next work, parked future ideas, open questions, known debt and doc/code mismatches |

Keep these short and true. When code and a doc disagree, fix the one that is wrong in the same
commit as the change that exposed it, or list it under "Known debt" in [roadmap.md](roadmap.md).
