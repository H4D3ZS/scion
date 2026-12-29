#!/usr/bin/env python3
"""Bytes an agent is sent: the tool list, answers, and the guide. usage: mcp-size.py <scion binary> <project root>"""
import json, subprocess, sys
S, ROOT = sys.argv[1:3]
def run(*a): return subprocess.run([S,*a],capture_output=True,cwd=ROOT,timeout=600)
def mcp(calls):
    lines=[json.dumps({"jsonrpc":"2.0","id":i,"method":m,"params":p}) for i,(m,p) in enumerate(calls)]
    out=subprocess.run([S,"mcp","--read-only","--root",ROOT],input="\n".join(lines)+"\n",capture_output=True,text=True,timeout=900).stdout
    return [json.loads(l) for l in out.splitlines()]
call=lambda name,args:("tools/call",{"name":name,"arguments":args})
TASKS=["Build a signup form with email and password. Show an error under a field that is not valid, keep the fields above the keyboard, and test it.",
"A list of 5000 contacts with a search field","Fetch orders from a JSON server and show loading, an error and a retry button","Cards that fade in and can be swiped away",
"Take a photo and save it to the gallery","Dark theme switch that is still there on the next launch","Sell a subscription with in-app purchases","Confirm before deleting, with undo"]
probe=[("tools/list",{})]+[call("scion_context",{"task":t}) for t in TASKS]+[call("inspect_tree",{}),call("scion_knowledge_search",{"query":"could not execute process never executed"}),
 call("scion_api",{"action":"show","query":"Signal"}),call("search",{"query":"with_host"}),call("scion_native",{})]
answers=mcp(probe)
size=lambda v:len(json.dumps(v,separators=(",",":"),ensure_ascii=False).encode())
print("tools/list",size(answers[0]["result"]))
one=two=0
for (m,p),a in zip(probe[1:],answers[1:]):
    r=a["result"]; text=len(r["content"][0]["text"].encode()); whole=size(r); one+=text; two+=whole
    label=p["name"]+" "+(p["arguments"].get("task") or p["arguments"].get("query") or "")[:44]
    print(f"{label:62} text {text:7}  as sent {whole:7}")
print("sum of text",one,"sum as sent",two,f"factor {two/one:.2f}")
ctx=[len(a["result"]["structuredContent"]["context"].encode()) for a in answers[1:1+len(TASKS)]]
print("context of the eight tasks: min",min(ctx),"mean",sum(ctx)//len(ctx),"max",max(ctx))
print("docs --guide",len(run("docs","--guide").stdout),"docs --llms",len(run("docs","--llms").stdout))
