"""Check real L3 native-action project, immutable source links, CSV and rendered views."""
import csv
import hashlib
import json
import math
import struct
import sys
from pathlib import Path

stem = Path(sys.argv[1])
doc = json.loads(stem.with_suffix(".json").read_text(encoding="utf8"))
assert doc["schema_version"] == 11
records = dict(doc["records"])
def one(kind, name):
    found = [(i, r[name]) for i, r in records.items() if r["kind"] == kind]
    assert len(found) == 1, (kind, found)
    return found[0]
plant_id, plant = one("plant", "plant")
plant_card_id, plant_card = one("plant_catalog", "entry")
paving_id, paving = one("paving", "paving")
paving_card_id, paving_card = one("paving_catalog", "entry")
material_id, material = one("material_catalog", "entry")
bindings = {r["binding"]["object_id"]: r["binding"] for r in records.values() if r["kind"] == "catalog_binding"}
assert set(bindings) == {plant_id, paving_id}
assert bindings[plant_id]["catalog_id"] == plant_card_id
assert bindings[paving_id]["catalog_id"] == paving_card_id
assert bindings[plant_id]["snapshot"]["entry"] == plant_card
assert bindings[paving_id]["snapshot"]["entry"] == paving_card
pp = plant_card["profile"]
assert pp["cultivar"] == plant["cultivar"] == "Новый пример сорта"
assert pp["root_ball_diameter_cm"] == 50 and pp["container_litres"] == 60 and pp["spacing_m"] == 4.5
symbol = records[plant["source_concept"]]["symbol"]
assert plant["position"] == symbol["position"]
pav = paving_card["profile"]
assert pav["format_mm"] == paving["format_mm"] == [300, 150]
assert pav["joint_mm"] == 5 and pav["pattern"] == paving["pattern"] == "Stacked bond"
assert pav["material"]["catalog_id"] == material_id
assert pav["material"]["catalog_revision"] == material["revision"]
assert pav["material"]["specification"] == material["profile"]["specification"]
source = records[paving["source_surface"]]["surface"]["boundary"]
assert source != paving["boundary"]
assert doc["entities"][str(source)]["shape"] == doc["entities"][str(paving["boundary"])]["shape"]
assert [paving["thickness_mm"], *[l["thickness_mm"] for l in paving["layers"]]] == [65, 40, 160]
with stem.with_suffix(".schedule.csv").open(encoding="utf8", newline="") as f:
    rows = list(csv.DictReader(f))
assert len(rows) == 4
p_rows = [r for r in rows if r["id"] == str(paving_id)]
assert len(p_rows) == 3
assert math.isclose(sum(float(r["объём_м3"]) for r in p_rows), 26.5, abs_tol=1e-9)
assert all(math.isclose(float(r["количество"]), 100) for r in p_rows)
assert p_rows[0]["материал_id"] == str(material_id)
assert p_rows[0]["версия_материала"] == str(material["revision"])
p_row = [r for r in rows if r["id"] == str(plant_id)][0]
assert p_row["сорт"] == plant["cultivar"] and float(p_row["ком_см"]) == 50
assert p_row["версия"] == str(plant_card["revision"])
captures = [stem.with_suffix("." + k + ".png") for k in ("plant-card", "plant-passport", "paving-layers", "paving-quantities")]
hashes = []
for path in captures:
    png = path.read_bytes()
    assert png[:8] == b"\x89PNG\r\n\x1a\n" and len(png) > 10000
    assert struct.unpack(">II", png[16:24]) == (1280, 800)
    hashes.append(hashlib.sha256(png).digest())
assert len(set(hashes)) == 4
print("L3 catalog: 2 authoritative objects, 3 user-created cards, frozen versions, exact 100m²/26.5m³ and four native UI captures.")
