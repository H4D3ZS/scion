#!/usr/bin/env python3
"""Deterministic context sizes for D4's eight tasks (docs/evidence/framework-08/audit/agentic-context.md, Part B).

No model and no token count: bytes of files in Git. For each task: the files read whole; the lines the auditor marked; and the
Rust items (functions, types, impl blocks, their parts when an item is over 6,000 bytes) that those lines touch, plus an
outline (signatures only) of the same files. The last two are what a retrieval that knows the code's structure would return.

usage: context.py <repo> [commit where the line ranges are valid]"""
import re, subprocess, sys
repo, at = sys.argv[1], (sys.argv[2:] or ["6bed49e9"])[0]
BIG = 6000
def show(path): return subprocess.run(["git","-C",repo,"show",f"{at}:{path}"],capture_output=True,text=True,check=True).stdout
def ranges(text):
    if text == "all": return None
    return [tuple(int(x) for x in part.split("-")) for part in text.split(", ")]
def spans(lines, lo, hi, indent):
    """Top-level blocks at `indent` between lines lo..hi (1-based, inclusive): attributes and docs belong to the item after them."""
    out, start, i = [], None, lo
    pad = " " * indent
    while i <= hi:
        line = lines[i-1]
        if not line.strip(): start=None; i+=1; continue
        if start is None: start = i
        body = line[indent:] if line.startswith(pad) else line
        if body.startswith(("//","#[","#![")): i+=1; continue
        end = i
        if not re.search(r"[;}]\s*(//.*)?$", line) or line.count("{") > line.count("}"):
            j = i+1
            while j <= hi and not re.match(re.escape(pad)+r"[})\]]", lines[j-1]): j += 1
            end = min(j, hi)
        out.append((start,end)); start=None; i = end+1
    return out
def items(lines, wanted):
    """Item spans that a wanted range touches; a big one is opened one level, keeping its first and last line."""
    size = lambda s,e: sum(len(l.encode())+1 for l in lines[s-1:e])
    keep=set()
    def take(s,e,depth):
        if size(s,e) <= BIG or depth == 2:
            keep.update(range(s,e+1)); return
        head = next((n for n in range(s,e+1) if lines[n-1].rstrip().endswith("{")), s)
        inner = [x for x in spans(lines, head+1, e-1, (depth+1)*4)]
        if not inner: keep.update(range(s,e+1)); return
        keep.update(range(s,head+1)); keep.add(e)
        for a,b in inner:
            if any(a<=hi and b>=lo for lo,hi in wanted): take(a,b,depth+1)
    for s,e in spans(lines,1,len(lines),0):
        if any(s<=hi and e>=lo for lo,hi in wanted): take(s,e,0)
    return sum(len(lines[n-1].encode())+1 for n in keep)
SIG = re.compile(r"^\s*(pub(\([a-z]+\))? )?(const |async |unsafe )*(fn|struct|enum|trait|type|impl|mod|const|static)\b.*")
def outline(lines): return sum(len(re.sub(r"\s*\{.*$","",l).encode())+8 for l in lines if SIG.match(l))
TASKS = {
 "a button styling": [("crates/scion-ui/src/components.rs","29-272"),("crates/scion-cli/src/eject_templates/button.rs","all"),("crates/scion-ui/src/theme.rs","10-103"),("crates/scion-ui/tests/p2_components.rs","1-90"),("crates/scion-ui/tests/design_system.rs","613-746")],
 "b transition timing": [("crates/scion-ui/src/router_host.rs","47-54, 741-782, 1100-1175"),("crates/scion-layout/src/motion.rs","14-150")],
 "c business rule": [("examples/scion-travel/src/store.rs","1-155, 455-600"),("examples/scion-travel/src/data.rs","405-490, 542-577"),("examples/scion-travel/src/screens/journeys.rs","325-428"),("examples/scion-travel/tests/workflows.rs","1-125, 191-211"),("docs/TRAVEL_LAB_SPEC.md","all")],
 "d API call": [("crates/scion-agent-protocol/src/t3.rs","1-65, 289-316, 558-581"),("crates/scion-agent-protocol/src/lib.rs","630-683, 722-780"),("crates/scion-agent-protocol/tests/protocol_tests.rs","267-319")],
 "e persistence query": [("examples/scion-travel/src/store.rs","1-155"),("examples/scion-travel/src/data.rs","628-695"),("crates/scion-platform/src/storage.rs","60-176"),("examples/scion-travel/tests/workflows.rs","212-250")],
 "f new screen": [("docs/TRAVEL_LAB_SPEC.md","all"),("examples/scion-travel/src/routes.rs","all"),("examples/scion-travel/src/screens/mod.rs","1-96"),("examples/scion-travel/src/screens/saved.rs","1-98"),("examples/scion-travel/src/ui.rs","1-68"),("examples/scion-travel/src/store.rs","1-155"),("examples/scion-travel/src/data.rs","405-421, 665-695"),("examples/scion-travel/tests/screens.rs","1-175")],
 "h theme colours": [("crates/scion-ui/src/theme.rs","10-235, 377-447"),("crates/scion-ui/src/presets.rs","66-118, 180-200, 520-575, 631-676")],
}
total=[0]*4
print(f"{'task':22}{'whole':>9}{'marked':>9}{'items':>9}{'outline':>9}{'items+outline':>15}{'cut':>7}")
for name, files in TASKS.items():
    whole=marked=item=out=0
    for path, want in files:
        text=show(path); lines=text.splitlines(); n=len(text.encode()); whole+=n
        r=ranges(want)
        if r is None: marked+=n; item+=n; continue
        marked+=sum(len(l.encode())+1 for lo,hi in r for l in lines[lo-1:hi])
        item+=items(lines,r); out+=outline(lines)
    for i,v in enumerate((whole,marked,item,out)): total[i]+=v
    print(f"{name:22}{whole:9}{marked:9}{item:9}{out:9}{item+out:15}{100-100*(item+out)/whole:6.0f}%")
w,m,i,o=total
print(f"{'all seven':22}{w:9}{m:9}{i:9}{o:9}{i+o:15}{100-100*(i+o)/w:6.0f}%")
