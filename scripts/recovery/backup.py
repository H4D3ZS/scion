#!/usr/bin/env python3
"""Backs up what exists only on this machine, seals it, and proves that it can be restored. Python 3.9, git and tar only.

  backup.py create  [--repo DIR] [--out DIR] [--extra FILE]        a folder scion-backup-<UTC time>/ with a MANIFEST.json
  backup.py seal    FOLDER [--passphrase-file FILE]                an encrypted disk image of it, checked from the inside
  backup.py verify  FOLDER [--into DIR] [--report FILE]            restores the repository from FOLDER alone and compares

create   Every branch, tag and worktree head, pushed or not, as one git bundle; the raw .git; the uncommitted and untracked
         files of every worktree; the gate's state (logs, rounds, session evidence); and what --extra lists: one path per
         line, relative to the home folder. Private folders are named there and never in this script. The repository is only
         read, except for refs/backup/worktree/*, which keep the heads of detached worktrees reachable for the bundle.
seal     AES-256, by macOS itself, so that a fresh Mac opens it without installing anything. It asks for the passphrase twice,
         or reads it from the file, and passes it on standard input: it is on no command line and in no log. Whoever loses
         it loses the backup.
verify   Hashes every file against the manifest, fetches the bundle into an empty repository, compares every ref, checks the
         object graph, puts the uncommitted work back into fresh worktrees and compares their status. Exits 1 on any difference.

A backup can hold old credentials and private notes. Seal it before it leaves the machine. Deleting one revokes nothing.
"""
import argparse, datetime, getpass, hashlib, json, os, pathlib, shutil, subprocess, sys, tarfile, tempfile

HOME = pathlib.Path.home()
GATE_HOME = pathlib.Path(os.environ.get("SCION_GATE_HOME", HOME / ".scion-gate"))
# Large and made again by a build, or a key that must not travel.
LEFT_OUT = {"wt", "backup", "fresh", "bin", "remote.env"}


def run(*command, cwd=None, check=True, **more):
    done = subprocess.run([str(c) for c in command], cwd=cwd, capture_output=True, text=True, errors="replace", **more)
    if check and done.returncode:
        sys.exit(f"{' '.join(map(str, command))[:200]}: exit {done.returncode}\n{done.stderr.strip()[-800:]}")
    return done.stdout


def git(repo, *args, **more):
    return run("git", "-C", repo, *args, **more)


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def worktrees(repo):
    rows, row = [], {}
    for line in git(repo, "worktree", "list", "--porcelain").splitlines() + [""]:
        if not line:
            if row and "bare" not in row:
                rows.append(row)
            row = {}
            continue
        key, _, value = line.partition(" ")
        row[key] = value
    names = set()
    for row in rows:
        name = pathlib.Path(row["worktree"]).name
        while name in names:
            name += "-2"
        names.add(name)
        row["name"] = name
    return rows


def pack(target, base, names):
    """`names` under `base` as a tar, without what a build makes again. False when none of them exists."""
    names = [n for n in names if (base / n).exists() or (base / n).is_symlink()]
    if not names:
        return False
    target.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(target, "w") as tar:
        for name in names:
            tar.add(base / name, arcname=name)
    return True


