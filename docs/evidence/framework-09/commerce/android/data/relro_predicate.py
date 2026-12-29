# Compares Scion's RELRO predicate at 228e91a with an overlap predicate, on Google's four published examples and on
# the 64-bit libraries inside the .aar/.apk/.so files given as arguments. Reads only.
import sys,struct,zipfile
P=0x4000
def scion(L,R): return all(e%P==0 or any(lo<=s<hi and hi==e for lo,hi,w in L) for s,e in R)
def overlap(L,R):  # unsafe only if writable bytes share the last 16 KB page after RELRO ends
    return all(not any(w and max(lo,e)<min(hi,up) for lo,hi,w in L) for s,e in R for up in [(e+P-1)//P*P])
G={"1 (Google: non-compliant)":([(0,0xcfaf0,0),(0xdfaf0,0xdfaf0+0x4510,1)],[(0xdfaf0,0xdfaf0+0x1510)]),
   "2 (Google: compliant)":([(0,0xcfaf0,0),(0xdfaf0,0xdfaf0+0x3510,1)],[(0xdfaf0,0xdfaf0+0x510)]),
   "3 (Google: compliant)":([(0,0x680,0),(0x4680,0x4680+0x1d8,1)],[]),
   "4 (Google: compliant)":([(0,0x680,0),(0x4680,0x4680+0x980,1)],[(0x4680,0x4680+0x980)])}
for n,(L,R) in G.items(): print(f"example {n:28} scion={'pass' if scion(L,R) else 'FAIL'} overlap={'pass' if overlap(L,R) else 'FAIL'}")
def elf(b):
    po=struct.unpack_from('<Q',b,32)[0]; es,pn=struct.unpack_from('<HH',b,54); L=[];R=[]
    for i in range(pn):
        o=po+i*es; t,f=struct.unpack_from('<II',b,o); v=struct.unpack_from('<Q',b,o+16)[0]; m=struct.unpack_from('<Q',b,o+40)[0]
        if t==1:L.append((v,v+m,bool(f&2)))
        if t==0x6474e552:R.append((v,v+m))
    return L,R
for p in sys.argv[1:]:
    its=[(p,open(p,'rb').read())] if p.endswith('.so') else [(p.split('/')[-1]+'!'+n,zipfile.ZipFile(p).read(n)) for n in zipfile.ZipFile(p).namelist() if n.endswith('.so')]
    for n,b in its:
        if b[4]!=2: continue
        L,R=elf(b); print(n,'relro_end',[hex(e) for _,e in R],'scion=%s overlap=%s'%('pass' if scion(L,R) else 'FAIL','pass' if overlap(L,R) else 'FAIL'))
