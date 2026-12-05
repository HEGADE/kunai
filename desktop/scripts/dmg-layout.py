#!/usr/bin/env python3
"""Writes the Finder layout of the installer disk image, without Finder.

The window a disk image opens in (its size, the hidden toolbar and sidebar,
where each icon sits, how big the icons are, the background picture) is not
stored in the image's metadata: it is the volume's own .DS_Store, the file
Finder keeps in every folder. The usual way to make one is to drive Finder
over AppleScript on a mounted image, which needs an Automation grant and a
logged-in desktop. This writes the file directly instead, so the build works
from any shell, including over SSH.

Two binary formats are involved and both are written here in full, using only
the standard library (the Mac's own python3 is enough, nothing installed):

  * The .DS_Store: a 4-byte prefix, then a buddy-allocated block file whose
    "DSDB" entry is a B-tree of records, each (file name, 4-char property,
    type, value). A handful of records fit in one leaf, so the tree written
    here is always a single node.
  * An alias record (version 2) pointing at the background picture, which is
    how Finder's icon-view settings refer to it. It names the volume by name
    and creation date and the file by catalog id and path, so it is built from
    the MOUNTED image and stays valid after the image is compressed.

Usage, from desktop/:
  scripts/dmg-layout.py write <mountpoint> [layout.json] [volume name]
  scripts/dmg-layout.py dump <path/to/.DS_Store>
"""
import json
import os
import plistlib
import struct
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
DEFAULT_LAYOUT = os.path.join(os.path.dirname(HERE), "assets", "dmg", "layout.json")

# Seconds from the classic Mac epoch (1904-01-01 UTC) to the Unix one.
MAC_EPOCH = 2082844800
PAGE = 4096


# ---------------------------------------------------------------- alias record

def _tag(tag, data, pad=True):
    out = struct.pack(">hh", tag, len(data)) + data
    if pad and len(data) & 1:
        out += b"\0"
    return out