def create(args):
    repo = pathlib.Path(args.repo).resolve()
    git(repo, "rev-parse", "--git-dir")
    now = datetime.datetime.now(datetime.timezone.utc)
    out = pathlib.Path(args.out).expanduser() / f"scion-backup-{now:%Y-%m-%dT%H%MZ}"
    out.mkdir(parents=True)
    (out / "repo").mkdir()

    trees = worktrees(repo)
    for tree in trees:
        git(repo, "update-ref", f"refs/backup/worktree/{tree['name']}", tree["HEAD"])
    # The refs first: a commit made while this runs is then missing from the list, not from the bundle.
    refs = git(repo, "for-each-ref", "--format=%(objectname) %(refname)")
    run("git", "-C", repo, "bundle", "create", "--quiet", out / "repo/scion-all.bundle", "--all")
    git(repo, "bundle", "verify", "--quiet", out / "repo/scion-all.bundle")
    (out / "repo/refs.txt").write_text(refs)
    common = pathlib.Path(git(repo, "rev-parse", "--path-format=absolute", "--git-common-dir").strip())
    pack(out / "repo/dot-git.tar", common.parent, [common.name])

    for tree in trees:
        path = pathlib.Path(tree["worktree"])
        status = git(path, "status", "--porcelain", "--untracked-files=all", check=False) if path.is_dir() else ""
        tree["status"] = status.splitlines()
        if not status:
            continue
        at = out / "uncommitted" / tree["name"]
        at.mkdir(parents=True)
        done = subprocess.run(["git", "-C", str(path), "diff", "HEAD", "--binary"], capture_output=True, check=True)
        (at / "changes.diff").write_bytes(done.stdout)
        untracked = [n for n in git(path, "ls-files", "--others", "--exclude-standard", "-z").split("\0") if n]
        pack(at / "untracked.tar", path, untracked)
    (out / "repo/worktrees.json").write_text(json.dumps(trees, indent=1) + "\n")

    if GATE_HOME.is_dir():
        real = GATE_HOME.resolve()
        pack(out / "gate/gate-home.tar", real, sorted(p.name for p in real.iterdir() if p.name not in LEFT_OUT))
    missing = []
    if args.extra:
        for line in pathlib.Path(args.extra).expanduser().read_text().splitlines():
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            name = line.strip("./").replace("/", "_") or "extra"
            if not pack(out / "extra" / f"{name}.tar", HOME, [line]):
                missing.append(line)

    facts = out / "machine/facts.txt"
    facts.parent.mkdir()
    with facts.open("w") as f:
        for command in (["sw_vers"], ["uname", "-m"], ["xcodebuild", "-version"], ["rustc", "-Vv"], ["cargo", "-V"], ["rustup", "toolchain", "list"],
                        ["rustup", "target", "list", "--installed"], ["cargo", "install", "--list"], ["cargo", "deny", "--version"],
                        ["cargo", "audit", "--version"], ["python3", "--version"], ["git", "--version"]):
            try:
                done = subprocess.run(command, capture_output=True, text=True, timeout=60)
                f.write(f"$ {' '.join(command)}\n{done.stdout}{done.stderr if done.returncode else ''}\n")
            except (OSError, subprocess.TimeoutExpired) as error:
                f.write(f"$ {' '.join(command)}\nnot available: {type(error).__name__}\n\n")
        sdk = pathlib.Path(os.environ.get("ANDROID_HOME", HOME / "Library/Android/sdk"))
        for part in ("platforms", "build-tools", "ndk", "system-images", "cmdline-tools"):
            f.write(f"android {part}: {', '.join(sorted(p.name for p in (sdk / part).glob('*')) or ['none'])}\n")

    for name in ("RESTORE.md", "SCION_MACHINE_RECOVERY_REPORT.md"):
        if (repo / "docs" / name).is_file():
            shutil.copy2(repo / "docs" / name, out / name)
    shutil.copy2(__file__, out / "backup.py")

    unpushed = git(repo, "rev-list", "--count", "--branches", "--tags", "--not", "--remotes").strip()
    files = sorted(p for p in out.rglob("*") if p.is_file())
    manifest = {
        "schema": 1,
        "made_utc": now.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "branch": git(repo, "rev-parse", "--abbrev-ref", "HEAD").strip(),
        "commit": git(repo, "rev-parse", "HEAD").strip(),
        "refs": len(refs.splitlines()),
        "branches": sum(" refs/heads/" in line for line in refs.splitlines()),
        "tags": sum(" refs/tags/" in line for line in refs.splitlines()),
        "worktrees": len(trees),
        "worktrees_with_uncommitted_work": [t["name"] for t in trees if t["status"]],
        "commits_on_no_remote": int(unpushed),
        "missing_extra_paths": missing,
        "sensitive": "May hold old credentials and private notes. Keep it encrypted. Deleting it revokes nothing.",
        "files": {str(p.relative_to(out)): {"bytes": p.stat().st_size, "sha256": sha256(p)} for p in files},
    }
    (out / "MANIFEST.json").write_text(json.dumps(manifest, indent=1) + "\n")
    size = sum(f["bytes"] for f in manifest["files"].values())
    print(f"created {out}: {len(files)} files, {size / 2**30:.2f} GiB, {manifest['refs']} refs, {manifest['worktrees']} worktrees "
          f"({len(manifest['worktrees_with_uncommitted_work'])} with uncommitted work), {unpushed} commits on no remote")
    for path in missing:
        print(f"  not there, so not in it: ~/{path}")
    return 0


