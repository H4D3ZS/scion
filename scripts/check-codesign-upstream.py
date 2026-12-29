#!/usr/bin/env python3
"""Keeps crates/scion-codesign honest about apple-codesign, the crate it was copied from.

    check-codesign-upstream.py              every file is listed, and `identical` files are untouched
    check-codesign-upstream.py --online     also: upstream has no release or commit nobody has read
    check-codesign-upstream.py --write DIR  rewrite UPSTREAM.tsv from an unpacked apple-codesign archive

No advisory tool can warn about this crate: an advisory names `apple-codesign`, and the lock file
does not. The online check stands in for that.
"""

import argparse
import hashlib
import subprocess
import json
import pathlib
import sys
import tomllib
import urllib.request

CRATE = pathlib.Path(__file__).resolve().parent.parent / "crates/scion-codesign"
TABLE = "UPSTREAM.tsv"
HEADER = "status\tpath\tupstream_sha256"
IGNORED = {".cargo-ok", ".DS_Store"}


def digests(root):
    """Every file under `root` with its SHA-256, except what git ignores there (a lockfile a test crate wrote)."""
    files = [path for path in sorted(root.rglob("*")) if path.is_file() and path.name not in IGNORED and "target" not in path.relative_to(root).parts]
    ignored = set()
    if files:
        done = subprocess.run(["git", "check-ignore", "--stdin"], cwd=root, input="\n".join(str(f) for f in files), capture_output=True, text=True)
        ignored = {line for line in done.stdout.splitlines() if line}
    return {path.relative_to(root).as_posix(): hashlib.sha256(path.read_bytes()).hexdigest() for path in files if str(path) not in ignored}


def table(upstream, ours):
    """The rows of UPSTREAM.tsv: how each file here relates to the published crate."""
    rows = []
    for path, digest in sorted(ours.items()):
        if path == TABLE:
            continue
        theirs = upstream.get(path)
        status = "added" if theirs is None else "identical" if theirs == digest else "modified"
        rows.append((status, path, theirs or "-"))
    return rows


def problems(rows, ours):
    """Where the files and the table disagree, one line each."""
    listed = {path: (status, digest) for status, path, digest in rows}
    found = [f"{path} is not in {TABLE}" for path in sorted(set(ours) - set(listed) - {TABLE})]
    found += [f"{path} is in {TABLE} but gone" for path in sorted(set(listed) - set(ours))]
    for path in sorted(set(listed) & set(ours)):
        status, digest = listed[path]
        if status == "identical" and ours[path] != digest:
            found.append(f"{path} was changed but is listed as identical to upstream")
        elif status == "modified" and ours[path] == digest:
            found.append(f"{path} is identical to upstream but is listed as modified")
    return found


def news(source, releases, commits):
    """What upstream did after the last review, one line each. `commits` is newest first."""
    found = []
    live = [release["vers"] for release in releases if not release["yanked"]]
    if live and live[-1] != source["version"]:
        found.append(f"{source['crate']} {live[-1]} is out; try to go back to it (see the README)")
    pinned = [release for release in releases if release["vers"] == source["version"]]
    if not pinned or pinned[0]["cksum"] != source["sha256"]:
        found.append(f"{source['crate']} {source['version']} on crates.io is not the archive that was copied")
    elif pinned[0]["yanked"]:
        found.append(f"{source['crate']} {source['version']} was yanked; find out why")
    for commit in commits:
        if commit["sha"] == source["reviewed"]:
            break
        found.append(f"not read yet: {commit['sha'][:10]} {commit['commit']['message'].splitlines()[0]}")
    return found


def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "scion-check"})
    with urllib.request.urlopen(request, timeout=30) as response:
        return response.read().decode()


def online(source):
    name = source["crate"]
    index = fetch(f"https://index.crates.io/{name[:2]}/{name[2:4]}/{name}")
    releases = [json.loads(line) for line in index.splitlines()]
    path = f"repos/{source['repository']}/commits?path={name}&per_page=100"
    return news(source, releases, json.loads(fetch(f"https://api.github.com/{path}")))


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--online", action="store_true")
    parser.add_argument("--write", metavar="DIR", type=pathlib.Path)
    args = parser.parse_args()

    source = tomllib.loads((CRATE / "UPSTREAM.toml").read_text())
    ours = digests(CRATE)
    if args.write:
        rows = table(digests(args.write), ours)
        (CRATE / TABLE).write_text("\n".join([HEADER, *("\t".join(row) for row in rows)]) + "\n")
        return 0

    rows = [line.split("\t") for line in (CRATE / TABLE).read_text().splitlines()[1:]]
    found = problems(rows, ours)
    if args.online:
        found += online(source)
    print("\n".join(found) or f"scion-codesign matches its record of {source['crate']} {source['version']}")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
