"""Assert actual visual workspace scene captures, layout and separate semantic objects."""
import json
from pathlib import Path
import sys
from ui_pixels import decode_png

root = Path(sys.argv[1])
p = json.loads((root / "studio-demo.json").read_text())
assert p["schema_version"] == 6
records = dict(p["records"])
assert records[1]["text"] == "Shade garden\nKeep canopy; create two distinct planting layers."
assert records[4]["kind"] == "sheet" and records[4]["note"] == 1
assert p["vision"]["links"] == [{"from": 1, "to": 2}, {"from": 1, "to": 3}]
assert p["vision"]["positions"]["2"]["y"] > 100
symbol = records[5]["symbol"]
assert symbol["kind"] == "tree" and symbol["note"] == 1
assert "species" not in symbol and "planting_height_m" not in symbol
plants = [v["plant"] for v in records.values() if v["kind"] == "plant"]
assert len(plants) == 2 and all(v["source_concept"] == 5 for v in plants)
assert symbol["position"] == plants[0]["position"]
assert abs(plants[1]["position"]["x"] - plants[0]["position"]["x"] - 4.0) < 0.001
assert abs(plants[1]["position"]["y"] - plants[0]["position"]["y"] - 2.0) < 0.001
assert plants[0]["mature_height_m"] == 12.0 and plants[1]["mature_height_m"] == 13.0
assert plants[0]["planting_height_m"] > 0 and plants[0]["model_key"]
surface = records[8]["surface"]
paving = records[12]["paving"]
assert surface["boundary"] == 7 and "material" not in surface
assert surface["texture_ref"] == "sketch:meadow", "visual pattern persists without adding technical properties"
assert paving["source_surface"] == 8 and paving["boundary"] == 11 and paving["layers"]
assert p["entities"]["7"] == p["entities"]["11"], "copy source outline to a distinct geometry ID"
vertices = p["entities"]["7"]["shape"]["vertices"]
area = abs(sum(a["x"] * b["y"] - b["x"] * a["y"] for a, b in zip(vertices, vertices[1:] + vertices[:1]))) / 2
assert abs(area - 154.) < 0.001

hashes = set()
for mode in ("vision", "concept", "detail"):
    pixels, digest = decode_png(root / f"studio-demo.{mode}.png", (1280, 800))
    canvas = [v for v in pixels if 20 <= v[0] < 910 and 98 <= v[1] < 750]
    # The scene canvas itself must have visible graphics, not just a header / textual inspector.
    saturated = sum((g > r + 14 and g > b + 8 and g > 65) or (r > 120 and r > b + 15) for _, _, r, g, b in canvas)
    assert saturated > 130, (mode, "blank scene / missing actual content", saturated)
    hashes.add(digest)
assert len(hashes) == 3, "all three workspace scenes must be distinct"
print("Vision links/positions, Concept symbols/surface, independent Detail plants/paving, and three visible scenes verified.")

# Growth views must display an actual changing 3D scene, not just changing labels or active buttons.
young, _ = decode_png(root / "studio-demo.detail3d-young.png", (1280, 800))
mature, _ = decode_png(root / "studio-demo.detail3d-mature.png", (1280, 800))
# Exclude toolbars, inspector and timeline. Sample the interior of the fixed camera viewport.
roi = lambda data: [(r,g,b) for x,y,r,g,b in data if 120 <= x < 820 and 135 <= y < 650]
young, mature = roi(young), roi(mature)
assert len(set(young)) > 80 and len(set(mature)) > 80, "3D preview appears blank"
changed = sum(abs(a[0]-b[0])+abs(a[1]-b[1])+abs(a[2]-b[2]) > 25 for a,b in zip(young,mature))
assert changed > 500, ("3D planting and maturity previews differ only in controls", changed)
print("Detail 3D growth views contain actual and changing rendered geometry.")

plan_before, _ = decode_png(root / "studio-demo.detail.png", (1280, 800))
plan_after, _ = decode_png(root / "studio-demo.detail-return.png", (1280, 800))
# Returning to the plan must remove the offscreen camera view and keep exact plan geometry.
plan_roi = lambda data: [(r,g,b) for x,y,r,g,b in data if 20 <= x < 910 and 98 <= y < 750]
assert plan_roi(plan_before) == plan_roi(plan_after), "3D round-trip changed the plan view"
print("Detail camera returned to the unchanged 2D plan.")