def seal(args):
    folder = pathlib.Path(args.folder).resolve()
    if not (folder / "MANIFEST.json").is_file():
        sys.exit(f"{folder} has no MANIFEST.json: make it with `create`")
    # A line end is not part of the passphrase. `hdiutil` takes everything it is given.
    if args.passphrase_file:
        secret = pathlib.Path(args.passphrase_file).read_bytes().rstrip(b"\r\n")
    else:
        secret = getpass.getpass("Passphrase for the backup (12 or more characters): ").encode()
        if getpass.getpass("The same again: ").encode() != secret:
            sys.exit("the two are not the same")
    if len(secret) < 12:
        sys.exit("the passphrase is shorter than 12 characters")
    image = folder.with_suffix(".dmg")
    if image.exists():
        sys.exit(f"{image} exists")
    made = subprocess.run(["hdiutil", "create", "-quiet", "-srcfolder", str(folder), "-volname", folder.name, "-fs", "APFS", "-format", "UDZO",
                           "-encryption", "AES-256", "-stdinpass", str(image)], input=secret, capture_output=True)
    if made.returncode:
        sys.exit(f"hdiutil create: exit {made.returncode}: {made.stderr.decode(errors='replace')[-400:]}")
    digest = sha256(image)
    image.with_name(image.name + ".sha256").write_text(f"{digest}  {image.name}\n")
    print(f"sealed {image}: {image.stat().st_size / 2**30:.2f} GiB, SHA-256 {digest}")

    wrong = subprocess.run(["hdiutil", "attach", "-quiet", "-nobrowse", "-readonly", "-stdinpass", str(image)], input=secret + b"x", capture_output=True)
    if wrong.returncode == 0:
        sys.exit("the image opened with a wrong passphrase")
    with tempfile.TemporaryDirectory(prefix="scion-seal-") as mount:
        opened = subprocess.run(["hdiutil", "attach", "-quiet", "-nobrowse", "-readonly", "-mountpoint", mount, "-stdinpass", str(image)],
                                input=secret, capture_output=True)
        if opened.returncode:
            sys.exit(f"the image does not open again: {opened.stderr.decode(errors='replace')[-400:]}")
        try:
            args.folder, args.into = mount, None
            code = verify(args)
        finally:
            subprocess.run(["hdiutil", "detach", "-quiet", mount], capture_output=True)
    print("a wrong passphrase was refused; " + ("the sealed image restores" if code == 0 else "THE SEALED IMAGE DOES NOT RESTORE"))
    return code


