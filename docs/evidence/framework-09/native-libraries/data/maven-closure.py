# Resolves a Maven coordinate's compile+runtime closure from POMs only, and sizes each artifact with HEAD.
# Approximation: highest version wins (Gradle's default); no Gradle module metadata, no exclusions by constraint.
import sys,re,urllib.request,xml.etree.ElementTree as ET,functools
R=["https://dl.google.com/dl/android/maven2/","https://repo1.maven.org/maven2/"]
UA={"User-Agent":"scion-research"}
def get(p):
    for r in R:
        try: return urllib.request.urlopen(urllib.request.Request(r+p,headers=UA),timeout=30).read(),r
        except Exception: pass
    return None,None
def head(u):
    try: return int(urllib.request.urlopen(urllib.request.Request(u,headers=UA,method="HEAD"),timeout=30).headers.get("Content-Length",0))
    except Exception: return None
def latest(ga):
    g,a=ga.split(":");b,_=get(f"{g.replace('.','/')}/{a}/maven-metadata.xml")
    if not b: return None
    v=[x.text for x in ET.fromstring(b).iter("version")]
    s=[x for x in v if re.fullmatch(r"[\d.]+",x)]
    return (sorted(s,key=vk) or v)[-1]
def vk(v): return [int(x) if x.isdigit() else -1 for x in re.split(r"[.\-]",v)]
def strip(e):
    for x in e.iter(): x.tag=re.sub(r"\{.*\}","",x.tag)
    return e
@functools.lru_cache(None)
def pom(g,a,v):
    b,r=get(f"{g.replace('.','/')}/{a}/{v}/{a}-{v}.pom")
    if not b: return None
    e=strip(ET.fromstring(b));p={"project.version":v,"project.groupId":g,"version":v,"pom.version":v}
    mg={}
    par=e.find("parent")
    if par is not None:
        q=pom(par.findtext("groupId"),par.findtext("artifactId"),par.findtext("version"))
        if q: p={**q["p"],**p};mg.update(q["mg"])
    for x in (e.find("properties") if e.find("properties") is not None else []): p[x.tag]=(x.text or "").strip()
    def s(t):
        for _ in range(5): t=re.sub(r"\$\{([^}]+)\}",lambda m:p.get(m[1],m[0]),t or "")
        return t.strip()
    dm=e.find("dependencyManagement/dependencies")
    for d in (dm if dm is not None else []):
        dg,da,dv=s(d.findtext("groupId")),s(d.findtext("artifactId")),s(d.findtext("version"))
        if d.findtext("scope")=="import":
            q=pom(dg,da,dv)
            if q: mg={**q["mg"],**mg}
        else: mg[(dg,da)]=dv
    deps=[]
    ds=e.find("dependencies")
    for d in (ds if ds is not None else []):
        if (d.findtext("scope") or "compile") not in("compile","runtime") or d.findtext("optional")=="true": continue
        dg,da=s(d.findtext("groupId")),s(d.findtext("artifactId"))
        dv=s(d.findtext("version")) or mg.get((dg,da),"")
        deps.append((dg,da,dv.strip("[]").split(",")[0]))
    lic=[l.findtext("name") for l in e.iter("license")]
    return dict(p=p,mg=mg,deps=deps,pk=e.findtext("packaging") or "jar",r=r,lic=lic)
def clos(c):
    g,a,v=c.split(":");ch={}
    q=[(g,a,v)]
    while q:
        g,a,v=q.pop()
        if (g,a) in ch and vk(ch[(g,a)])>=vk(v): continue
        ch[(g,a)]=v
        x=pom(g,a,v)
        if x: q+=x["deps"]
    # drop artefacts only reachable via superseded versions
    root=tuple(c.split(":")[:2]);live=set();q=[root]
    while q:
        k=q.pop()
        if k in live: continue
        live.add(k);x=pom(*k,ch[k])
        if x: q+=[(d[0],d[1]) for d in x["deps"]]
    tot=0;n=0;miss=[];rows=[]
    for k in sorted(live):
        x=pom(*k,ch[k])
        if not x: miss.append(":".join(k)+":"+ch[k]);continue
        if x["pk"]=="pom": continue
        base=f"{x['r']}{k[0].replace('.','/')}/{k[1]}/{ch[k]}/{k[1]}-{ch[k]}."
        sz=None
        for ext in (["aar","jar"] if x["pk"]=="aar" else ["jar","aar"]):
            sz=head(base+ext)
            if sz: break
        if sz: tot+=sz;n+=1;rows.append((sz,":".join(k)+":"+ch[k]))
        else: miss.append(":".join(k)+":"+ch[k])
    own=[r[0] for r in rows if r[1]==c]
    x=pom(*c.split(":"))
    print(f"{c} | own {own[0]/1024 if own else 0:.0f} KB | closure {n} artefacts {tot/1024:.0f} KB | androidx {sum(1 for r in rows if 'androidx' in r[1])} kotlin {sum(1 for r in rows if 'kotlin' in r[1])} gms {sum(1 for r in rows if 'com.google.android.gms' in r[1])} | lic {x and x['lic']} | miss {miss}")
    print("    top:",", ".join(f"{b} {s//1024}K" for s,b in sorted(rows,reverse=True)[:5]),flush=True)
for a in sys.argv[1:]:
    if a.count(":")==1:
        v=latest(a);print("latest",a,v,flush=True)
        if v: 
            try: clos(a+":"+v)
            except Exception as ex: print("  ERR",ex)
    else: clos(a)