def alias_for(path, mount, volname):
    """An alias record for `path`, a file on the volume mounted at `mount`."""
    st = os.stat(path, follow_symlinks=False)
    parent = os.path.dirname(path)
    pst = os.stat(parent)
    vst = os.stat(mount)
    # The volume's creation date is its root folder's birth time.
    voldate = vst.st_birthtime + MAC_EPOCH
    crdate = st.st_birthtime + MAC_EPOCH
    filename = os.path.basename(path).encode()
    vol = volname.encode()

    rel = os.path.relpath(path, mount)
    # The catalog ids of every folder between the volume root and the file,
    # innermost first, and the Carbon-style path written the way Finder does.
    cnid_path, parts = [], []
    head, tail = os.path.split(rel)
    while head or tail:
        if head:
            cnid_path.append(os.stat(os.path.join(mount, head)).st_ino)
        parts.insert(0, tail.replace(":", "/").encode())
        head, tail = os.path.split(head)
    carbon = vol + b":" + b":\0".join(parts)

    body = struct.pack(
        ">h28pI2shI64pII4s4shhI2s10s",
        0,                          # kind: a file
        vol.replace(b":", b"/"),
        int(voldate),
        b"H+",                      # file system: HFS+
        0,                          # disk type: fixed
        pst.st_ino,                 # parent folder's catalog id
        filename.replace(b":", b"/"),
        st.st_ino,                  # the file's catalog id
        int(crdate),
        b"\0" * 4, b"\0" * 4,       # creator and type codes
        -1, -1,                     # levels from / to: unknown
        0,                          # volume attributes
        b"\0\0",                    # file system id
        b"\0" * 10,
    )
    body += _tag(0, os.path.basename(parent).encode())
    body += struct.pack(">hhQhhQ", 16, 8, int(voldate * 65536),
                        17, 8, int(crdate * 65536))
    body += _tag(1, struct.pack(">%dI" % len(cnid_path), *cnid_path))
    body += _tag(2, carbon)
    for tag, text in ((14, os.path.basename(path)), (15, volname)):
        u = text.replace(":", "/").encode("utf-16-be")
        body += struct.pack(">hhh", tag, len(u) + 2, len(u) // 2) + u
    body += _tag(18, ("/" + rel).encode())
    # Where the volume will be mounted when somebody opens the image, not the
    # private path it is mounted at while being built: only a hint, since the
    # volume is found by name and date, but the hint should be the true one.
    body += _tag(19, ("/Volumes/" + volname).encode())
    body += struct.pack(">hh", -1, 0)
    head = struct.pack(">4shh", b"\0" * 4, 8 + len(body), 2)
    return head + body


# ------------------------------------------------------------------ .DS_Store

def _record(name, code, kind, value):
    u = name.encode("utf-16-be")
    out = struct.pack(">I", len(u) // 2) + u + code.encode() + kind.encode()
    if kind == "long":
        out += struct.pack(">I", value)
    elif kind == "type":
        out += value.encode()
    elif kind == "blob":
        out += struct.pack(">I", len(value)) + value
    else:
        raise ValueError("unsupported record type " + kind)
    return out


class Buddy:
    """The block allocator: power-of-two blocks carved from a 2 GiB space,
    each block's address stored as offset | log2(size)."""

    def __init__(self):
        self.free = [[] for _ in range(32)]
        self.free[31] = [0]

    def alloc(self, size):
        width = max(5, (size - 1).bit_length())
        w = width
        while not self.free[w]:
            w += 1
        while w > width:
            offset = self.free[w].pop(0)
            w -= 1
            self.free[w] = sorted(self.free[w] + [offset, offset + (1 << w)])
        return self.free[width].pop(0), width


def build_ds_store(records):
    """`records`: (file name, code, type, value) tuples, in any order."""
    # Finder looks records up by binary search, so the order is part of the
    # format: file name case-insensitively, then the property code.
    records = sorted(records, key=lambda r: (r[0].lower(), r[1]))
    node = struct.pack(">II", 0, len(records))
    node += b"".join(_record(*r) for r in records)
    if len(node) > PAGE:
        raise ValueError("layout records do not fit in one %d-byte node" % PAGE)

    heap = Buddy()
    heap.alloc(32)                      # the header, at offset 0
    info_at, info_w = heap.alloc(2048)  # block 0: the allocator's own table
    dsdb_at, dsdb_w = heap.alloc(20)    # block 1: the tree's header
    node_at, node_w = heap.alloc(PAGE)  # block 2: the one leaf

    dsdb = struct.pack(">IIIII", 2, 0, len(records), 1, PAGE)

    addrs = [info_at | info_w, dsdb_at | dsdb_w, node_at | node_w]
    info = struct.pack(">II", len(addrs), 0)
    info += struct.pack(">%dI" % len(addrs), *addrs)
    info += b"\0" * 4 * (256 - len(addrs))
    info += struct.pack(">I", 1) + struct.pack(">B", 4) + b"DSDB" + struct.pack(">I", 1)
    for lst in heap.free:
        info += struct.pack(">I", len(lst)) + struct.pack(">%dI" % len(lst), *lst)
    if len(info) > (1 << info_w):
        raise ValueError("allocator table overflows its block")

    end = max(at + (1 << w) for at, w in ((info_at, info_w), (dsdb_at, dsdb_w),
                                          (node_at, node_w)))
    buf = bytearray(4 + end)
    # Every offset in the file is relative to byte 4.
    struct.pack_into(">I4sIII16s", buf, 0, 1, b"Bud1", info_at, 1 << info_w, info_at,
                     bytes.fromhex("0000100c000000870000200b00000000"))
    for at, data in ((info_at, info), (dsdb_at, dsdb), (node_at, node)):
        buf[4 + at:4 + at + len(data)] = data
    return bytes(buf)


def layout_records(layout, mount):
    win = layout["window"]
    height = win["height"] + layout["titlebar"]
    bwsp = {
        "WindowBounds": "{{%d, %d}, {%d, %d}}" % (win["x"], win["y"], win["width"], height),
        "ShowToolbar": False,
        "ShowSidebar": False,
        "ShowStatusBar": False,
        "ShowPathbar": False,
        "ShowTabView": False,
        "ContainerShowSidebar": False,
        "PreviewPaneVisibility": False,
        "SidebarWidth": 180,
    }
    icvp = {
        "viewOptionsVersion": 1,
        "arrangeBy": "none",
        "iconSize": float(layout["icon_size"]),
        "textSize": float(layout["text_size"]),
        "labelOnBottom": True,
        "showIconPreview": True,
        "showItemInfo": False,
        "gridSpacing": 100.0,
        "gridOffsetX": 0.0,
        "gridOffsetY": 0.0,
        "scrollPositionX": 0.0,
        "scrollPositionY": 0.0,
        # Shown only if the picture cannot be found: the same cream.
        "backgroundType": 1,
        "backgroundColorRed": 250 / 255,
        "backgroundColorGreen": 248 / 255,
        "backgroundColorBlue": 245 / 255,
    }
    bg = os.path.join(mount, layout["background"])
    if os.path.exists(bg):
        icvp["backgroundType"] = 2
        icvp["backgroundImageAlias"] = alias_for(bg, mount, layout["volume"])

    recs = [
        (".", "vSrn", "long", 1),
        (".", "bwsp", "blob", plistlib.dumps(bwsp, fmt=plistlib.FMT_BINARY)),
        (".", "icvp", "blob", plistlib.dumps(icvp, fmt=plistlib.FMT_BINARY)),
        (".", "icvl", "type", "icnv"),
        (".", "vstl", "type", "icnv"),
    ]
    for name, (x, y) in layout["icons"].items():
        recs.append((name, "Iloc", "blob",
                     struct.pack(">IIII", x, y, 0xFFFFFFFF, 0xFFFF0000)))
    return recs


# ----------------------------------------------------------------------- dump

def parse_ds_store(data):
    """Every record in a .DS_Store, as (name, code, type, value). Walks the
    whole tree, so it reads Finder's own files as well as ours."""
    def rd(off, fmt):
        return struct.unpack_from(fmt, data, 4 + off)

    magic, bud, info_at, _, info_at2 = rd(-4, ">I4sIII")
    if magic != 1 or bud != b"Bud1" or info_at != info_at2:
        raise ValueError("not a .DS_Store")
    count, _ = rd(info_at, ">II")
    addrs = rd(info_at + 8, ">%dI" % count)
    pos = info_at + 8 + 4 * ((count + 255) & ~255)
    (ntoc,) = rd(pos, ">I")
    pos += 4
    toc = {}
    for _ in range(ntoc):
        (n,) = rd(pos, ">B")
        name = data[4 + pos + 1:4 + pos + 1 + n].decode()
        (toc[name],) = rd(pos + 1 + n, ">I")
        pos += 5 + n

    def block(i):
        return addrs[i] & ~0x1F

    root, levels, nrec, nnodes, page = rd(block(toc["DSDB"]), ">IIIII")
    out = []

    def walk(b):
        off = block(b)
        nxt, cnt = rd(off, ">II")
        off += 8
        for _ in range(cnt):
            if nxt:
                (child,) = rd(off, ">I")
                off += 4
                walk(child)
            (n,) = rd(off, ">I")
            name = data[4 + off + 4:4 + off + 4 + 2 * n].decode("utf-16-be")
            off += 4 + 2 * n
            code, kind = rd(off, ">4s4s")
            off += 8
            kind = kind.decode()
            if kind in ("long", "shor"):
                (val,) = rd(off, ">I")
                off += 4
            elif kind == "bool":
                (val,) = rd(off, ">?")
                off += 1
            elif kind == "type":
                val = data[4 + off:4 + off + 4].decode()
                off += 4
            elif kind in ("comp", "dutc"):
                (val,) = rd(off, ">Q")
                off += 8
            elif kind in ("blob", "ustr"):
                (ln,) = rd(off, ">I")
                width = 2 if kind == "ustr" else 1
                raw = data[4 + off + 4:4 + off + 4 + ln * width]
                val = raw.decode("utf-16-be") if kind == "ustr" else raw
                off += 4 + ln * width
            else:
                raise ValueError("unknown record type %r" % kind)
            out.append((name, code.decode(), kind, val))
        if nxt:
            walk(nxt)

    walk(root)
    if len(out) != nrec:
        raise ValueError("header says %d records, tree holds %d" % (nrec, len(out)))
    return out


def describe_alias(a):
    """The fields of an alias record worth checking, by tag."""
    vol = a[11:11 + a[10]].decode()
    (voldate,) = struct.unpack_from(">I", a, 38)
    parent, = struct.unpack_from(">I", a, 46)
    fname = a[51:51 + a[50]].decode()
    cnid, = struct.unpack_from(">I", a, 114)
    tags, pos = {}, 150
    while pos + 4 <= len(a):
        tag, ln = struct.unpack_from(">hh", a, pos)
        if tag == -1:
            break
        tags[tag] = a[pos + 4:pos + 4 + ln]
        pos += 4 + ln + (ln & 1)
    return ("volume=%r created=%d file=%r cnid=%d parent=%d path=%r mount=%r"
            % (vol, voldate, fname, cnid, parent,
               tags.get(18, b"").decode(), tags.get(19, b"").decode()))


def dump(path):
    with open(path, "rb") as f:
        recs = parse_ds_store(f.read())
    for name, code, kind, val in recs:
        if code == "Iloc":
            val = "x=%d y=%d" % struct.unpack_from(">II", val)
        elif kind == "blob" and val[:6] == b"bplist":
            val = plistlib.loads(val)
            alias = val.pop("backgroundImageAlias", None)
            if alias is not None:
                val["backgroundImageAlias"] = describe_alias(alias)
        print("%-14s %s %s %s" % (name, code, kind, val))


def main():
    if len(sys.argv) >= 3 and sys.argv[1] == "dump":
        return dump(sys.argv[2])
    if len(sys.argv) >= 3 and sys.argv[1] == "write":
        mount = os.path.abspath(sys.argv[2])
        with open(sys.argv[3] if len(sys.argv) > 3 else DEFAULT_LAYOUT) as f:
            layout = json.load(f)
        if len(sys.argv) > 4:
            layout["volume"] = sys.argv[4]
        for name in layout["icons"]:
            if not os.path.lexists(os.path.join(mount, name)):
                sys.exit("dmg-layout: %s is not on the volume" % name)
        data = build_ds_store(layout_records(layout, mount))
        with open(os.path.join(mount, ".DS_Store"), "wb") as f:
            f.write(data)
        return
    sys.exit(__doc__.split("Usage, from desktop/:\n")[1])


if __name__ == "__main__":
    main()
