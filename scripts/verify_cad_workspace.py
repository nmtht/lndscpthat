"""Verify native CAD demo numerical results and same-document workspace captures."""
import hashlib
import json
from pathlib import Path
import struct
import sys
import zlib

root = Path(sys.argv[1])


def load(name):
    return json.loads((root / name).read_text(encoding="utf-8"))


def png(name, expected):
    """Decode the Bevy RGB/RGBA8 PNG without extra dependencies; reject blank captures."""
    data = (root / name).read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", name
    w, h, depth, kind, _, _, interlace = struct.unpack(">IIBBBBB", data[16:29])
    assert (w, h) == expected and depth == 8 and kind in (2, 6) and interlace == 0, name
    bpp = 4 if kind == 6 else 3
    i, chunks = 8, []
    while i < len(data):
        n = struct.unpack(">I", data[i:i+4])[0]
        if data[i+4:i+8] == b"IDAT":
            chunks.append(data[i+8:i+8+n])
        i += n + 12
    raw = zlib.decompress(b"".join(chunks))
    width = w * bpp
    assert len(raw) == h * (width + 1), name
    previous = bytearray(width)
    pixels = []
    for y in range(h):
        start = y * (width+1)
        mode = raw[start]
        row = bytearray(raw[start+1:start+1+width])
        assert 0 <= mode <= 4, name
        if mode:
            for i in range(width):
                a = row[i-bpp] if i >= bpp else 0
                b = previous[i]
                c = previous[i-bpp] if i >= bpp else 0
                if mode == 1:
                    predict = a
                elif mode == 2:
                    predict = b
                elif mode == 3:
                    predict = (a+b)//2
                else:
                    p = a+b-c
                    pa, pb, pc = abs(p-a), abs(p-b), abs(p-c)
                    predict = a if pa <= pb and pa <= pc else b if pb <= pc else c
                row[i] = (row[i]+predict) & 255
        if y % 4 == 0:
            pixels.extend((x, y, *row[x*bpp:x*bpp+3]) for x in range(0,w,4))
        previous = row
    return pixels, hashlib.sha256(data).hexdigest()


def pt(x, y):
    return {"x": x, "y": y}


cad = load("cad-demo.json")
assert cad["schema_version"] == 4 and cad["units"] == "metre"
assert cad["frame"]["origin"] == pt(500000, 6000000)
assert cad["crs"] == {"kind": "projected", "authority": "EPSG", "code": "32638"}
shapes = [e["shape"] for e in cad["entities"].values()]
assert len(shapes) == 4
polygon, path, arc, point = shapes
assert polygon["vertices"] == [pt(500000, 6000000), pt(500030, 6000000), pt(500030, 6000030), pt(500000, 6000030)]
assert path["vertices"] == [pt(500000, 6000015), pt(500015, 6000017.5), pt(500030, 6000017.5)]
assert arc["radius"] == 4.0 and arc["center"] == pt(500022, 6000008)
assert point["at"] == pt(500005.001, 6000006.002)
cad_pixels, _ = png("cad-demo.png", (1920, 1080))
for first, last in ((0, 960), (960, 1920)):
    roi = [p for p in cad_pixels if first <= p[0] < last and 100 <= p[1] < 940]
    # The same green boundary fill must appear on BOTH plan and perspective viewport.
    green = sum(g > r+20 and g > b+3 for _, _, r, g, b in roi)
    assert green > len(roi)*0.08, ("missing viewport geometry", first, green, len(roi))

spaces = load("spaces-demo.json")
assert spaces["schema_version"] == 5
assert spaces["entities"]["3"]["shape"]["at"] == pt(12.5, 5)
assert spaces["records"] == [
    [1, {"kind": "note", "text": "Shade Garden"}],
    [2, {"kind": "sheet", "note": 1, "title": "Site"}],
    [4, {"kind": "concept", "note": 1, "geometry": 3}],
    [5, {"kind": "detail", "concept": 4, "material": "granite"}],
]
digests = set()
for label in ("vision", "concept", "detail"):
    pixels, digest = png(f"spaces-demo.{label}.png", (1280, 800))
    assert sum(min(r,g,b) > 85 for _,_,r,g,b in pixels) > 40, ("blank UI", label)
    digests.add(digest)
assert len(digests) == 3, "all three views must render their own UI"
print("CAD 900 m² / +2.500 m grip / 1 mm point; shared schema5 records and four native UI captures verified.")
