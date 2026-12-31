#!/usr/bin/env python3
"""Makes and checks the list of the Android SDK packages that Scion builds with.

    scripts/android-sdk-packages.py           compares the installed packages with the list and with Google's archives
    scripts/android-sdk-packages.py --make    prints the lines for the packages and archives named below (loads about 80 MB)

The list is crates/scion-cli/bundled/android-sdk/packages.sha256. A digest there is of the unpacked package, so it holds
whoever installed it. The comparison reads only the index of each archive, by range over https: the name, the size and the
CRC-32 of every file. Google publishes a SHA-1 of a whole archive and nothing for a file. For the systems that this computer
is not, --make loads the files that differ from the ones installed here, and no others.
"""
import argparse, concurrent.futures, hashlib, os, pathlib, struct, sys, urllib.request, zlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
LIST = ROOT / "crates/scion-cli/bundled/android-sdk/packages.sha256"
SDK = pathlib.Path(os.environ.get("ANDROID_HOME", pathlib.Path.home() / "Library/Android/sdk"))
# Of the NDK a build uses the compilers with their C library, and nothing beside them.
NDK_PART = "toolchains/llvm/prebuilt/darwin-x86_64"
HERE = "macos" if sys.platform == "darwin" else "linux"
BASE = "https://dl.google.com/android/repository/"
# Package, system and archive. The names are in https://dl.google.com/android/repository/repository2-3.xml.
ARCHIVES = [
    ("build-tools;37.0.0", "linux", "build-tools_r37_linux.zip"),
    ("build-tools;37.0.0", "macos", "build-tools_r37_macosx.zip"),
    ("build-tools;37.0.0", "windows", "build-tools_r37_windows.zip"),
    ("platforms;android-36", "any", "platform-36_r02.zip"),
    ("platforms;android-37.0", "any", "platform-37.0_r02.zip"),
    ("ndk;30.0.16248370;" + NDK_PART.replace("/", ";"), "macos", "android-ndk-r30-darwin.zip"),
]


def ranged(url, start, end):
    request = urllib.request.Request(url, headers={"Range": f"bytes={start}-{end}"})
    with urllib.request.urlopen(request, timeout=60) as answer:
        assert answer.status == 206, f"{url}: the server sends no ranges"
        return answer.read()


def index(archive, part=""):
    """The files of an archive on the server, below `part`: name -> (CRC-32, size, method, offset of its header, packed size)."""
    url = BASE + archive
    with urllib.request.urlopen(urllib.request.Request(url, method="HEAD"), timeout=60) as answer:
        size = int(answer.headers["Content-Length"])
    tail = ranged(url, max(0, size - 65557), size - 1)
    length, start = struct.unpack("<II", tail[tail.rfind(b"PK\5\6") + 12:][:8])
    directory, at, files = ranged(url, start, start + length - 1), 0, {}
    while at < len(directory):
        method = struct.unpack("<H", directory[at + 10:at + 12])[0]
        crc, packed, full, name, extra, comment = struct.unpack("<IIIHHH", directory[at + 16:at + 34])
        offset = struct.unpack("<I", directory[at + 42:at + 46])[0]
        files[directory[at + 46:at + 46 + name].decode()] = (crc, full, method, offset, packed)
        at += 46 + name + extra + comment
    # sdkmanager unpacks what is below the one directory that an archive has.
    files = {name.split("/", 1)[1]: about for name, about in files.items() if not name.endswith("/")}
    return {name.removeprefix(part): about for name, about in files.items() if name.startswith(part)}


def part_of(package):
    return NDK_PART + "/" if package.startswith("ndk;") else ""


def member(archive, about):
    crc, full, method, offset, packed = about
    name, extra = struct.unpack("<HH", ranged(BASE + archive, offset, offset + 29)[26:30])
    data = ranged(BASE + archive, offset + 30 + name + extra, offset + 29 + name + extra + packed) if packed else b""
    data = zlib.decompress(data, -15) if method == 8 else data
    assert zlib.crc32(data) == crc and len(data) == full, f"{archive}: a file did not arrive whole"
    return hashlib.sha256(data).hexdigest()


def installed(package):
    """The files of an installed package: name -> (CRC-32, size, SHA-256), or None."""
    top = SDK.joinpath(*package.split(";"))
    if not top.is_dir():
        return None
    files = {}
    for path in top.rglob("*"):
        if path.is_symlink():
            # In an archive a link is a file with the name of what it points to.
            to = os.readlink(path)
            files[path.relative_to(top).as_posix()] = (zlib.crc32(to.encode()), len(to.encode()), "-> " + to)
        elif path.is_file():
            data = path.read_bytes()
            files[path.relative_to(top).as_posix()] = (zlib.crc32(data), len(data), hashlib.sha256(data).hexdigest())
    files.pop("package.xml", None)  # sdkmanager adds it.
    return files


def digest(files):
    """As android_sdk.rs and scripts/android-sdk-held.sh take it."""
    return hashlib.sha256("".join(sorted(f"{name} {sha256}\n" for name, sha256 in files.items())).encode()).hexdigest()


def check():
    listed = {tuple(line.split(" ")[:2]): line.split(" ")[2:] for line in LIST.read_text().splitlines() if not line.startswith("#")}
    faults = 0 if listed.keys() == {(package, system) for package, system, _ in ARCHIVES} else 1
    if faults:
        print("the list and the archives named in this script are not of the same packages")
    for package, system, archive in ARCHIVES:
        if system not in ("any", HERE):
            print(f"{package} {system}: not executed, this is {HERE}")
            continue
        files = installed(package)
        if files is None:
            print(f"{package}: not executed, it is not installed in {SDK}")
            continue
        served = {name: about[:2] for name, about in index(archive, part_of(package)).items()}
        differ = [name for name in served.keys() | files.keys() if served.get(name) != files.get(name, (None,))[:2]]
        mine = [str(len(files)), digest({name: about[2] for name, about in files.items()})]
        good = not differ and listed.get((package, system)) == mine
        faults += not good
        print(f"{package}: {len(files)} files, " + ("as the list has them and as Google serves them" if good else f"NOT the same: {differ[:3]} differ from {archive}, digest {mine[1]}"))
    return 1 if faults else 0


def make():
    for package, system, archive in ARCHIVES:
        here, served = installed(package) or {}, index(archive, part_of(package))
        files = {name: here[name][2] for name, about in served.items() if name in here and here[name][:2] == about[:2]}
        with concurrent.futures.ThreadPoolExecutor(4) as pool:
            rest = [name for name in served if name not in files]
            files |= dict(zip(rest, pool.map(lambda name: member(archive, served[name]), rest)))
        print(package, system, len(files), digest(files))
    return 0


if __name__ == "__main__":
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--make", action="store_true", help="print the lines of the list")
    sys.exit(make() if options.parse_args().make else check())
