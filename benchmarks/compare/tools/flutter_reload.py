"""Times Flutter hot reload / hot restart on a device through `flutter run --machine`.

usage: python3 -I flutter_reload.py <flutter> <project dir> <device id> [edits]
Each edit changes a visible string in lib/main.dart, then requests app.restart (reload) and times
the request until its response; then times one full restart. The file is restored afterwards.
"""
import json, subprocess, sys, time, threading, queue, pathlib, re

flutter, project, device = sys.argv[1], pathlib.Path(sys.argv[2]), sys.argv[3]
edits = int(sys.argv[4]) if len(sys.argv) > 4 else 3
main = project / "lib" / "main.dart"
original = main.read_text()
proc = subprocess.Popen([flutter, "run", "--machine", "--debug", "-d", device, "--dart-define=SCION_BENCH=theme_rebuild"],
                        cwd=project, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
events = queue.Queue()
def pump():
    for line in proc.stdout:
        line = line.strip()
        if line.startswith("[{") and line.endswith("}]"):
            for m in json.loads(line):
                events.put(m)
threading.Thread(target=pump, daemon=True).start()

def wait(pred, timeout):
    end = time.time() + timeout
    while time.time() < end:
        try:
            m = events.get(timeout=max(0.01, end - time.time()))
        except queue.Empty:
            break
        if pred(m):
            return m
    raise SystemExit("timed out")

app_id = wait(lambda m: m.get("event") == "app.started", 600)["params"]["appId"]
time.sleep(3)
rid = 0
def restart(full):
    global rid
    rid += 1
    req = [{"id": rid, "method": "app.restart", "params": {"appId": app_id, "fullRestart": full, "pause": False}}]
    t = time.time()
    proc.stdin.write(json.dumps(req) + "\n"); proc.stdin.flush()
    resp = wait(lambda m: m.get("id") == rid, 120)
    return (time.time() - t) * 1000, resp.get("result", {}).get("code")
try:
    for i in range(edits):
        main.write_text(re.sub(r"'Preset \$\{", f"'Preset v{i} ${{", original, count=1))
        ms, code = restart(False)
        print(json.dumps({"framework": "flutter", "kind": "reload", "ms": round(ms), "code": code}))
    ms, code = restart(True)
    print(json.dumps({"framework": "flutter", "kind": "restart", "ms": round(ms), "code": code}))
finally:
    main.write_text(original)
    proc.stdin.write(json.dumps([{"id": 999, "method": "app.stop", "params": {"appId": app_id}}]) + "\n"); proc.stdin.flush()
    time.sleep(2); proc.kill()
