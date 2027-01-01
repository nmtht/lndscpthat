"""Validate the actual owned dense project and its Bevy capture sequence."""
import hashlib
import json
import sys
from pathlib import Path

stem=Path(sys.argv[1])
doc=json.loads(stem.with_suffix('.json').read_text())
assert doc["schema_version"] == 10
records=dict(doc["records"])
plants=[r["plant"] for r in records.values() if r["kind"]=="plant"]
fields=[r["cover"] for r in records.values() if r["kind"]=="ground_cover"]
assert len(plants)==334 and len(fields)==2
assert sum(p["mature_height_m"]>3 for p in plants)==34
assert all(records[p["source_concept"]]["kind"]=="symbol" for p in plants)
assert len({p["source_concept"] for p in plants})==334
assert {p["model_key"] for p in plants}=={"grove/birch/procedural","grove/spruce/procedural","grove/shrub/procedural","grove/fern/scanned"}
entities=doc["entities"]
assert len(doc["site"]["terrain"]["samples"])==169
assert len(doc["site"]["paths"])==1
for f in fields:
    source=records[f["source_surface"]]["surface"]["boundary"]
    boundary=f["boundary"]
    assert source!=boundary
    assert entities[str(source)]["shape"]==entities[str(boundary)]["shape"]
assert {f["kind"] for f in fields}=={"grass","meadow"}
assert all(f["visible"] for f in fields)
captures=[stem.with_suffix('.'+x+'.png') for x in ["concept","detail","detail3d-summer","detail3d-winter","detail3d-rain","detail-return"]]
assert all(p.stat().st_size>10000 for p in captures)
hashes=[hashlib.sha256(p.read_bytes()).digest() for p in captures]
assert len(set(hashes[:5]))==5
assert hashes[1]==hashes[5], "project plan changed during 3D preview"
print("Dense project: 334 independently linked authored plants, 2 cover fields, 169 elevations and one path; actual seasonal views differ, plan unchanged.")
