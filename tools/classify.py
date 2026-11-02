#!/usr/bin/env python3
"""Sort the unsorted (`sub` = unk) rows of sheet/functions.tsv into a game subsystem, `thirdparty`
or `compiler`, from the binary's structure. Rerunnable; standard library only.

Usage:
  python tools/classify.py run       classify, rewrite sheet/functions.tsv + sheet/classify_log.tsv
  python tools/classify.py dry       classify, print counts, write nothing
  python tools/classify.py holdout [frac] [seed]
                                     hide a sample of already-classified rows (name, ns and sub),
                                     classify them blind with the same rules, print agreement per class
                                     (env CLASSIFY_BLOCK=100 hides whole 100-row address windows)
  python tools/classify.py report <out.md>
                                     counts, game code cited in src/ or not, likely gaps, holdouts

Inputs: sheet/functions.tsv, decomp/calls.tsv, decomp/strrefs.tsv, decomp/rtti_fns.tsv (Ghidra exports,
gitignored) and kenshi_x64.exe itself (env KENSHI_EXE, default the Steam install) for .pdata/EH tables,
data pointers and string text.

Only rows that are `unk` + `raw` are changed (they move to `skip` when sorted into thirdparty/compiler,
which is how the sheet marks never-ported rows; game rows stay `raw`). Every decision is written to
sheet/classify_log.tsv (fid, old sub, new sub, method, confidence, evidence) so it can be checked and
redone: rerunning first restores every row the log says was sorted, then classifies afresh.

Labels used for evidence ("seeds") are the rows already sorted by tools/sheet.py (names / RTTI
classes), except `hkai*` / `hkcd*` / `hkgp*` (Havok) rows, which sheet.py's keyword rules misfile
under ai/physics: those count as thirdparty here.

Rules (first that fires wins; see METHODS for confidences):
  name      named unk rows: Wwise (AK::), MFC/CRT/STL import stubs and DLL namespaces, Kenshi
            Class::method names whose class is already sorted
  region    funclet region (Unwind@/Catch@ block) and the dynamic-initializer tail of .text -> compiler
  stub      <= 8-byte jmp stubs (incremental-link / import thunks) and 1-3 byte stubs -> compiler
  funclet   EH funclets found through __CxxFrameHandler FuncInfo / C scope tables -> compiler
  strings   (strong) Havok / PhysX NXU / Wwise / boost-implementation / CRT text -> thirdparty
  clone     clusters of identical bodies (call/jump/RIP displacements masked; >= 24 bytes): template
            instantiations. Sorted members decide the cluster; 3+ copies none sorted -> thirdparty
  graph    iterated over the call graph (funclet calls count as their parent's calls):
            game:  calls a game function, or is called by game code from a game address range
            third: every classified caller is thirdparty, or calls only thirdparty from a library range
  strings   (weak, after the graph) STL / boost / MyGUI header text -> thirdparty; Kenshi's own text
            (strings other game functions use) -> game
  addr      remaining rows sitting between two rows of the same kind (game / thirdparty) in a run
  sub       for game rows: weighted vote of sorted game neighbours (callers, callees, funclets,
            pointer-table mates, shared strings); hubs count less. Too weak a vote -> `game`
            (game code, subsystem not determined; added to subsystems.tsv).
"""
import csv, math, os, random, re, struct, sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SHEET = ROOT / "sheet"
DECOMP = ROOT / "decomp"
EXE = os.environ.get("KENSHI_EXE", r"C:/Program Files (x86)/Steam/steamapps/common/Kenshi/kenshi_x64.exe")
FN_COLS = ["fid", "addr", "size", "name", "ns", "sub", "sig", "calls", "xrefs", "status", "port", "spec"]
LOG_COLS = ["fid", "addr", "old", "new", "method", "conf", "evidence"]
LIB = {"thirdparty", "compiler"}
NONGAME = LIB | {"unk"}
GAME_SUBS = ["ai", "char", "build", "combat", "world", "render", "ui", "econ", "anim", "physics",
             "save", "dialog", "input", "audio", "io", "player", "core", "data"]
GAME_ANY = "game"  # game code whose subsystem could not be told
ADDR_W = float(os.environ.get("CLASSIFY_ADDR_W", "1.0"))
VOTE_MIN = float(os.environ.get("CLASSIFY_VOTE_MIN", "0.5"))
VOTE_SHARE = float(os.environ.get("CLASSIFY_VOTE_SHARE", "0.75"))

HAVOK_RX = re.compile(r"^(LOCALNAMESPACE::)?hk(ai|cd|gp|ai[A-Z]|[A-Z])|^lektor<hk|^hkai|^hkcd|^hkgp")


# ---------------------------------------------------------------- inputs
def read_tsv(p):
    with open(p, encoding="utf-8", newline="") as f:
        return list(csv.DictReader(f, delimiter="\t", quoting=csv.QUOTE_NONE))


def write_tsv(p, rows, cols):
    with open(p, "w", encoding="utf-8", newline="") as f:
        f.write("\t".join(cols) + "\n")
        for r in rows:
            f.write("\t".join(str(r.get(c, "")) for c in cols) + "\n")


def hexpairs(p):
    out = []
    with open(p, encoding="utf-8") as f:
        next(f)
        for line in f:
            a, b = line.rstrip("\n").split("\t")[:2]
            if "EXT" in a or "EXT" in b:
                continue
            out.append((int(a, 16), int(b, 16)))
    return out


class Exe:
    def __init__(self, path):
        self.d = d = open(path, "rb").read()
        pe = struct.unpack_from("<I", d, 0x3C)[0]
        n = struct.unpack_from("<H", d, pe + 6)[0]
        opt = struct.unpack_from("<H", d, pe + 20)[0]
        self.base = struct.unpack_from("<Q", d, pe + 24 + 24)[0]
        self.secs = {}
        for i in range(n):
            o = pe + 24 + opt + i * 40
            name = d[o:o + 8].rstrip(b"\0").decode()
            vs, va, rs, ro = struct.unpack_from("<IIII", d, o + 8)
            self.secs[name] = (va, vs, ro, rs)

    def off(self, rva):
        for va, vs, ro, rs in self.secs.values():
            if va <= rva < va + min(vs, rs):
                return ro + rva - va
        return None

    def u32(self, rva):
        o = self.off(rva)
        return None if o is None else struct.unpack_from("<I", self.d, o)[0]

    def cstr(self, va):
        o = self.off(va - self.base)
        if o is None:
            return ""
        d = self.d
        if o + 1 < len(d) and d[o] and d[o + 1] == 0:  # UTF-16
            e = o
            while e + 1 < len(d) and (d[e] or d[e + 1]) and e - o < 400:
                e += 2
            return d[o:e].decode("utf-16-le", "replace")
        e = d.find(b"\0", o, o + 300)
        return d[o:e if e >= 0 else o + 300].decode("latin-1")

    def text_range(self):
        va, vs, _, _ = self.secs[".text"]
        return self.base + va, self.base + va + vs


