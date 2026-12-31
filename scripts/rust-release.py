#!/usr/bin/env python3
"""Makes and checks the list of what a release of Rust is made of.

    scripts/rust-release.py                 compares the list with static.rust-lang.org (1 MB for each release)
    scripts/rust-release.py --make 1.98.1   writes the lines of these releases, and no others

The list is crates/scion-cli/bundled/rust/releases.sha256. rustup keeps the manifest of the release that it installed, with the
SHA-256 of every archive, and rewrites it as it does so: the file itself is another one on every computer, and the values in it
are not. toolchain.rs compares those.
"""
import argparse, hashlib, pathlib, re, sys, urllib.request

LIST = pathlib.Path(__file__).resolve().parent.parent / "crates/scion-cli/bundled/rust/releases.sha256"
HOSTS = ["aarch64-apple-darwin", "x86_64-apple-darwin", "aarch64-unknown-linux-gnu", "x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc"]
PHONES = ["aarch64-apple-ios", "aarch64-apple-ios-sim", "aarch64-apple-ios-macabi", "aarch64-linux-android", "armv7-linux-androideabi", "x86_64-linux-android", "wasm32-unknown-unknown"]
HEAD = """# What a release of Rust is made of, for the hosts and the phones that Scion builds with: `<version> <component> <target> <sha256>`.
# The SHA-256 is of the .tar.xz, as the release's manifest on static.rust-lang.org has it. scripts/rust-release.py makes and checks it.
"""


def released(version):
    """The lines of `version`, from the manifest of the release."""
    url = f"https://static.rust-lang.org/dist/channel-rust-{version}.toml"
    text = urllib.request.urlopen(url, timeout=60).read()
    published = urllib.request.urlopen(url + ".sha256", timeout=60).read().decode().split()[0]
    assert hashlib.sha256(text).hexdigest() == published, f"{url} is not what its .sha256 says"
    found, at = {}, None
    for line in text.decode().splitlines():
        if line.startswith("["):
            table = re.fullmatch(r'\[pkg\.("?)([\w-]+)\1\.target\.("?)([\w-]+)\3\]', line)
            at = table and (table[2], table[4])
        elif at and (value := re.fullmatch(r'xz_hash = "([0-9a-f]{64})"', line)):
            found[at] = value[1]
    wanted = [(part, target) for part in ("cargo", "rustc") for target in HOSTS] + [("rust-std", target) for target in HOSTS + PHONES]
    return [f"{version} {part} {target} {found[part, target]}" for part, target in sorted(wanted)]


def check():
    listed = [line for line in LIST.read_text().splitlines() if not line.startswith("#")]
    versions = sorted({line.split()[0] for line in listed})
    good = bool(versions) and listed == [line for version in versions for line in released(version)]
    print(f"{len(listed)} archives of Rust {', '.join(versions)}: " + ("as rust-lang.org publishes them" if good else "NOT what rust-lang.org publishes"))
    return 0 if good else 1


if __name__ == "__main__":
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--make", nargs="+", metavar="VERSION", help="write the list for these versions")
    versions = options.parse_args().make
    if versions:
        LIST.write_text(HEAD + "".join(line + "\n" for version in sorted(versions) for line in released(version)))
    sys.exit(check())
