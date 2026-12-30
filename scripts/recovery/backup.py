#!/usr/bin/env python3
"""Backs up what exists only on this machine, seals it, and proves that it can be restored. Python 3.9, git and tar only.

  backup.py create  [--repo DIR] [--out DIR] [--extra FILE] [--without WORKTREE]...
                                                                   a folder scion-backup-<UTC time>/ with a MANIFEST.json
  backup.py seal    FOLDER [--passphrase-file FILE]                an encrypted disk image of it, checked from the inside
  backup.py verify  FOLDER [--into DIR] [--report FILE]            restores the repository from FOLDER alone and compares

create   Every branch, tag, stash and worktree head, pushed or not, as one git bundle; the raw .git; the uncommitted and
         untracked files of every worktree; the gate's state (logs, rounds, session evidence); and what --extra lists: one
         path per line, relative to the home folder. Private folders are named there and never in this script. The repository
         is only read, except for refs/backup/*, which keep detached worktrees and stashes reachable for the bundle.
         A worktree that git cannot read, or whose folder is gone, stops it: its uncommitted work would be missing and
         nobody would know. --without says that you know. A worktree that changes meanwhile stops it, too. Ignored files,
         such as an .env, and nested repositories are listed and not saved. Not even listed are empty folders, and ignored
         ones named target, node_modules or __pycache__. Until it is complete the folder's name ends in .partial.
seal     AES-256, by macOS itself, so that a fresh Mac opens it without installing anything. It asks for the passphrase twice,
         or reads it from the file, and passes it on standard input: it is on no command line and in no log. Whoever loses
         it loses the backup.
verify   Hashes every file against the manifest, fetches the bundle into an empty repository, compares every ref, checks the
         object graph, puts the uncommitted work back into fresh worktrees and compares it byte for byte. Exits 1 on any
         difference, and names what was never in the backup.

A backup can hold old credentials and private notes. Seal it before it leaves the machine. Deleting one revokes nothing.
"""
import argparse, datetime, getpass, hashlib, json, os, pathlib, re, shutil, subprocess, sys, tarfile, tempfile, unicodedata

SCHEMA = 3  # 1 compared patches and not files; 2 had no whole files beside a patch.
HOME = pathlib.Path.home()
GATE_HOME = pathlib.Path(os.environ.get("SCION_GATE_HOME", HOME / ".scion-gate"))
# Large and made again by a build, or a key that must not travel.
LEFT_OUT = {"wt", "backup", "fresh", "bin", "remote.env"}
# `git diff` follows the settings of whoever runs it. A patch has to apply on another machine all the same.
PATCH = ("-c", "core.fileMode=true", "diff", "--binary", "--full-index", "--no-color", "--no-ext-diff", "--no-textconv", "--no-renames", "--src-prefix=a/",
         "--dst-prefix=b/", "--unified=3", "--inter-hunk-context=0")
STATUS = ("-c", "core.fileMode=true", "status", "--porcelain", "--untracked-files=all", "--ignore-submodules=none", "--no-renames", "-z")
GUIDES = ("RESTORE.md", "SETUP.md", "FRESH_MACHINE_ACCEPTANCE.md", "PRIVATE_HISTORY_SYNC.md", "SCION_MACHINE_RECOVERY_REPORT.md")


class Failed(Exception):
    """A command that had to work."""


def run(*command, cwd=None, check=True, **more):
    done = subprocess.run([str(c) for c in command], cwd=cwd, capture_output=True, text=True, errors="replace", **more)
    if check and done.returncode:
        raise Failed(f"{' '.join(map(str, command))[:200]}: exit {done.returncode}\n{done.stderr.strip()[-800:]}")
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
        name = re.sub(r"[^\w.-]+", "_", pathlib.Path(row["worktree"]).name).strip(".") or "worktree"
        while name in names:
            name += "-2"
        names.add(name)
        row["name"] = name
    return rows


def pack(target, base, names, follow=False):
    """`names` under `base` as a tar. With `follow` a name that is a link is saved as what it leads to. False when none exists."""
    names = [n for n in names if (base / n).exists() or (base / n).is_symlink() and not follow]
    if not names:
        return False
    if target.exists():
        sys.exit(f"{target} exists: two things would be saved under one name")
    target.parent.mkdir(parents=True, exist_ok=True)
    with tarfile.open(target, "w") as tar:
        for name in names:
            tar.add((base / name).resolve() if follow else base / name, arcname=name)
    return True