def eh_funclets(exe, fn_start_of):
    """funclet VA -> parent function VA, from .pdata -> UNWIND_INFO handler data:
    __CxxFrameHandler3 FuncInfo (unwind map actions, catch handlers) and __C_specific_handler
    scope tables (filters, __finally / __except blocks)."""
    va, vs, ro, rs = exe.secs[".pdata"]
    d, base = exe.d, exe.base
    parent = {}
    for i in range(0, min(vs, rs) - 11, 12):
        b, e, ui = struct.unpack_from("<III", d, ro + i)
        if not b:
            continue
        o = exe.off(ui)
        if o is None:
            continue
        flags = d[o] >> 3
        if not flags & 3:
            continue
        ncodes = d[o + 2]
        h = o + 4 + 2 * ((ncodes + 1) & ~1)
        hdata = h + 4
        owner = fn_start_of(base + b)
        if owner is None:
            continue

        def add(rva):
            if rva and exe.off(rva) is not None:
                parent.setdefault(base + rva, owner)

        fi_rva = struct.unpack_from("<I", d, hdata)[0]
        fo = exe.off(fi_rva)
        if fo is not None and struct.unpack_from("<I", d, fo)[0] in (0x19930520, 0x19930521, 0x19930522):
            _, maxst, pun, ntry, ptry = struct.unpack_from("<IiIiI", d, fo)
            uo = exe.off(pun) if pun else None
            if uo is not None and 0 < maxst < 10000:
                for k in range(maxst):
                    add(struct.unpack_from("<iI", d, uo + 8 * k)[1])
            to = exe.off(ptry) if ptry else None
            if to is not None and 0 < ntry < 1000:
                for k in range(ntry):
                    _, _, _, ncat, phand = struct.unpack_from("<iiiiI", d, to + 20 * k)
                    ho = exe.off(phand) if phand else None
                    if ho is not None and 0 < ncat < 100:
                        for c in range(ncat):
                            add(struct.unpack_from("<IIiIi", d, ho + 20 * c)[3])
        else:  # C scope table: count, then {begin, end, handler, target}
            cnt = struct.unpack_from("<I", d, hdata)[0]
            if 0 < cnt < 64:
                for k in range(cnt):
                    sb, se, hh, tt = struct.unpack_from("<IIII", d, hdata + 4 + 16 * k)
                    if hh > 1:
                        add(hh)
                    if tt:
                        add(tt)
    return parent


def pointer_tables(exe, starts):
    """Runs (>= 2) of consecutive 8-byte pointers to function starts in .rdata/.data: vtables
    (RTTI or not), callback tables. Returns list of runs (lists of fn VAs) and the set of
    address-taken functions."""
    runs, taken = [], Counter()
    for sec in (".rdata", ".data"):
        if sec not in exe.secs:
            continue
        va, vs, ro, rs = exe.secs[sec]
        n = min(vs, rs) // 8
        q = struct.unpack_from(f"<{n}Q", exe.d, ro)
        cur = []
        for x in q:
            if x in starts:
                cur.append(x)
                taken[x] += 1
            else:
                if len(cur) >= 2:
                    runs.append(cur)
                cur = []
        if len(cur) >= 2:
            runs.append(cur)
    return runs, taken


# ---------------------------------------------------------------- name rules (named unk rows)
MFC_NAMES = re.compile(
    r"^(Afx|C[A-Z][a-z]+[A-Z]|On[A-Z]|get_acc|put_acc|acc[A-Z]|Pre(Translate|Create|Subclass)|"
    r"GetRuntimeClass|GetMessageMap|GetCommandMap|DoDataExchange|WinHelp|EndModalLoop|"
    r"CreateControlContainer|DestroyWindow|CalcWindowRect|EnableToolTips|UpdateData|GetMenu|"
    r"ItemFromPoint|MeasureItem|DrawItem|CompareItem|DeleteItem|VKeyToItem|CharToItem|"
    r"(Set|Get)OccDialogInfo|OnInitDialog|AddTool|IsInvokeAllowed|GetExtraConnectionPoints)")
CRT_NAMES = re.compile(
    r"^(_|__|operator_|operator |`|~?exception$|~?bad_|~?facet$|~?codecvt|~?basic_|~?_|"
    r"do_|imbue$|sync$|pbackfail$|underflow$|uflow$|overflow$|showmanyc$|xsgetn$|xsputn$|seekoff$|seekpos$|setbuf$|"
    r"(str|wcs|mem|v?s?n?printf|f?scanf|ato|strto|is|to)[a-z]*$|"
    r"(malloc|calloc|realloc|free|atexit|exit|abort|rand|srand|qsort|bsearch|time|clock|localtime|"
    r"sin|cos|tan|asin|acos|atan|atan2|sqrt|pow|exp|log|log10|floor|ceil|fmod|frexp|ldexp|modf|"
    r"acosf|asinf|atanf|atan2f|cosf|sinf|tanf|sqrtf|powf|expf|logf|log10f|floorf|ceilf|fmodf|"
    r"Virtual\w+|Heap\w+|Interlocked\w+|Sleep|GetTickCount|QueryPerformance\w+|"
    r"inet_\w+|__WSA\w+|WSA\w+|send|recv|select|socket|bind|listen|accept|connect|closesocket|"
    r"Sentry_base|FID_conflict:.*|_Tidy|_Grow|_Copy|_Assign|_Eos|_Xlen|_Xran|_Inside|filt\$\d+|fin\$\d+)$)")
# Wwise SDK entry points (AK::SoundEngine / MemoryMgr / StreamMgr / Monitor / SoundFrame) and CAk internals
WWISE_NAMES = re.compile(
    r"^(~?CAk\w*|Ak\w+|(Post|Execute|Stop|Seek|Set|Get|Reset|Register|Unregister|Load|Unload|Prepare|"
    r"Clear|Cancel|Render|Add|Remove|Mute|Init|Term|Query|Start|Pin|Unpin|Suspend|Wakeup|Dynamic|"
    r"Create|Destroy|Is|Open|Close|Flush|Cleanup|Make|Notify|Destroy|Change|Check|Release|Alloc|"
    r"Free|Malloc|Falign|Realign)\w*(Event|RTPC|Bank|Bus|GameObj|GameSync|Media|Listener|Switch|"
    r"State|Trigger|Output|Plugin|Pool|Panning|Position|Volume|Callback|Language|Device|Stream|"
    r"Profile|Monitor|Voices|Obstruction|Occlusion|Aux|Codec|Sources?|Effects?|Settings|Memory|"
    r"Streaming|Buffering|IOSettings|SoundEngine|Cookie|Interface|Instance|Block|Name|Attributes|"
    r"Monitoring|Internal|Value|Values|Usage|ID|IDFromString|String|Background\w*|Music|Limit|"
    r"Playing\w*|Sync\w*|Initialized|Shape|Mode|Scaling\w*)\w*)$")