def verify(args):
    folder = pathlib.Path(args.folder).resolve()
    manifest = json.loads((folder / "MANIFEST.json").read_text())
    faults, report = [], {"made_utc": manifest["made_utc"], "commit": manifest["commit"]}

    there = {str(p.relative_to(folder)) for p in folder.rglob("*") if p.is_file()} - {"MANIFEST.json"}
    there = {n for n in there if not n.startswith(".")}  # What macOS leaves on a volume.
    faults += [f"missing: {n}" for n in sorted(set(manifest["files"]) - there)] + [f"not in the manifest: {n}" for n in sorted(there - set(manifest["files"]))]
    good = 0
    for name, want in manifest["files"].items():
        if name in there:
            if sha256(folder / name) == want["sha256"]:
                good += 1
            else:
                faults.append(f"changed: {name}")
    report["files"] = f"{good} of {len(manifest['files'])} have the recorded SHA-256"
    tars = [n for n in manifest["files"] if n.endswith(".tar") and n in there]
    for name in tars:
        try:
            with tarfile.open(folder / name) as tar:
                members = sum(1 for _ in tar)
            if not members:
                faults.append(f"empty: {name}")
        except (tarfile.TarError, OSError) as error:
            faults.append(f"unreadable: {name}: {error}")
    report["archives"] = f"{len(tars)} read to the end"

    work = pathlib.Path(args.into).expanduser() if args.into else pathlib.Path(tempfile.mkdtemp(prefix="scion-restore-"))
    work.mkdir(parents=True, exist_ok=True)
    try:
        repo = work / "scion"
        if repo.exists():
            sys.exit(f"{repo} exists")
        refs = [line.split(" ", 1) for line in (folder / "repo/refs.txt").read_text().splitlines()]
        run("git", "init", "--quiet", f"--object-format={'sha256' if len(refs[0][0]) == 64 else 'sha1'}", repo)
        # Into a namespace of their own first, so that nothing here depends on what is checked out.
        git(repo, "fetch", "--quiet", folder / "repo/scion-all.bundle", "+refs/*:refs/*", "--update-head-ok")
        have = dict(reversed(line.split(" ", 1)) for line in git(repo, "for-each-ref", "--format=%(objectname) %(refname)").splitlines())
        lost = [name for sha, name in refs if have.get(name) != sha]
        faults += [f"ref differs: {name}" for name in lost]
        report["refs"] = f"{len(refs) - len(lost)} of {len(refs)} are at the recorded commit"
        for kind, prefix in (("branches", "refs/heads/"), ("tags", "refs/tags/"), ("worktree_heads", "refs/backup/worktree/")):
            named = [name for _, name in refs if name.startswith(prefix)]
            report[kind] = f"{sum(name not in lost for name in named)} of {len(named)}"
        checked = subprocess.run(["git", "-C", str(repo), "fsck", "--connectivity-only", "--no-dangling"], capture_output=True, text=True)
        report["object_graph"] = "complete" if checked.returncode == 0 else "broken"
        if checked.returncode:
            faults.append(f"git fsck: exit {checked.returncode}: {checked.stderr.strip()[-300:]}")
        report["commits"] = int(git(repo, "rev-list", "--count", "--all"))

        put_back = 0
        for tree in json.loads((folder / "repo/worktrees.json").read_text()):
            if not tree["status"]:
                continue
            at, saved = work / "worktrees" / tree["name"], folder / "uncommitted" / tree["name"]
            git(repo, "worktree", "add", "--quiet", "--detach", at, tree["HEAD"])
            if (saved / "changes.diff").stat().st_size:
                done = subprocess.run(["git", "-C", str(at), "apply", "--binary", "--whitespace=nowarn", str(saved / "changes.diff")], capture_output=True, text=True)
                if done.returncode:
                    faults.append(f"{tree['name']}: the saved changes do not apply: {done.stderr.strip()[-200:]}")
            if (saved / "untracked.tar").is_file():
                with tarfile.open(saved / "untracked.tar") as tar:
                    tar.extractall(at)
            # What was staged comes back unstaged; the content is what counts.
            names = lambda rows: sorted(row[3:].split(" -> ")[-1] for row in rows)
            status = git(at, "status", "--porcelain", "--untracked-files=all").splitlines()
            if names(status) == names(tree["status"]):
                put_back += 1
            else:
                faults.append(f"{tree['name']}: {len(status)} changed files came back of {len(tree['status'])}")
        report["uncommitted_work"] = f"{put_back} of {len(manifest['worktrees_with_uncommitted_work'])} worktrees put back"
    finally:
        if not args.into:
            shutil.rmtree(work, ignore_errors=True)
    report["faults"] = faults
    report["result"] = "failed" if faults else "passed"
    text = json.dumps(report, indent=1)
    print(text)
    if getattr(args, "report", None):
        pathlib.Path(args.report).write_text(text + "\n")
    return 1 if faults else 0


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    one = commands.add_parser("create")
    one.add_argument("--repo", default=".")
    one.add_argument("--out", default=str(HOME))
    one.add_argument("--extra", help="a file with one path per line, relative to the home folder")
    two = commands.add_parser("seal")
    two.add_argument("folder")
    two.add_argument("--passphrase-file")
    two.add_argument("--report")
    three = commands.add_parser("verify")
    three.add_argument("folder")
    three.add_argument("--into")
    three.add_argument("--report")
    args = parser.parse_args()
    return {"create": create, "seal": seal, "verify": verify}[args.command](args)


if __name__ == "__main__":
    sys.exit(main())