def content(path):
    """What a file holds, to compare it with its copy: its bytes and whether it can be run, or where a link leads. Of a folder, each file."""
    if path.is_symlink():
        return f"a link to {os.readlink(path)}"
    if path.is_dir():
        return {str(p.relative_to(path)): content(p) for p in sorted(path.rglob("*")) if p.is_symlink() or not p.is_dir()}
    return sha256(path) + (", executable" if path.stat().st_mode & 0o100 else "")


def contents(root, names):
    """The content of each of `names` under `root`; None for one that is not there. A Mac also finds `a` when asked for `A`, so
    the names are looked up in the folders."""
    listed, plain = {}, lambda name: unicodedata.normalize("NFC", name)

    def there(folder, parts):
        if folder not in listed:
            listed[folder] = {plain(n) for n in os.listdir(folder)} if folder.is_dir() and not folder.is_symlink() else set()
        return plain(parts[0]) in listed[folder] and (len(parts) == 1 or there(folder / parts[0], parts[1:]))
    return {name: content(root / name) if there(root, pathlib.PurePath(name).parts) else None for name in names}


def within(path, folders):
    path = path.resolve()
    return any(folder == path or folder in path.parents for folder in folders)


def whole_files(tree):
    """The tracked files that are changed and still there, by name."""
    return [row[3:] for row in tree["status"] if row[:2] != "??" and isinstance(tree["contents"][row[3:]], str)]


def links_out(folder):
    """The links in `folder` that lead out of it. An archive keeps them as links."""
    here, found = folder.resolve(), []
    for at, folders, files in os.walk(folder):
        for name in folders + files:
            link = pathlib.Path(at) / name
            if link.is_symlink() and here not in link.resolve().parents:
                found.append(str(link.relative_to(folder)))
    return sorted(found)


def looking(path, scratch):
    """An environment in which git looks at every file of a worktree, also at one it was told to take as unchanged."""
    rows = [row for row in git(path, "ls-files", "-v", "-z").split("\0") if row]
    told = [row[2:] for row in rows if (row[0].islower() or row[0] == "S") and os.path.lexists(path / row[2:])]
    if not told:
        return None
    index = pathlib.Path(scratch) / "index"
    shutil.copyfile(git(path, "rev-parse", "--path-format=absolute", "--git-path", "index").strip(), index)
    env = {**os.environ, "GIT_INDEX_FILE": str(index)}
    for flag in ("--no-assume-unchanged", "--no-skip-worktree"):
        git(path, "update-index", flag, "-z", "--stdin", env=env, input="\0".join(told))
    return env