def name_rule(name, ns, rtti_ns, class_sub):
    """-> (label, method, conf) or None, for a row that has a real name."""
    if not name or name.startswith(("FUN_", "LAB_", "thunk_FUN_")):
        return None
    if rtti_ns:
        if rtti_ns.startswith("AK::") or rtti_ns.startswith("CAk"):
            return "thirdparty", "name:wwise-ns", 0.98
        if re.search(r"\.DLL", rtti_ns):
            return "thirdparty", "name:dll-import-stub", 0.95
        if rtti_ns.startswith(("std::", "boost::", "Ogre::", "MyGUI::")):
            return "thirdparty", "name:lib-ns", 0.95
    if "::" in name:
        cls = name.rsplit("::", 1)[0]
        if HAVOK_RX.match(cls) or cls.startswith(("std::", "boost::", "Ogre::", "MyGUI::", "AK::")):
            return "thirdparty", "name:lib-class", 0.95
        c = class_sub.get(cls)
        if c:
            return c, "name:class", 0.9
        return GAME_ANY, "name:class-unsorted", 0.7
    if MFC_NAMES.match(name) or CRT_NAMES.match(name):
        return "thirdparty", "name:crt-mfc-stl", 0.9
    if WWISE_NAMES.match(name):
        return "thirdparty", "name:wwise-api", 0.85
    return None


# ---------------------------------------------------------------- string rules
# Strong: text only a library's own (out-of-line) implementation contains.
LIB_STR = re.compile(
    r"(NightlyJobs|Havok|\bhk[a-z]{0,3}[A-Z]\w+(\.cpp|::)|[\\/]hk[A-Z]\w+\.(cpp|h)|\.hkt\b|"
    r"NxuStream|NXUSTREAM|\bNX_[A-Z_]+|profile=\"PhysX\"|<Nx[A-Z]\w+|\bNXU\b|"
    r"\bAK::|\bCAk[A-Z]|[Aa]udiokinetic|Wwise|Bank contains|"
    r"boost::(thread_resource_error|lock_error|filesystem::|exception_ptr|system::)|"
    r"[\\/]atlmfc[\\/]|f:[\\/]dd[\\/]|[\\/]vctools[\\/]|[\\/]crt[\\/]src|Microsoft Visual C\+\+ Runtime|\bR60\d\d\b|"
    r"\bzlib\b|incorrect header check|invalid distance too far|libpng|tinyxml)")
# Weak: text from templates / headers that also get inlined into Kenshi's own functions.
LIB_STR_WEAK = re.compile(
    r"(bad allocation|string too long|invalid string position|vector<T> too long|deque<T> too long|"
    r"map/set<T> too long|list<T> too long|invalid map<K, T> key|invalid vector<T> subscript|"
    r"invalid deque<T> subscript|invalid hash_map|ios_base::|bad cast|Bad cast from|call to empty boost::function|"
    r"kenshi-dependencies|MyGUI_|OgrePlatform)")
HK_IDENT = re.compile(r"^hk[a-z]{0,3}[A-Z]\w*$")


def string_kind(s):
    if not s or len(s) < 3:
        return None
    if LIB_STR.search(s) or HK_IDENT.match(s):
        return "thirdparty"
    if LIB_STR_WEAK.search(s):
        return "weak"
    return None


# ---------------------------------------------------------------- code shape
CLONE_MIN_SIZE = int(os.environ.get("CLASSIFY_CLONE_MIN", "24"))
CLONE_MIN_COPIES = int(os.environ.get("CLASSIFY_CLONE_COPIES", "6"))
ZONE_MIN = int(os.environ.get("CLASSIFY_ZONE_MIN", "5"))
_RIP_OPS = frozenset((0x8B, 0x89, 0x8D, 0x3B, 0x39, 0xFF, 0xC7, 0x83, 0x81, 0x80, 0xC6, 0x88, 0x8A, 0x63,
                      0x0B, 0x33, 0x2B, 0x03, 0x23, 0x85, 0x84, 0x10, 0x11, 0x28, 0x29, 0x2E, 0x2F, 0x58,
                      0x59, 0x5C, 0x5E, 0x54, 0x57, 0x5A, 0x6E, 0x7E, 0xD6, 0x6F, 0x7F, 0xB6, 0xBE, 0xB7, 0xBF))


def code_shape(b):
    """The bytes with rel32 call/jmp/jcc targets and RIP-relative displacements zeroed (a byte-level
    approximation of an instruction decoder: consistent between copies of one body)."""
    b = bytearray(b)
    i, n = 0, len(b)
    while i < n:
        x = b[i]
        if (x == 0xE8 or x == 0xE9) and i + 5 <= n:
            b[i + 1:i + 5] = b"\0\0\0\0"
            i += 5
        elif x == 0x0F and i + 6 <= n and 0x80 <= b[i + 1] <= 0x8F:
            b[i + 2:i + 6] = b"\0\0\0\0"
            i += 6
        elif i + 6 <= n and x in _RIP_OPS and (b[i + 1] & 0xC7) == 0x05:
            b[i + 2:i + 6] = b"\0\0\0\0"
            i += 6
        else:
            i += 1
    return bytes(b)


