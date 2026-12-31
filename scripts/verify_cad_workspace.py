"""Verify native CAD demo numerical results and same-document workspace captures."""
import json
from pathlib import Path
import sys
from ui_pixels import decode_png

root = Path(sys.argv[1])


def load(name):
    return json.loads((root / name).read_text(encoding="utf-8"))


def png(name, expected):
    return decode_png(root / name, expected)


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
    # The same solid gray boundary fill must appear on BOTH plan and perspective.
    # The black background and thin gray grid cannot satisfy an area-coverage
    # check, nor can white labels or strokes. Allow tone-mapping/AA variation.
    fill = sum(35 <= min(r, g, b) <= 46 and max(r, g, b) - min(r, g, b) <= 4
               for _, _, r, g, b in roi)
    assert fill > len(roi)*0.08, ("missing viewport geometry", first, fill, len(roi))
    assert sum(max(r, g, b)-min(r, g, b) <= 4 for _, _, r, g, b in roi) > len(roi)*0.98, (
        "technical viewport is not monochrome", first)

spaces = load("spaces-demo.json")
assert spaces["schema_version"] == 5
assert spaces["entities"]["3"]["shape"]["at"] == pt(12.5, 5)
assert spaces["records"] == [
    [1, {"kind": "note", "text": "Теневой сад"}],
    [2, {"kind": "sheet", "note": 1, "title": "Участок"}],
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
