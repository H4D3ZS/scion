# Downloads a Maven closure (reusing A14's resolver) and reads, without building anything: merged manifest
# contributions, resource files, native libraries, and method definitions/references from the class files.
import sys,re,io,os,zipfile,struct,contextlib,urllib.request
SRC=sys.argv[1]; OUT=sys.argv[2]; COORD=sys.argv[3]
src=open(SRC).read(); src=src[:src.index("for a in sys.argv[1:]:")]
src=src.replace("    own=[r[0] for r in rows","    global ROWS; ROWS=[(r[1],pom(*r[1].split(':'))['r'],pom(*r[1].split(':'))['pk']) for r in rows]\n    own=[r[0] for r in rows")
g={}; exec(compile(src,"resolver","exec"),g); g["clos"](COORD)
os.makedirs(OUT,exist_ok=True)
def u2(b,o): return struct.unpack_from(">H",b,o)[0]
def u4(b,o): return struct.unpack_from(">I",b,o)[0]
def parse(b):
    n=u2(b,8);o=10;cp=[None]*n;i=1
    while i<n:
        t=b[o]
        if t==1: l=u2(b,o+1);cp[i]=(1,b[o+3:o+3+l]);o+=3+l
        elif t in(3,4): o+=5
        elif t in(5,6): o+=9;i+=1
        elif t in(7,8,16,19,20): cp[i]=(t,u2(b,o+1));o+=3
        elif t in(9,10,11,12,17,18): cp[i]=(t,u2(b,o+1),u2(b,o+3));o+=5
        elif t==15: o+=4
        else: raise ValueError(t)
        i+=1
    cls=lambda k: cp[cp[k][1]][1]
    this=cls(u2(b,o+2)); refs=set()
    for c in cp:
        if c and c[0] in(10,11): nt=cp[c[2]]; refs.add((cls(c[1]),cp[nt[1]][1],cp[nt[2]][1]))
    o+=6; k=u2(b,o); o+=2+2*k
    def attrs(o):
        c=u2(b,o);o+=2
        for _ in range(c): o+=6+u4(b,o+2)
        return o
    c=u2(b,o);o+=2
    for _ in range(c): o=attrs(o+6)
    m=u2(b,o);o+=2
    for _ in range(m):
        refs.add((this,cp[u2(b,o+2)][1],cp[u2(b,o+4)][1])); o=attrs(o+6)
    return m,refs
tot=dict(cls=0,meth=0,bytes=0,res=0,so=0); allrefs=set(); perms=set(); comps=[]; metas=[]; queries=0; mins={}; cs={}; app=[]
for c,r,pk in g["ROWS"]:
    G,A,V=c.split(":"); data=None
    for ext in (["aar","jar"] if pk=="aar" else ["jar","aar"]):
        p=f"{OUT}/{A}-{V}.{ext}"
        if not os.path.exists(p):
            try: open(p,"wb").write(urllib.request.urlopen(urllib.request.Request(f"{r}{G.replace('.','/')}/{A}/{V}/{A}-{V}.{ext}",headers={"User-Agent":"scion-research"}),timeout=60).read())
            except Exception: 
                if os.path.exists(p): os.remove(p)
                continue
        data=p;break
    z=zipfile.ZipFile(data); jars=[z] if data.endswith(".jar") else [zipfile.ZipFile(io.BytesIO(z.read(n))) for n in z.namelist() if n.endswith(".jar")]
    d=0
    for j in jars:
        for n in j.namelist():
            if n.endswith(".class") and "META-INF" not in n and "module-info" not in n:
                b=j.read(n); m,rf=parse(b); tot["cls"]+=1; tot["meth"]+=m; tot["bytes"]+=len(b); allrefs|=rf; d+=m
    if data.endswith(".aar"):
        tot["res"]+=sum(1 for n in z.namelist() if n.startswith("res/") and not n.endswith("/")); tot["so"]+=sum(1 for n in z.namelist() if n.endswith(".so"))
        m=z.read("AndroidManifest.xml").decode()
        m=re.sub(r"(?s)<!--.*?-->","",m)
        x=re.search(r'minSdkVersion="(\d+)"',m); mins[A]=int(x[1]) if x else 0
        for p in re.findall(r'<uses-permission[^>]*android:name="([^"]+)"',m): perms.add(p)
        for t,n in re.findall(r'<(activity|service|receiver|provider)\b[^>]*?android:name="([^"]+)"',m): comps.append((t,n,A))
        for n in re.findall(r'<meta-data[^>]*?android:name="([^"]+)"',m): metas.append((n,A))
        if "<queries" in m: queries+=1; 
        try:
            q=z.read("META-INF/com/android/build/gradle/aar-metadata.properties").decode()
            cs[A]=(re.search(r"minCompileSdk=(\d+)",q)[1],(re.search(r"minAndroidGradlePluginVersion=(\S+)",q) or [0,"-"])[1])
        except Exception: pass
print("artefacts",len(g["ROWS"]),"| classes",tot["cls"],"| defined methods",tot["meth"],"| unique method refs+defs",len(allrefs),"| class bytes",tot["bytes"],"| res files",tot["res"],"| .so",tot["so"])
print("permissions",sorted(perms)); print("queries in",queries,"manifests")
for t in comps: print("  ",*t)
for t in metas: print("   meta",*t)
print("max minSdk",max(mins.items(),key=lambda x:x[1])); print("max minCompileSdk",sorted(cs.items(),key=lambda x:-int(x[1][0]))[:3])