def uncommitted(tree, env=None):
    """The rows of `git status` in a worktree, or why there is no answer. No answer is not a clean worktree."""
    path = pathlib.Path(tree["worktree"])
    if not path.is_dir():
        return None, "its folder is not there"
    done = subprocess.run(["git", "-C", str(path), *STATUS], capture_output=True, text=True, errors="replace", env=env)
    if done.returncode:
        return None, f"git status: exit {done.returncode}: {done.stderr.strip()[-200:]}"
    head = subprocess.run(["git", "-C", str(path), "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
    if head != tree["HEAD"]:
        return None, "git answers there with another commit than the repository has for it"
    return [row for row in done.stdout.split("\0") if row], None


def create(args):
    repo = pathlib.Path(args.repo).resolve()
    git(repo, "rev-parse", "--git-dir")
    now = datetime.datetime.now(datetime.timezone.utc)
    trees = worktrees(repo)
    unknown = set(args.without) - {t["name"] for t in trees}
    if unknown:
        sys.exit(f"no such worktree: {', '.join(sorted(unknown))}")
    unread, scratch, sees = [], tempfile.TemporaryDirectory(prefix="scion-backup-"), {}
    for number, tree in enumerate(trees):  # Before anything is written.
        tree["status"], why = uncommitted(tree)
        if not why:
            at = pathlib.Path(scratch.name) / str(number)
            at.mkdir()
            sees[tree["name"]] = looking(pathlib.Path(tree["worktree"]), at)
            tree["status"], why = uncommitted(tree, sees[tree["name"]])
        if why and tree["name"] not in args.without:
            unread.append(f"  {tree['name']} ({tree['worktree']}): {why}")
        tree["not_saved"] = why if tree["name"] in args.without and why else None
    if unread:
        sys.exit("No backup was made. The uncommitted work of these worktrees cannot be read, so it would be missing:\n" + "\n".join(unread)
                 + "\nRepair them, or name each with --without if you know that nothing is lost.")

    wanted = [line.strip() for line in pathlib.Path(args.extra).expanduser().read_text().splitlines()] if args.extra else []
    wanted = [line for line in wanted if line and not line.startswith("#")]
    asked_for = [(HOME / line).resolve() for line in wanted if (HOME / line).exists()]

    os.umask(0o077)  # It is readable by its owner alone until it is sealed.
    complete = pathlib.Path(args.out).expanduser() / f"scion-backup-{now:%Y-%m-%dT%H%MZ}"
    out = complete.with_name(complete.name + ".partial")
    if complete.exists():
        sys.exit(f"{complete} exists")
    out.mkdir(parents=True)
    (out / "repo").mkdir()
    for tree in trees:
        git(repo, "update-ref", f"refs/backup/worktree/{tree['name']}", tree["HEAD"])
        # What a rebase or a merge in progress has set aside is a commit that no ref names.
        for state in ("rebase-merge/autostash", "rebase-apply/autostash", "MERGE_AUTOSTASH"):
            aside = pathlib.Path(tree["worktree"]) / git(tree["worktree"], "rev-parse", "--git-path", state).strip() if tree["status"] is not None else None
            if aside and aside.is_file() and aside.read_text().strip():
                git(repo, "update-ref", f"refs/backup/set-aside/{tree['name']}", aside.read_text().strip())
    # Only the newest stash has a ref of its own.
    for number, stash in enumerate(git(repo, "stash", "list", "--format=%H").split()):
        git(repo, "update-ref", f"refs/backup/stash/{number}", stash)
    # The refs first: a commit made while this runs is then missing from the list, not from the bundle.
    refs = git(repo, "for-each-ref", "--format=%(objectname) %(refname)")
    run("git", "-C", repo, "bundle", "create", "--quiet", out / "repo/scion-all.bundle", "--all")
    git(repo, "bundle", "verify", "--quiet", out / "repo/scion-all.bundle")
    (out / "repo/refs.txt").write_text(refs)
    common = pathlib.Path(git(repo, "rev-parse", "--path-format=absolute", "--git-common-dir").strip())
    pack(out / "repo/dot-git.tar", common.parent, [common.name])

    for tree in trees:
        path = pathlib.Path(tree["worktree"])
        if tree["status"] is not None:
            # Whole folders at once, and never what a build makes: thousands of files that nobody misses.
            ignored = git(path, "ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z").split("\0")
            # A repository inside the repository is a commit id here, and its own commits and files are nowhere.
            tree["nested_and_not_saved"] = [row.partition("\t")[2] for row in git(path, "ls-files", "--stage", "-z").split("\0") if row.startswith("160000 ")]
            tree["ignored_and_not_saved"] = sorted(n for n in ignored if n and not {"target", "node_modules", "__pycache__"} & set(pathlib.PurePath(n).parts)
                                                   and not within(path / n, asked_for))
        if not tree["status"]:
            continue
        at = out / "uncommitted" / tree["name"]
        at.mkdir(parents=True)
        diff = lambda *what: subprocess.run(["git", "-C", str(path), *PATCH, *what], capture_output=True, check=True, env=sees[tree["name"]]).stdout
        tree["contents"] = contents(path, [row[3:] for row in tree["status"]])
        (at / "changes.diff").write_bytes(diff("HEAD"))
        staged = diff("--cached")
        if staged and diff():  # A file that was staged and changed again has two versions, and the first is in no file.
            (at / "staged.diff").write_bytes(staged)
        untracked = [n for n in git(path, "ls-files", "--others", "--exclude-standard", "-z").split("\0") if n]
        pack(at / "untracked.tar", path, untracked)
        pack(at / "changed.tar", path, whole_files(tree))  # Not every change can be a patch that applies.
    (out / "repo/worktrees.json").write_text(json.dumps(trees, indent=1) + "\n")

    missing = []
    real = GATE_HOME.resolve()
    if not (GATE_HOME.is_dir() and pack(out / "gate/gate-home.tar", real, sorted(p.name for p in real.iterdir() if p.name not in LEFT_OUT))):
        missing.append(f"the gate's state, {GATE_HOME}")
    elif LEFT_OUT & {p.name for p in real.iterdir()}:
        missing.append(f"in the gate's state, a key or made again by `scripts/gate/setup.sh` and a build: {', '.join(sorted(LEFT_OUT & {p.name for p in real.iterdir()}))}")
    for number, line in enumerate(wanted, 1):
        name = "".join(c if c.isalnum() or c in "-." else "_" for c in line).strip("._") or "extra"
        if not pack(out / "extra" / f"{number:02}-{name}.tar", HOME, [line], follow=True):
            missing.append(f"~/{line}")
        elif links_out(HOME / line):
            missing.append(f"what the links in ~/{line} lead to: {', '.join(links_out(HOME / line))}")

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

    for name in GUIDES:
        if (repo / "docs" / name).is_file():
            shutil.copy2(repo / "docs" / name, out / name)
    shutil.copy2(__file__, out / "backup.py")

    moved = []
    for tree in trees:  # An edit after its worktree was read is in no file here, and nothing else would say so.
        if tree["status"] is not None:
            path = pathlib.Path(tree["worktree"])
            now_there, why = uncommitted(tree, sees[tree["name"]])
            if why or now_there != tree["status"] or contents(path, tree.get("contents", {})) != tree.get("contents", {}):
                moved.append(f"  {tree['name']} ({tree['worktree']}){': ' + why if why else ''}")
    if moved:
        sys.exit("No backup was made. These worktrees changed while it ran, so the last changes would be missing:\n" + "\n".join(moved)
                 + f"\nStop what works there and try again. {out} is incomplete: delete it.")

    unpushed = git(repo, "rev-list", "--count", "--branches", "--tags", "--not", "--remotes").strip()
    files = sorted(p for p in out.rglob("*") if p.is_file())
    manifest = {
        "schema": SCHEMA,
        "made_utc": now.strftime("%Y-%m-%dT%H:%M:%SZ"),
        "branch": git(repo, "rev-parse", "--abbrev-ref", "HEAD").strip(),
        "commit": git(repo, "rev-parse", "HEAD").strip(),
        "refs": len(refs.splitlines()),
        "branches": sum(" refs/heads/" in line for line in refs.splitlines()),
        "tags": sum(" refs/tags/" in line for line in refs.splitlines()),
        "worktrees": len(trees),
        "worktrees_with_uncommitted_work": [t["name"] for t in trees if t["status"]],
        "commits_on_no_remote": int(unpushed),
        "not_in_it": missing + [f"the uncommitted work of {t['name']}: {t['not_saved']}" for t in trees if t["not_saved"]]
        + [f"nested repositories of {t['name']}, with their own commits and changes: {', '.join(t['nested_and_not_saved'])}" for t in trees if t.get("nested_and_not_saved")]
        + [f"ignored files of {t['name']}: {', '.join(t['ignored_and_not_saved'])}" for t in trees if t.get("ignored_and_not_saved")],
        "sensitive": "May hold old credentials and private notes. Keep it encrypted. Deleting it revokes nothing.",
        "files": {str(p.relative_to(out)): {"bytes": p.stat().st_size, "sha256": sha256(p)} for p in files},
    }
    (out / "MANIFEST.json").write_text(json.dumps(manifest, indent=1) + "\n")
    out.rename(complete)
    size = sum(f["bytes"] for f in manifest["files"].values())
    print(f"created {complete}: {len(files)} files, {size / 2**30:.2f} GiB, {manifest['refs']} refs, {manifest['worktrees']} worktrees "
          f"({len(manifest['worktrees_with_uncommitted_work'])} with uncommitted work), {unpushed} commits on no remote")
    for what in manifest["not_in_it"]:
        names = what.split(", ")
        print(f"  not in it: {', '.join(names[:12])}" + (f" and {len(names) - 12} more, all named in MANIFEST.json" if len(names) > 12 else ""))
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
    print(f"{folder} is still there and is not encrypted: delete it once the image is safe in another place")
    return code


def unpack(archive, into):
    with tarfile.open(archive) as tar:
        # Its checksum was compared. A newer Python would refuse a link that leads out of the worktree.
        tar.extractall(into, **({"filter": "fully_trusted"} if hasattr(tarfile, "fully_trusted_filter") else {}))


def restore(folder, manifest, work, report, faults):
    """The repository from the bundle alone, and the uncommitted work on top of it, into `work`."""
    repo = work / "scion"
    refs = [line.split(" ", 1) for line in (folder / "repo/refs.txt").read_text().splitlines()]
    run("git", "init", "--quiet", f"--object-format={'sha256' if len(refs[0][0]) == 64 else 'sha1'}", repo)
    # The repository is new and nothing is checked out in it, so every ref goes to its own name.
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
        git(repo, "-c", "core.hooksPath=/dev/null", "worktree", "add", "--quiet", "--detach", at, tree["HEAD"])
        if (saved / "changes.diff").stat().st_size:
            done = subprocess.run(["git", "-C", str(at), "apply", "--binary", "--whitespace=nowarn", str(saved / "changes.diff")], capture_output=True, text=True)
            if done.returncode:  # A name that changed only its capitals, or a file near a gigabyte.
                report.setdefault("put_back_as_whole_files", []).append(f"{tree['name']}: the patch does not apply: {done.stderr.strip()[-200:]}")
                for name, held in tree["contents"].items():
                    old = at / name
                    if not isinstance(held, str) and (old.is_symlink() or old.is_file()):
                        old.unlink()
                        for folder_ in old.relative_to(at).parents:
                            if folder_ != pathlib.PurePath(".") and not any((at / folder_).iterdir()):
                                (at / folder_).rmdir()
                if (saved / "changed.tar").is_file():
                    unpack(saved / "changed.tar", at)
        if (saved / "untracked.tar").is_file():
            unpack(saved / "untracked.tar", at)
        # What was staged comes back unstaged, and git words a patch by its settings and by the size of the repository: the files are
        # compared, not the patches. A file that is changed here and was not there is as wrong as one that is missing.
        came = contents(at, tree["contents"])
        wrong = [name for name, held in tree["contents"].items() if came[name] != held]
        wrong += sorted({row[3:] for row in git(at, *STATUS).split("\0") if row} - set(tree["contents"]))
        if wrong:
            faults.append(f"{tree['name']}: {len(wrong)} of {len(tree['contents'])} files are not as they were: {', '.join(wrong[:12])}")
        else:
            put_back += 1
    report["uncommitted_work"] = f"{put_back} of {len(manifest['worktrees_with_uncommitted_work'])} worktrees put back"


def verify(args):
    folder = pathlib.Path(args.folder).resolve()
    try:
        manifest = json.loads((folder / "MANIFEST.json").read_text())
    except (OSError, ValueError) as why:
        sys.exit(f"{folder / 'MANIFEST.json'} cannot be read, and nothing can be compared without it: {why}")
    if manifest["schema"] != SCHEMA:
        sys.exit(f"{folder} was made by another version of this script. Use the one that lies in it: {folder / 'backup.py'}")
    faults, report = [], {"made_utc": manifest["made_utc"], "commit": manifest["commit"]}

    there = {str(p.relative_to(folder)) for p in folder.rglob("*") if p.is_file()} - {"MANIFEST.json"}
    # What macOS leaves on a volume, in a folder somebody opened, and beside every file on a disk of another system.
    there = {n for n in there if not n.startswith(".") and not pathlib.PurePath(n).name.startswith((".DS_Store", "._"))}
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
        except Exception as error:
            faults.append(f"unreadable: {name}: {error}")
    report["archives"] = f"{len(tars)} read to the end"
    report["not_in_the_backup"] = manifest["not_in_it"]

    work = pathlib.Path(args.into).expanduser() if args.into else pathlib.Path(tempfile.mkdtemp(prefix="scion-restore-"))
    work.mkdir(parents=True, exist_ok=True)
    if (work / "scion").exists():
        sys.exit(f"{work / 'scion'} exists")
    try:
        restore(folder, manifest, work, report, faults)
    except Exception as why:  # Whatever stops it is one more fault: the list that names the damaged file is printed all the same.
        faults.append(f"the restoration stopped: {type(why).__name__}: {' '.join(str(why).split())[-600:]}")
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
    one.add_argument("--without", action="append", default=[], metavar="WORKTREE", help="a worktree that cannot be read and has nothing to save")
    two = commands.add_parser("seal")
    two.add_argument("folder")
    two.add_argument("--passphrase-file")
    two.add_argument("--report")
    three = commands.add_parser("verify")
    three.add_argument("folder")
    three.add_argument("--into")
    three.add_argument("--report")
    args = parser.parse_args()
    try:
        return {"create": create, "seal": seal, "verify": verify}[args.command](args)
    except (Failed, OSError) as why:
        sys.exit(f"{args.command} stopped: {why}")


if __name__ == "__main__":
    sys.exit(main())