# ---------------------------------------------------------------- model
class Model:
    def __init__(self, rows):
        self.rows = rows
        self.addrs = [int(r["addr"], 16) for r in rows]
        self.idx = {a: i for i, a in enumerate(self.addrs)}
        self.size = [int(r["size"] or 0) for r in rows]
        n = len(rows)
        exe = Exe(EXE)
        self.exe = exe
        order = sorted(range(n), key=lambda i: self.addrs[i])
        self.order = order
        sorted_addrs = [self.addrs[i] for i in order]
        import bisect

        def fn_start_of(va):
            if va in self.idx:
                return va
            k = bisect.bisect_right(sorted_addrs, va) - 1
            if k >= 0:
                i = order[k]
                if va < self.addrs[i] + max(self.size[i], 1):
                    return self.addrs[i]
            return None

        self.fn_start_of = fn_start_of
        # funclets -> parent
        fp = eh_funclets(exe, fn_start_of)
        self.parent = {}
        for f, p in fp.items():
            if f in self.idx and p in self.idx and f != p:
                self.parent[self.idx[f]] = self.idx[p]
        self.children = defaultdict(list)
        for c, p in self.parent.items():
            self.children[p].append(c)
        # call graph, funclet calls folded into the parent
        callers, callees = defaultdict(set), defaultdict(set)
        for a, b in hexpairs(DECOMP / "calls.tsv"):
            if a not in self.idx or b not in self.idx:
                continue
            ia, ib = self.idx[a], self.idx[b]
            ia = self.parent.get(ia, ia)
            if ia == ib:
                continue
            callers[ib].add(ia)
            callees[ia].add(ib)
        # incremental-link thunks (thunk_FUN_<target>): address-taken functions point at these
        self.thunk = {}
        for i, r in enumerate(rows):
            if r["name"].startswith("thunk_FUN_"):
                try:
                    self.thunk[self.addrs[i]] = int(r["name"][10:], 16)
                except ValueError:
                    pass
        # Ghidra did not define most incremental-link thunks (5-byte `jmp fn` outside any function), so
        # calls through them are missing from calls.tsv: find those jmps, then every `call rel32` /
        # `jmp rel32` inside a function whose target is a function or such a thunk.
        tva, tvs, tro, trs = exe.secs[".text"]
        text = exe.d[tro:tro + min(tvs, trs)]
        tbase = exe.base + tva
        rel = []
        for mt in re.finditer(rb"[\xe8\xe9]", text):
            o = mt.start()
            if o + 5 > len(text):
                break
            src = tbase + o
            rel.append((src, text[o], src + 5 + struct.unpack_from("<i", text, o + 1)[0]))
        for src, op, tgt in rel:
            if op == 0xE9 and tgt in self.idx and src not in self.idx and fn_start_of(src) is None:
                self.thunk.setdefault(src, tgt)
        self.nrecovered = 0
        for src, op, tgt in rel:
            tgt = self.thunk.get(tgt, tgt)
            if tgt not in self.idx:
                continue
            f = fn_start_of(src)
            if f is None or f == tgt:
                continue
            ia, ib = self.idx[f], self.idx[tgt]
            if rows[ia]["name"].startswith("thunk_"):
                continue
            ia = self.parent.get(ia, ia)
            if ia != ib and ib not in callees[ia]:
                callers[ib].add(ia)
                callees[ia].add(ib)
                self.nrecovered += 1
        # address-taken in code: `lea r64, [rip+fn]` (callbacks, MyGUI delegates, thread procs,
        # comparators) count as a call from the referencing function
        tva, tvs, tro, trs = exe.secs[".text"]
        text = exe.d[tro:tro + min(tvs, trs)]
        self.nrefs = 0
        for mt in re.finditer(rb"[\x48\x4c]\x8d[\x05\x0d\x15\x1d\x25\x2d\x35\x3d]", text):
            o = mt.start()
            if o + 7 > len(text):
                break
            src = exe.base + tva + o
            tgt = src + 7 + struct.unpack_from("<i", text, o + 3)[0]
            tgt = self.thunk.get(tgt, tgt)
            if tgt not in self.idx:
                continue
            f = fn_start_of(src)
            if f is None:
                continue
            ia, ib = self.idx[f], self.idx[tgt]
            ia = self.parent.get(ia, ia)
            if ia != ib and ib not in callees[ia]:
                callers[ib].add(ia)
                callees[ia].add(ib)
                self.nrefs += 1
        self.callers, self.callees = callers, callees
        # pointer tables
        runs, taken = pointer_tables(exe, set(self.idx) | set(self.thunk))
        self.taken = Counter()
        for a, c in taken.items():
            a = self.thunk.get(a, a)
            if a in self.idx:
                self.taken[self.idx[a]] += c
        self.tables = []
        mates = defaultdict(set)
        for run in runs:
            ids = [self.idx[self.thunk.get(a, a)] for a in run if self.thunk.get(a, a) in self.idx]
            if len(ids) > 400:
                continue
            k = len(self.tables)
            self.tables.append(ids)
            for i in ids:
                mates[i].add(k)
        self.table_of = mates
        # strings
        self.strs = defaultdict(list)  # fn idx -> [str va]
        self.str_users = defaultdict(set)
        p = DECOMP / "strrefs.tsv"
        if p.exists():
            for fn, s in hexpairs(p):
                f = fn_start_of(fn)
                if f is None:
                    continue
                i = self.idx[f]
                i = self.parent.get(i, i)
                self.strs[i].append(s)
                self.str_users[s].add(i)
        self.str_text = {}
        for s in self.str_users:
            self.str_text[s] = exe.cstr(s)
        # rtti_fns namespaces (DLL imports, AK::)
        self.rtti_ns = {}
        p = DECOMP / "rtti_fns.tsv"
        if p.exists():
            for r in read_tsv(p):
                try:
                    a = int(r["fn"], 16)
                except ValueError:
                    continue
                if a in self.idx:
                    self.rtti_ns[self.idx[a]] = r["ns"]
        # .text layout
        self.text_lo, self.text_hi = exe.text_range()
        unw = [self.addrs[i] for i in range(n) if rows[i]["name"].startswith(("Unwind@", "Catch@", "Catch_All@"))]
        self.funclet_lo, self.funclet_hi = (min(unw), max(unw)) if unw else (0, 0)
        # first byte patterns for stubs
        self.code = [b""] * n
        for i in range(n):
            o = exe.off(self.addrs[i] - exe.base)
            if o is not None:
                self.code[i] = exe.d[o:o + min(max(self.size[i], 1), 16)]
        # clone clusters: functions whose bytes match once call/jump/RIP displacements are masked.
        # Many copies of one body are template instantiations (std::map/list/vector with Ogre's
        # allocator, boost, MyGUI delegates, Kenshi's lektor<T>): the cluster shares one label.
        groups = defaultdict(list)
        for i in range(n):
            a, s = self.addrs[i], self.size[i]
            if s < CLONE_MIN_SIZE or rows[i]["sub"] == "compiler" or (self.funclet_lo and a >= self.funclet_lo):
                continue
            o = exe.off(a - exe.base)
            if o is not None:
                groups[(s, code_shape(exe.d[o:o + s]))].append(i)
        self.clones = [g for g in groups.values() if len(g) >= 2]
        self.clone_of = {i: k for k, g in enumerate(self.clones) for i in g}


def seed_label(r):
    """Label of an already-sorted row as evidence; Havok rows sheet.py misfiled count as thirdparty."""
    s = r["sub"]
    if s == "unk":
        return None
    if s not in LIB and (HAVOK_RX.match(r["ns"] or "") or HAVOK_RX.match(r["name"])):
        return "thirdparty"
    if keyword_only(r):
        return None
    return s


