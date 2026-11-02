# Triage of unsorted (`unk`) functions

Measured 2026-10-01 on kenshi_x64.exe (166,720 functions). Labels known from names/RTTI were hidden
(20% holdout) and each signal was scored on recovering them.

| signal | result | used? |
|---|---|---|
| Name/RTTI-class regexes (`CLASSIFY` in `tools/sheet.py`) | primary source; ~8.7k game-code rows | yes |
| Third-party spread: every caller is `thirdparty` → `thirdparty`/`skip` | 5/5 holdout correct; ~1.4k rows | yes (`spread_thirdparty`) |
| Address locality (neighbouring functions share a sub) | 44% agreement: linker order does not follow source files | no |
| One-hop call-graph vote | 87% precision on 23 predictions; ~0.9k rows | no |
| One-hop vote + string keywords | 71% precision; ~2.7k rows | no |
| Iterative label propagation | ~26% precision: labels flood through shared utility hubs | no |
| `__FILE__` paths in strings | only 135 path strings, mostly Havok/Ogre/MyGUI dependencies | evidence only |

Conclusion: most of the ~57k unnamed `FUN_*` rows cannot be sorted automatically at useful precision.
They are triaged on demand: work outward from a subsystem's named rows (`sheet.py next <sub>`), using
callers/callees (`decomp/calls.tsv`) and referenced strings (`strings.tsv` `fid` column) as evidence.

Inputs (local only, gitignored): `decomp/rtti_vtables.tsv` (`ExportClasses.java`), `decomp/calls.tsv` and
`decomp/strrefs.tsv` (`ExportRefs.java`). Run both scripts before `sheet.py ingest`.

## 2026-10-27: tools/classify.py

The unk rows are now sorted automatically by `python tools/classify.py run`. Each decision is logged
in sheet/classify_log.tsv with its rule, confidence and evidence, and a rerun first undoes the
previous run. The earlier attempts failed for three reasons, each now fixed:

- Wrong seeds. sheet.py's keyword rules had filed library names as game code (LoadBank -> save,
  DrawItem -> econ, `~basic_string` -> core, `FUN_..d3d..` -> render, hkai* -> ai). Labels then
  flooded from them into Wwise and the CRT. These rows no longer count as evidence, and they are
  re-sorted.
- Template code. STL, boost and Ogre containers instantiated for Kenshi types sit among game code and
  are called only by it. Clusters of identical bodies (call, jump and RIP displacements masked)
  identify them.
- Missing edges. Ghidra did not define most incremental-link thunks, so calls through them were
  missing. The 5-byte `jmp` thunks are recovered from the bytes (+17k call edges), and EH funclets
  are folded into their parent (84k funclets).

Direction matters. Code that calls a game function is game code. Code whose every caller is a
library is library code. Subsystems come from a weighted vote of sorted neighbours and the
translation-unit address window. A weak vote leaves the row in sub `game` (game code, subsystem
unknown).

Holdout, 15% of sorted rows hidden (name, ns and sub):

| holdout | kind agreement | precision of game | precision of thirdparty | subsystem |
|---|---|---|---|---|
| random | game 84%, thirdparty 86%; the rest stays unk | 97% | 98% | 94% right where decided |
| whole 100-row address windows | game 71%, thirdparty 85% | 97% | 99% | 91% |

Run `python tools/classify.py report <out.md>` for the full numbers.
