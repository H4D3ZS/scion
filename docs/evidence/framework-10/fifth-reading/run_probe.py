import sys,re,os,subprocess
repo=os.getcwd(); own,harness,out,classes=sys.argv[1],sys.argv[2],sys.argv[3],sys.argv[4].split(',')
T=repo+'/crates/scion-android/tests/jvm/'
def parts(p):
    t=open(p).read().split("\n=== ")[1:]
    return [x.split("\n",1) for x in t]
files={n:b for n,b in parts(T+'notifications.txt') if n.startswith(("org/json/","android/util/","android/system/"))}
files.update({n:b for n,b in parts(T+own)})
R=repo+'/templates/android-runner/src/dev/scion/runner/'
nat={'ScionTransfers':("private static native void nativeEvent(Context app, String label, int how, long a, long b, String text);","private static void nativeEvent(Context app, String label, int how, long a, long b, String text) { Harness.event(label, how, a, b, text); }"),
 'ScionShared':("private static native void nativeReceived();","private static void nativeReceived() { Harness.HEARD.add(\"received\"); }")}
base=os.environ.get('BASE')
for c in classes:
    s=subprocess.check_output(['git','show',f'{base}:templates/android-runner/src/dev/scion/runner/{c}.java'],text=True) if base else open(R+c+'.java').read()
    if c in nat:
        assert s.count(nat[c][0])==1; s=s.replace(*nat[c])
    files[f'dev/scion/runner/{c}.java']=s
files['dev/scion/runner/Harness.java']=open(harness).read()
src=[]
for n,b in files.items():
    p=f'{out}/src/{n}'; os.makedirs(os.path.dirname(p),exist_ok=True); open(p,'w').write(b); src.append(p)
J=os.environ['JH']+'/bin/'
subprocess.check_call([J+'javac','-nowarn','-Xlint:-options','-d',out+'/classes']+src)
sys.exit(subprocess.call([J+'java','-cp',out+'/classes','dev.scion.runner.Harness'],cwd=out))