def keyword_only(r):
    """A game row filed only by sheet.py's name keywords: untouched (raw), no RTTI class, no
    Class::method name. Nearly all are library names (LoadBank -> save, DrawItem -> econ,
    ~basic_string -> core, FUN_..d3d.. -> render), so they are not evidence and get re-sorted."""
    return (r["sub"] not in NONGAME and r["status"] == "raw" and not r["ns"] and "::" not in r["name"])


def coarse(lbl):
    if lbl is None:
        return None
    if lbl in LIB:
        return lbl
    return "game"


def is_stub(code, size):
    if size <= 8 and code[:1] == b"\xe9":
        return "jmp-thunk"
    if size <= 8 and code[:2] == b"\xff\x25":
        return "import-jmp"
    if size <= 8 and code[:3] == b"\x48\xff\x25":
        return "import-jmp"
    if size <= 3 and code[:size] and code[size - 1:size] == b"\xc3":
        return "ret-stub"
    if size <= 3 and code[:2] == b"\xc2\x00":
        return "ret-stub"
    return None


def classify(m, label, hidden=frozenset(), verbose=True):
    """label: idx -> seed label (None for unknown). Returns {idx: (label, method, conf, evidence)}
    for every idx that had no label."""
    rows, n = m.rows, len(m.rows)
    lab = dict(label)  # current labels (seeds + decided)
    out = {}
    todo = [i for i in range(n) if lab.get(i) is None]

    def decide(i, l, meth, conf, ev=""):
        lab[i] = l
        out[i] = (l, meth, conf, ev)

    # class -> sub from seed rows (for Class::method names)
    cls_votes = defaultdict(Counter)
    for i, l in label.items():
        if l and rows[i]["ns"] and i not in hidden:
            cls_votes[rows[i]["ns"]][l] += 1
    class_sub = {c: v.most_common(1)[0][0] for c, v in cls_votes.items()}

    # 1. names
    for i in todo:
        if i in hidden:
            continue
        r = rows[i]
        nr = name_rule(r["name"], r["ns"], m.rtti_ns.get(i, ""), class_sub)
        if nr:
            decide(i, nr[0], nr[1], nr[2])
    # 2. regions, stubs, funclets
    stubs = []  # 1-3 byte ret stubs: decided after the graph (owner kind, else compiler)
    for i in todo:
        if i in out:
            continue
        a = m.addrs[i]
        if m.funclet_lo <= a <= m.funclet_hi:
            decide(i, "compiler", "region:funclets", 0.95)
        elif a > m.funclet_hi and m.funclet_hi:
            decide(i, "compiler", "region:dyninit", 0.9)
        elif i in m.parent:
            decide(i, "compiler", "funclet", 0.97, rows[m.parent[i]]["fid"])
        else:
            s = is_stub(m.code[i], m.size[i])
            if s == "import-jmp":
                decide(i, "thirdparty", "stub:import-jmp", 0.9)
            elif s == "jmp-thunk":
                decide(i, "compiler", "stub:jmp-thunk", 0.9)
            elif s:
                stubs.append(i)

    # address-range priors: for each unknown, the coarse kinds of the nearest labelled rows on each
    # side (skipping compiler rows), in address order
    def neighbours_kind(i, lab_now, k=3):
        pos = m.pos[i]
        res = []
        for step in (-1, 1):
            j, got = pos + step, []
            while 0 <= j < n and len(got) < k:
                q = m.order[j]
                c = coarse(lab_now.get(q))
                if c and c != "compiler":
                    got.append(c)
                j += step
            res.append(got)
        return res

    m.pos = {i: p for p, i in enumerate(m.order)}
    # game zone: 128 KB bins holding >= ZONE_MIN sorted game rows. Inside it, library-looking rows
    # are mostly template instantiations made for Kenshi's own code, so "calls only library code"
    # and thirdparty address runs are no evidence there.
    zbin = Counter(m.addrs[i] >> 17 for i, l in label.items() if coarse(l) == "game" and i not in hidden)
    in_zone = lambda i: zbin.get(m.addrs[i] >> 17, 0) >= ZONE_MIN

    stubset = set(stubs)
    # 3. strings: library text marks thirdparty
    for i in todo:
        if i in out or i in stubset:
            continue
        kinds = Counter(string_kind(m.str_text.get(s, "")) for s in m.strs.get(i, ()))
        if kinds.get("thirdparty"):
            hit = next(m.str_text[s] for s in m.strs[i] if string_kind(m.str_text.get(s, "")) == "thirdparty")
            decide(i, "thirdparty", "strings:lib", 0.85, hit[:60])

    # 3b. clone clusters (template instantiations): the cluster's sorted members decide; a cluster of
    # CLONE_MIN_COPIES+ copies with no sorted member is a library template (STL / boost / Ogre).
    for g in m.clones:
        open_ = [i for i in g if i not in out and lab.get(i) is None and i not in stubset]
        if not open_:
            continue
        known = [lab[i] for i in g if lab.get(i) is not None and i not in out]
        if known:
            kinds = Counter(coarse(l) for l in known)
            k, kv = kinds.most_common(1)[0]
            if kv * 3 < len(known) * 2:
                continue
            if k == "game":
                subs = Counter(l for l in known if l in GAME_SUBS)
                l = subs.most_common(1)[0][0] if subs and subs.most_common(1)[0][1] * 3 >= len(known) * 2 else GAME_ANY
            else:
                l = k
            for i in open_:
                decide(i, l, "clone:seeded", 0.85 if len(known) > 1 else 0.75,
                       f"{len(g)} copies, {kv}/{len(known)} sorted {k}")
        elif len(g) >= CLONE_MIN_COPIES:
            for i in open_:
                decide(i, "thirdparty", "clone:template", 0.75, f"{len(g)} copies, none sorted")

    # 4. call graph, iterated to a fixpoint; strongest rules first each round
    def cls_of(j):
        return coarse(lab.get(j))

    changed = True
    rounds = 0
    while changed and rounds < 50:
        changed = False
        rounds += 1
        for i in todo:
            if i in out or i in stubset:
                continue
            ce = [cls_of(j) for j in m.callees.get(i, ()) if cls_of(j) and cls_of(j) != "compiler"]
            cr = [cls_of(j) for j in m.callers.get(i, ()) if cls_of(j) and cls_of(j) != "compiler"]
            ng = ce.count("game")
            if ng:
                decide(i, GAME_ANY, "graph:calls-game", 0.85 if ng > 1 else 0.75, f"{ng} game callees")
                changed = True
                continue
            if cr and all(c == "thirdparty" for c in cr):
                decide(i, "thirdparty", "graph:lib-callers", 0.85, f"{len(cr)} lib callers")
                changed = True
                continue
        # second tier: game callers + address range, only when nothing above fires
        if not changed:
            for i in todo:
                if i in out or i in stubset:
                    continue
                cr = [cls_of(j) for j in m.callers.get(i, ()) if cls_of(j) and cls_of(j) != "compiler"]
                ce = [cls_of(j) for j in m.callees.get(i, ()) if cls_of(j) and cls_of(j) != "compiler"]
                left, right = neighbours_kind(i, lab)
                near = Counter(left[:2] + right[:2])
                if cr and cr.count("game") * 2 > len(cr) and near["game"] >= 3:
                    decide(i, GAME_ANY, "graph:game-callers+range", 0.7,
                           f"{cr.count('game')}/{len(cr)} game callers")
                    changed = True
                elif (cr or ce) and all(c == "thirdparty" for c in cr + ce) and near["thirdparty"] >= 3 \
                        and not in_zone(i):
                    decide(i, "thirdparty", "graph:lib-only+range", 0.75, f"{len(cr)}+{len(ce)} lib neighbours")
                    changed = True

    # 4b. ret stubs: the one kind of their callers and pointer-table mates, else compiler
    for i in stubs:
        kinds = Counter(cls_of(j) for j in m.callers.get(i, ()) if cls_of(j) not in (None, "compiler"))
        for t in m.table_of.get(i, ()):
            kinds.update(cls_of(j) for j in m.tables[t] if j != i and cls_of(j) not in (None, "compiler"))
        if len(kinds) == 1:
            k = next(iter(kinds))
            decide(i, GAME_ANY if k == "game" else k, "stub:ret-owner", 0.7, f"{k} owners")
        else:
            decide(i, "compiler", "stub:ret-shared", 0.8, " ".join(f"{k}:{v}" for k, v in kinds.items()))

    # 4c. weak library text (STL / boost / MyGUI header strings) for rows the graph left open
    for i in todo:
        if i in out:
            continue
        hit = [m.str_text[s_] for s_ in m.strs.get(i, ()) if string_kind(m.str_text.get(s_, "")) == "weak"]
        if hit:
            decide(i, "thirdparty", "strings:lib-weak", 0.7, hit[0][:60])

    # 5. strings shared with game code: Kenshi text
    for i in todo:
        if i in out:
            continue
        users = Counter()
        for s in m.strs.get(i, ()):
            if string_kind(m.str_text.get(s, "")):
                continue
            for j in m.str_users[s]:
                if j != i and cls_of(j):
                    users[cls_of(j)] += 1
        if users["game"] and users["game"] > users["thirdparty"]:
            decide(i, GAME_ANY, "strings:game", 0.7, f"{users['game']} game users")

    # 6. address runs: between rows of one kind
    for i in todo:
        if i in out:
            continue
        left, right = neighbours_kind(i, lab, k=2)
        if len(left) == 2 and len(right) == 2 and len(set(left + right)) == 1 \
                and not (left[0] == "thirdparty" and in_zone(i)):
            k = left[0]
            decide(i, GAME_ANY if k == "game" else k, "addr:run", 0.6, f"run of {k}")

    # 7. subsystem for game rows: weighted neighbour vote, iterated a few times.
    # Address: the nearest sorted game rows on both sides (within 40 rows, not across a library row)
    # agreeing on a subsystem count as one vote (a translation unit is laid out contiguously).
    def sub_near(i, step, reach=40):
        pos = m.pos[i] + step
        for _ in range(reach):
            if not 0 <= pos < n:
                return None
            s = lab.get(m.order[pos])
            if s == "thirdparty":
                return None
            if s in GAME_SUBS:
                return s
            pos += step
        return None

    deg = lambda j: len(m.callers.get(j, ())) + len(m.callees.get(j, ()))
    for it in range(4):
        newsub = {}
        for i, (l, meth, conf, ev) in out.items():
            if coarse(l) != "game" or (l != GAME_ANY and "|sub:" not in meth):
                continue
            votes = Counter()
            sides = [sub_near(i, -1), sub_near(i, 1)]
            if sides[0] and sides[0] == sides[1]:
                votes[sides[0]] += ADDR_W
            for j in m.callers.get(i, ()):
                s = lab.get(j)
                if s in GAME_SUBS:
                    votes[s] += 1.0 / math.log2(2 + len(m.callees.get(j, ())))
            for j in m.callees.get(i, ()):
                s = lab.get(j)
                if s in GAME_SUBS:
                    votes[s] += 1.0 / math.log2(2 + len(m.callers.get(j, ())))
            for t in m.table_of.get(i, ()):
                tb = m.tables[t]
                for j in tb:
                    s = lab.get(j)
                    if j != i and s in GAME_SUBS:
                        votes[s] += 2.0 / len(tb)
            for s_ in m.strs.get(i, ()):
                us = m.str_users[s_]
                if len(us) > 20:
                    continue
                for j in us:
                    s = lab.get(j)
                    if j != i and s in GAME_SUBS:
                        votes[s] += 0.5 / len(us)
            if not votes:
                continue
            (top, tv), *rest = votes.most_common() + [(None, 0)]
            second = rest[0][1] if rest else 0
            tot = sum(votes.values())
            share = tv / tot
            if tv >= VOTE_MIN and share >= VOTE_SHARE:
                newsub[i] = (top, share, tv)
        for i, (s, share, tv) in newsub.items():
            l, meth, conf, ev = out[i]
            base_meth = meth.split("|")[0]
            out[i] = (s, base_meth + "|sub:vote", round(min(conf, share), 2),
                      ev.split("; sub ")[0] + f"; sub {s} {share:.0%} of {tv:.1f}")
            lab[i] = s
    return out


