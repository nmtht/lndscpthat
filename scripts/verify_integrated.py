"""Validate the actual saved project and exported machine-readable documentation."""
import csv
import json
import math
import pathlib
import sys

project_file = pathlib.Path(sys.argv[1])
directory = pathlib.Path(sys.argv[2])
project = json.loads(project_file.read_text())
manifest = json.loads((directory / "manifest.json").read_text())
assert project["schema_version"] == 4
assert project["units"] == "metre"
assert project["crs"] == manifest["crs"] == {"kind": "projected", "authority": "EPSG", "code": "32638"}
site = project["site"]
assert len(site["terrain"]["samples"]) == 441
assert site["graph"]["nodes"] and site["import"]["dxf_units"] == site["import"]["survey_units"] == "metres"
path_id = str(site["paths"][0]["entity"])
assert math.isclose(project["entities"][path_id]["shape"]["vertices"][0]["x"], 499963.0, abs_tol=0.000001)
with (directory / "quantities.csv").open() as f:
    q = {r["metric"]: float(r["value"]) for r in csv.DictReader(f)}
with (directory / "plants.csv").open() as f:
    plants = list(csv.DictReader(f))
assert len(plants) == q["trees"] + q["grass"]
assert len({(p["kind"], p["cell_x"], p["cell_y"]) for p in plants}) == len(plants)
assert sum(p["kind"] == "tree" for p in plants) == q["trees"]
assert sum(p["kind"] == "grass" for p in plants) == q["grass"]
assert math.isclose(q["site_area"], 10000.0, abs_tol=0.001)
assert math.isclose(q["site_area"], q["paving_area"] + q["meadow_area"], abs_tol=0.001)
assert math.isclose(q["paving_area"], manifest["quantities"]["paving_m2"], abs_tol=0.000001)
assert manifest["scale"] == 500
pairs = (directory / "plan.dxf").read_text().splitlines()
assert len(pairs) % 2 == 0
assert sum(a == "0" and b == "POINT" for a, b in zip(pairs[::2], pairs[1::2])) == q["trees"]
assert (directory / "plan.pdf").read_bytes().startswith(b"%PDF-1.4")
print(f"Verified project and export: {q}")
