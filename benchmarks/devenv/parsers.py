"""Pure parsers for the dev-environment benchmark. No I/O, so every one is unit-tested."""

from __future__ import annotations

import json
import re
import struct

BUILD_TOOLS = frozenset(
    ["cargo", "rustc", "rustdoc", "clippy-driver", "xcodebuild", "clang", "ld", "gradle", "javac", "swift-frontend"]
)


class ParseError(ValueError):
    """Input that is not what the parser was told it is."""


def parse_cargo_messages(text):
    """Counts fresh and rebuilt units in `cargo build --message-format=json` output.

    One `compiler-artifact` message is one unit (a library, a build script, a binary). Lines that are
    not JSON are ignored: cargo lets build tools print to stdout.
    """
    fresh, rebuilt, errors, success = 0, [], 0, None
    executables, files = [], []
    for line in text.splitlines():
        if not line.startswith("{"):
            continue
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        reason = msg.get("reason")
        if reason == "compiler-artifact":
            target = msg.get("target") or {}
            name = "%s (%s)" % (target.get("name", "?"), "+".join(target.get("kind") or ["?"]))
            if msg.get("fresh"):
                fresh += 1
            else:
                rebuilt.append(name)
            files.extend(msg.get("filenames") or [])
            if msg.get("executable"):
                executables.append(msg["executable"])
        elif reason == "compiler-message":
            errors += (msg.get("message") or {}).get("level") == "error"
        elif reason == "build-finished":
            success = bool(msg.get("success"))
    return {
        "fresh_units": fresh,
        "rebuilt_units": len(rebuilt),
        "rebuilt": rebuilt,
        "errors": errors,
        "success": success,
        "executables": executables,
        "files": files,
    }


def parse_cargo_version(text):
    """Flavour and version from `cargo -Vv`."""
    first = text.strip().splitlines()[0] if text.strip() else ""
    fork = re.search(r"\((huacnlee/cargo [^,)]+)", first)
    release = re.search(r"^release: (\S+)", text, re.M)
    if not first.startswith("cargo "):
        raise ParseError("not `cargo -Vv` output: %r" % first)
    return {
        "flavour": "huacnlee-fork" if fork else "upstream",
        "fork": fork.group(1) if fork else None,
        "release": release.group(1) if release else first.split()[1],
        "line": first,
    }


def parse_ps(text):
    """Rows of `ps -axo pid=,ppid=,pgid=,rss=,comm=` as (pid, ppid, pgid, rss_bytes, name)."""
    rows = []
    for line in text.splitlines():
        parts = line.split(None, 4)
        if len(parts) == 5 and all(p.isdigit() for p in parts[:4]):
            pid, ppid, pgid, rss = (int(p) for p in parts[:4])
            rows.append((pid, ppid, pgid, rss * 1024, parts[4].strip().rsplit("/", 1)[-1]))
    return rows


def process_tree(rows, root):
    """Pids that descend from `root` or share its process group (reparented orphans)."""
    children = {}
    for pid, ppid, _, _, _ in rows:
        children.setdefault(ppid, []).append(pid)
    tree, stack = set(), [root]
    while stack:
        pid = stack.pop()
        if pid not in tree:
            tree.add(pid)
            stack.extend(children.get(pid, []))
    tree.update(pid for pid, _, pgid, _, _ in rows if pgid == root)
    return tree


def foreign_builds(rows, tree):
    """Build tools running outside `tree`, as sorted names."""
    return sorted(name for pid, _, _, _, name in rows if name in BUILD_TOOLS and pid not in tree)


def parse_dev_timing(line):
    """The compile / transfer segments of a `scion dev` timing line, in ms, or None."""
    if "Hot reloaded in" not in line:
        return None
    out = {}
    for key in ("in", "compile", "transfer", "apply"):
        m = re.search(r"\b%s ([0-9.]+)(ms|s)\b" % key, line)
        if m:
            out["total" if key == "in" else key] = float(m.group(1)) * (1000 if m.group(2) == "s" else 1)
    return out or None


def parse_hot_message(payload):
    """Decodes a `scion dev` binary message: (kind, build_id, wasm bytes or None)."""
    if len(payload) < 14 or payload[:4] != b"SCHT" or payload[4] != 1:
        raise ParseError("not a scion hot-reload v1 message")
    kind = payload[5]
    build_id = struct.unpack_from("<Q", payload, 6)[0]
    if kind not in (1, 2):
        return kind, build_id, None
    if len(payload) < 18:
        raise ParseError("truncated module length")
    size = struct.unpack_from("<I", payload, 14)[0]
    wasm = payload[18 : 18 + size]
    if len(wasm) != size:
        raise ParseError("truncated module")
    return kind, build_id, wasm