# ---------------------------------------------------------------- driver
def load_rows():
    return read_tsv(SHEET / "functions.tsv")


def restore_from_log(rows):
    """Undo a previous run: rows the log says were sorted go back to unk/raw (only if untouched since)."""
    p = SHEET / "classify_log.tsv"
    if not p.exists():
        return 0
    by = {r["fid"]: r for r in rows}
    k = 0
    for e in read_tsv(p):
        r = by.get(e["fid"])
        if r and r["sub"] == e["new"] and r["status"] in ("raw", "skip"):
            r["sub"] = e["old"]
            r["status"] = "raw"
            k += 1
    return k


def seeds(rows):
    return {i: seed_label(r) for i, r in enumerate(rows) if seed_label(r)}


def cmd_run(write):
    rows = load_rows()
    restored = restore_from_log(rows)
    m = Model(rows)
    lab = seeds(rows)
    out = classify(m, lab)
    log = []
    cnt = Counter()
    # Havok rows (hkai*/hkcd*/hkgp*) that sheet.py's keyword rules filed under a game subsystem
    for i, r in enumerate(rows):
        if r["status"] == "raw" and r["sub"] not in NONGAME and seed_label(r) == "thirdparty":
            log.append({"fid": r["fid"], "addr": r["addr"], "old": r["sub"], "new": "thirdparty",
                        "method": "fix:havok-misfiled", "conf": 0.98, "evidence": r["ns"] or r["name"]})
            cnt["thirdparty"] += 1
            if write:
                r["sub"], r["status"] = "thirdparty", "skip"
    for i, (l, meth, conf, ev) in sorted(out.items()):
        r = rows[i]
        if r["status"] != "raw" or not (r["sub"] == "unk" or keyword_only(r)):
            continue
        if r["sub"] != "unk":
            meth = "fix:keyword-misfiled|" + meth
        log.append({"fid": r["fid"], "addr": r["addr"], "old": r["sub"], "new": l, "method": meth,
                    "conf": conf, "evidence": re.sub(r"[\t\r\n]+", " ", ev)})
        cnt[l] += 1
        if write:
            r["sub"] = l
            r["status"] = "skip" if l in LIB else "raw"
    left = sum(1 for r in rows if r["sub"] == "unk")
    print(f"restored {restored}; sorted {sum(cnt.values())}; still unk {left}")
    for k, v in cnt.most_common():
        print(f"  {k:<11}{v:>7}")
    meth = Counter(e["method"].split("|")[0] for e in log)
    for k, v in meth.most_common():
        print(f"    {k:<28}{v:>7}")
    if write:
        write_tsv(SHEET / "functions.tsv", rows, FN_COLS)
        write_tsv(SHEET / "classify_log.tsv", log, LOG_COLS)
        subs = read_tsv(SHEET / "subsystems.tsv")
        if not any(s["sub"] == GAME_ANY for s in subs):
            subs.insert(1, {"sub": GAME_ANY, "title": "Game (unsorted)",
                            "desc": "Kenshi's own code whose subsystem tools/classify.py could not tell", "prio": "5"})
            write_tsv(SHEET / "subsystems.tsv", subs, ["sub", "title", "desc", "prio"])


