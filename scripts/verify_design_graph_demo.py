"""Verify the real native-action L4 graph project and its actual captured views."""
import hashlib
import json
import struct
import sys
from pathlib import Path

stem = Path(sys.argv[1])
seed = json.loads(stem.with_suffix(".seed.json").read_text(encoding="utf8"))
doc = json.loads(stem.with_suffix(".json").read_text(encoding="utf8"))
assert seed["schema_version"] == 11 and "design_graph" not in seed
assert doc["schema_version"] == 12
records = dict(doc["records"])
initial = dict(seed["records"])
assert all(records[i] == a for i, a in initial.items()), "manual or pregraph source record changed"
assert all(doc["entities"][i] == e for i, e in seed["entities"].items()), "source CAD geometry changed"
graph = doc["design_graph"]
nodes = {n["id"]: n for n in graph["nodes"]}
assert len(nodes) == 9
ports = {
    "contour": ("region", []), "axis": ("axis", []), "path_exclusion": ("exclusion", ["axis"]),
    "field": ("field", ["region"]), "exclude": ("field", ["field", "exclusion"]),
    "plant_catalog": ("plant_palette", []), "mix": ("plant_palette", ["plant_palette", "plant_palette"]),
    "planting": ("plants", ["field", "plant_palette"]), "paving_catalog": ("paving_style", []),
    "paving_layout": ("paving", ["region", "paving_style"]),
}
def visit(n, stack):
    assert n not in stack, "cycle"
    node = nodes[n]
    expected = ports[node["kind"]["kind"]][1]
    assert len(expected) == len(node["inputs"])
    for source, port in zip(node["inputs"], expected):
        assert source in nodes
        assert ports[nodes[source]["kind"]["kind"]][0] == port
        visit(source, stack | {n})
for i in nodes:
    visit(i, set())
field = next(n["kind"] for n in nodes.values() if n["kind"]["kind"] == "field")
assert field["seed"] == 73 and field["spacing_m"] == 4 and field["density"] == 0.65
generated = graph["generated"]
active = [r for r in generated if r["active"]]
assert len({r["object_id"] for r in generated}) == len(generated)
assert all(r["object_id"] not in initial for r in generated)
assert all(r["object_id"] in records for r in active)
assert all(r["object_id"] not in records for r in generated if not r["active"])
plants = [r for r in active if r["key"]["token"]["kind"] == "cell"]
pavings = [r for r in active if r["key"]["token"]["kind"] == "paving"]
assert len(plants) > 0 and len(pavings) == 1
manual_adjusted = [r for r in plants if records[r["object_id"]]["plant"]["specification"] == "Отредактировано вручную · сохранить"]
assert len(manual_adjusted) == 1
for owner in active:
    binding = records[owner["binding_id"]]["binding"]
    assert binding["object_id"] == owner["object_id"]
    assert binding["catalog_id"] in records
    if owner["concept_id"] is not None:
        plant = records[owner["object_id"]]["plant"]
        assert plant["source_concept"] == owner["concept_id"]
        assert records[owner["concept_id"]]["kind"] == "symbol"
paving = records[pavings[0]["object_id"]]["paving"]
source_boundary = records[paving["source_surface"]]["surface"]["boundary"]
assert source_boundary != paving["boundary"]
assert doc["entities"][str(source_boundary)] == doc["entities"][str(paving["boundary"])]
assert paving["thickness_mm"] + sum(l["thickness_mm"] for l in paving["layers"]) == 240
names = ["graph", "preview", "paving-graph", "detail", "detail3d"]
hashes = []
for name in names:
    b = stem.with_suffix(f".{name}.png").read_bytes()
    assert b[:8] == b"\x89PNG\r\n\x1a\n" and len(b) > 10000
    assert struct.unpack(">II", b[16:24]) == (1280, 800)
    hashes.append(hashlib.sha256(b).digest())
assert len(set(hashes)) == 5
print(f"L4 native graph: {len(nodes)} typed nodes, {len(plants)} real owned plants, 1 paving, protected manual adjustment, stable seed/update and five actual captures.")