def _need(data, end):
    if end > len(data):
        raise ParseError("truncated: need %d bytes, have %d" % (end, len(data)))


def _cstr(raw):
    return raw.split(b"\0", 1)[0].decode("utf-8", "replace")


def _macho(data):
    _need(data, 32)
    ncmds = struct.unpack_from("<I", data, 16)[0]
    out, off = {}, 32
    for _ in range(ncmds):
        _need(data, off + 8)
        cmd, size = struct.unpack_from("<II", data, off)
        if size < 8:
            raise ParseError("bad load command size")
        _need(data, off + size)
        if cmd == 0x19:  # LC_SEGMENT_64
            segment = _cstr(data[off + 8 : off + 24])
            filesize = struct.unpack_from("<Q", data, off + 48)[0]
            nsects = struct.unpack_from("<I", data, off + 64)[0]
            if nsects == 0 and filesize:
                out[segment] = filesize
            for i in range(nsects):
                s = off + 72 + i * 80
                _need(data, s + 80)
                flags = struct.unpack_from("<I", data, s + 64)[0] & 0xFF
                if flags in (0x1, 0xC, 0x12):  # zero-fill: no bytes in the file
                    continue
                key = "%s,%s" % (segment, _cstr(data[s : s + 16]))
                out[key] = out.get(key, 0) + struct.unpack_from("<Q", data, s + 40)[0]
        off += size
    return out


def _elf(data):
    _need(data, 64)
    if data[4] != 2 or data[5] != 1:
        raise ParseError("only little-endian ELF64 is supported")
    shoff = struct.unpack_from("<Q", data, 40)[0]
    entsize, count, strndx = struct.unpack_from("<HHH", data, 58)
    _need(data, shoff + entsize * count)
    heads = [struct.unpack_from("<IIQQQQ", data, shoff + i * entsize) for i in range(count)]
    if strndx >= count:
        raise ParseError("bad section name table index")
    names = data[heads[strndx][4] : heads[strndx][4] + heads[strndx][5]]
    out = {}
    for name, kind, _, _, _, size in heads:
        if kind not in (0, 8) and size:  # SHT_NULL, SHT_NOBITS
            key = _cstr(names[name:]) or "(unnamed)"
            out[key] = out.get(key, 0) + size
    return out


def _leb(data, off):
    value = shift = 0
    while True:
        _need(data, off + 1)
        byte = data[off]
        off += 1
        value |= (byte & 0x7F) << shift
        if not byte & 0x80:
            return value, off
        shift += 7
        if shift > 63:
            raise ParseError("bad LEB128")


WASM_SECTIONS = (
    "custom type import function table memory global export start element code data datacount tag"
).split()


def _wasm(data):
    off, out = 8, {}
    while off < len(data):
        sid = data[off]
        size, body = _leb(data, off + 1)
        _need(data, body + size)
        name = WASM_SECTIONS[sid] if sid < len(WASM_SECTIONS) else "section-%d" % sid
        if sid == 0:
            length, start = _leb(data, body)
            name = "custom:" + data[start : start + length].decode("utf-8", "replace")
        out[name] = out.get(name, 0) + size
        off = body + size
    return out


def binary_sections(data):
    """(format, {section: file bytes}) whose values sum exactly to `len(data)`.

    Whatever no section accounts for (headers, load commands, alignment padding) is reported as
    `(headers+padding)` instead of being dropped. Sections with no bytes in the file are left out.
    """
    if data[:4] == b"\xcf\xfa\xed\xfe":
        kind, sections = "mach-o64", _macho(data)
    elif data[:4] == b"\x7fELF":
        kind, sections = "elf64", _elf(data)
    elif data[:8] == b"\0asm\x01\0\0\0":
        kind, sections = "wasm", _wasm(data)
    else:
        raise ParseError("not a 64-bit Mach-O, ELF or wasm module")
    rest = len(data) - sum(sections.values())
    if rest < 0:
        raise ParseError("sections claim more bytes than the file has")
    sections["(headers+padding)"] = rest
    return kind, sections