def cmd_holdout(frac=0.15, seed=1, block=None, quiet=False):
    rows = load_rows()
    restore_from_log(rows)
    m = Model(rows)
    lab = seeds(rows)
    rnd = random.Random(seed)
    pool = sorted(lab)
    if block is None:
        block = int(os.environ.get("CLASSIFY_BLOCK", "0"))
    if block:
        # hide whole address windows of `block` rows, like the long unsorted stretches
        hid, want = set(), int(len(pool) * frac)
        while len(hid) < want:
            p0 = rnd.randrange(len(m.order))
            hid.update(i for i in m.order[p0:p0 + block] if i in lab)
    else:
        hid = set(rnd.sample(pool, int(len(pool) * frac)))
    blind = {i: l for i, l in lab.items() if i not in hid}
    out = classify(m, blind, hidden=hid)
    per = defaultdict(Counter)
    errs = []
    for i in sorted(hid):
        truth = lab[i]
        tc = coarse(truth)
        got = out.get(i)
        g = got[0] if got else "unk"
        per[tc]["n"] += 1
        if g == "unk":
            per[tc]["unk"] += 1
            continue
        if coarse(g) == tc:
            per[tc]["kind_ok"] += 1
        else:
            per[tc]["as_" + (coarse(g))] += 1
        if tc == "game":
            per["game-sub"]["n"] += 1
            if g == GAME_ANY:
                per["game-sub"]["undetermined"] += 1
            elif coarse(g) == "game":
                per["game-sub"]["decided"] += 1
                per["game-sub"]["ok" if g == truth else "wrong"] += 1
                per["sub:" + truth]["n"] += 1
                per["sub:" + truth]["ok" if g == truth else "wrong"] += 1
        meth = got[1].split("|")[0] if got else "none"
        if got and coarse(g) != tc or (tc == "game" and coarse(g) == "game" and g not in (GAME_ANY, truth)):
            errs.append((rows[i]["fid"], rows[i]["addr"], rows[i]["size"], truth, g, got[1], got[3], rows[i]["ns"][:40], rows[i]["name"][:40]))
        per["method:" + meth]["n"] += 1
        per["method:" + meth]["ok" if coarse(g) == tc else "bad"] += 1
    if not quiet:
        for k in sorted(per):
            print(k, dict(per[k]))
    if os.environ.get("CLASSIFY_ERRS"):
        with open(os.environ["CLASSIFY_ERRS"], "w", encoding="utf-8") as f:
            for e in errs:
                f.write("\t".join(map(str, e)) + "\n")
    return per


def cmd_report(path):
    """Markdown report: counts, game code cited by src/ or not, likely gaps, holdout agreement."""
    rows = load_rows()
    m = Model(rows)
    log = {e["fid"]: e for e in read_tsv(SHEET / "classify_log.tsv")} if (SHEET / "classify_log.tsv").exists() else {}
    cited = set()
    src = ROOT / "src"
    for p in src.rglob("*.rs"):
        cited.update(re.findall(r"F\d{6}", p.read_text(encoding="utf-8", errors="replace")))
    is_game = lambda r: r["sub"] not in NONGAME
    by_sub = Counter(r["sub"] for r in rows)
    game = [i for i, r in enumerate(rows) if is_game(r)]
    new_game = [i for i in game if rows[i]["fid"] in log and log[rows[i]["fid"]]["old"] == "unk"]
    L = []
    w = L.append
    w("# Kenshi function sheet: sorting the unsorted rows\n")
    w(f"Generated by `python tools/classify.py report` from sheet/functions.tsv ({len(rows)} functions) and "
      f"sheet/classify_log.tsv ({len(log)} decisions).\n")
    w("## Counts per class after sorting\n")
    w("| sub | rows | of which sorted by classify.py |\n|---|---:|---:|")
    newc = Counter(e["new"] for e in log.values())
    for s, c in sorted(by_sub.items(), key=lambda x: -x[1]):
        w(f"| {s} | {c} | {newc.get(s, 0)} |")
    meth = Counter(e["method"].split("|")[0] for e in log.values())
    w("\nDecisions by rule (first rule that fired; `|sub:vote` adds the subsystem vote):\n")
    w("| rule | rows |\n|---|---:|")
    for k, v in meth.most_common():
        w(f"| {k} | {v} |")
    cg = [i for i in game if rows[i]["fid"] in cited]
    w(f"\n## Game code\n\n- game functions in total: **{len(game)}** "
      f"({len(game) - len(new_game)} sorted before, {len(new_game)} newly sorted from `unk`)")
    w(f"- cited in src/ (any `F\\d{{6}}` in a .rs file): **{len(cg)}**; not cited: **{len(game) - len(cg)}**")
    w(f"- distinct ids cited in src/: {len(cited)} (some cite thirdparty/compiler/unk rows: "
      f"{sum(1 for r in rows if r['fid'] in cited and not is_game(r))})")
    # referenced = has a caller (call/jmp, recovered thunk call, lea) or sits in a pointer table
    refd = lambda i: bool(m.callers.get(i)) or i in m.table_of or m.taken.get(i, 0) > 0
    unk_rows = [i for i, r in enumerate(rows) if r["sub"] == "unk"]
    w(f"- rows still `unk`: **{len(unk_rows)}** (bytes: {sum(m.size[i] for i in unk_rows)}); "
      f"{sum(1 for i in unk_rows if not refd(i))} of them are referenced by nothing at all (no call, no "
      f"pointer, only their incremental-link thunk): dead code the linker kept (/OPT:NOREF)")
    dead_game = [i for i in game if not refd(i)]
    w(f"- unreferenced game functions (dead code, left out of the gap lists below): {len(dead_game)}\n")
    w("### Check against functions our port cites\n")
    w("Functions cited in src/ that were `unk` before this run and lie in the game address zone "
      "(below 0x140a40000; above it, src/ also cites Wwise and Havok internals) are known game code. "
      "What the classifier made of them:\n")
    cz = Counter()
    for i, r in enumerate(rows):
        e = log.get(r["fid"])
        was_unk = r["sub"] == "unk" or (e and e["old"] == "unk")
        if r["fid"] in cited and was_unk and m.addrs[i] < 0x140a40000:
            cz["game" if is_game(r) else r["sub"]] += 1
    w("| sorted as | rows |\n|---|---:|")
    for k, v in cz.most_common():
        w(f"| {k} | {v} |")
    w("")
    w("### Uncited game functions by subsystem\n")
    w("| sub | uncited | bytes | cited | cited % |\n|---|---:|---:|---:|---:|")
    per = defaultdict(lambda: [0, 0, 0])
    for i in game:
        s = rows[i]["sub"]
        if rows[i]["fid"] in cited:
            per[s][2] += 1
        else:
            per[s][0] += 1
            per[s][1] += m.size[i]
    for s, (u, b, c) in sorted(per.items(), key=lambda x: -x[1][1]):
        w(f"| {s} | {u} | {b} | {c} | {100 * c / max(1, u + c):.1f} |")
    ncall = lambda i: len(m.callers.get(i, ()))
    unc = [i for i in game if rows[i]["fid"] not in cited and refd(i)]

    def line(i):
        r = rows[i]
        e = log.get(r["fid"])
        hint = ""
        for s_ in m.strs.get(i, ()):
            t = m.str_text.get(s_, "")
            if len(t) >= 4 and not string_kind(t):
                hint = t[:40].replace("|", "/").replace("\n", " ")
                break
        nm = (r["ns"] + "::" if r["ns"] else "") + r["name"]
        how = e["method"] if e else "earlier sheet"
        return f"| {r['fid']} | {r['addr']} | {r['sub']} | {m.size[i]} | {ncall(i)} | {nm[:50]} | {how} | {hint} |"

    hdr = "| fid | addr | sub | bytes | callers | name | sorted by | first own string |\n|---|---|---|---:|---:|---|---|---|"
    w("\n### Likely gaps: the 50 largest uncited game functions\n")
    w(hdr)
    for i in sorted(unc, key=lambda i: -m.size[i])[:50]:
        w(line(i))
    w("\n### Likely gaps: the 50 most-called uncited game functions (>= 64 bytes)\n")
    w(hdr)
    for i in sorted((i for i in unc if m.size[i] >= 64), key=lambda i: (-ncall(i), -m.size[i]))[:50]:
        w(line(i))
    w("\n### Largest uncited per subsystem (top 5 each)\n")
    w(hdr)
    for s in sorted(per, key=lambda s: -per[s][1]):
        for i in sorted((i for i in unc if rows[i]["sub"] == s), key=lambda i: -m.size[i])[:5]:
            w(line(i))
    w("\n## Holdout agreement (sorted rows hidden, name/ns/sub, classified blind)\n")
    for title, blk in (("random 15% of sorted rows", 0), ("15% hidden in whole 100-row address windows", 100)):
        res = cmd_holdout(0.15, 1, block=blk, quiet=True)
        w(f"\n**{title}**\n")
        w("| truth | n | same kind | as game | as thirdparty | as compiler | left unk |\n|---|---:|---:|---:|---:|---:|---:|")
        for k in ("game", "thirdparty", "compiler"):
            d = res.get(k, {})
            w(f"| {k} | {d.get('n', 0)} | {d.get('kind_ok', 0)} ({100 * d.get('kind_ok', 0) / max(1, d.get('n', 0)):.1f}%) | "
              f"{d.get('as_game', '-')} | {d.get('as_thirdparty', '-')} | {d.get('as_compiler', '-')} | {d.get('unk', 0)} |")
        g = res.get("game-sub", {})
        w(f"\nGame subsystem: {g.get('decided', 0)} decided, {g.get('ok', 0)} right "
          f"({100 * g.get('ok', 0) / max(1, g.get('decided', 0)):.1f}%), {g.get('undetermined', 0)} left as `game`.\n")
        w("| sub | n | right |\n|---|---:|---:|")
        for k in sorted(x for x in res if x.startswith("sub:")):
            w(f"| {k[4:]} | {res[k].get('n', 0)} | {res[k].get('ok', 0)} |")
        w("\n| rule | n | right kind |\n|---|---:|---:|")
        for k in sorted(x for x in res if x.startswith("method:")):
            w(f"| {k[7:]} | {res[k].get('n', 0)} | {res[k].get('ok', 0)} |")
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(L) + "\n")
    print(f"wrote {path}")


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else "dry"
    if cmd == "run":
        cmd_run(True)
    elif cmd == "dry":
        cmd_run(False)
    elif cmd == "holdout":
        cmd_holdout(float(sys.argv[2]) if len(sys.argv) > 2 else 0.15, int(sys.argv[3]) if len(sys.argv) > 3 else 1)
    elif cmd == "report" and len(sys.argv) > 2:
        cmd_report(sys.argv[2])
    else:
        sys.exit(__doc__)
