#!/usr/bin/env python3
"""Build deterministic QA inputs from the unchanged P0 reference documents.

Inputs are explicitly labelled test authoring assumptions, not measured data.
This does not mutate a project or invoke the production generator. It is the
independent reference for the real project diagnostic adapter and GEOS oracle.
"""
import argparse
import hashlib
import json
from pathlib import Path
from shapely.geometry import GeometryCollection, LineString, Point, Polygon
from shapely.ops import unary_union

P0 = Path(__file__).resolve().parent.parent / "p0"
HERE = Path(__file__).resolve().parent

def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def xy(p):
    return [float(p["x"]), float(p["y"])] if isinstance(p, dict) else list(p)

def as_region(poly):
    return {"outer": [list(p) for p in list(poly.exterior.coords)[:-1]],
            "holes": [[list(p) for p in list(r.coords)[:-1]] for r in poly.interiors]}

def poly(region):
    return Polygon(region["outer"], region["holes"])

def rect(x0, y0, x1, y1):
    return {"outer": [[x0,y0],[x1,y0],[x1,y1],[x0,y1]], "holes":[]}

def region_from_source(source, record_id):
    rows = dict(source["records"])
    boundary_id = rows[record_id]["surface"]["boundary"]
    boundary = source["entities"][str(boundary_id)]["shape"]["vertices"]
    return {"outer": [xy(p) for p in boundary], "holes":[]}

def existing_paths(source):
    return [{"id": i, "axis_id": r["path"]["axis"],
             "width_m": r["path"]["width_m"],
             "points": [xy(p) for p in source["entities"][str(r["path"]["axis"])]["shape"]["vertices"]]}
            for i,r in source["records"] if r["kind"]=="concept_path"]

def mask(identifier, r, clearance=.5, source_id=None):
    return {"id":identifier, "region":r, "clearance_m":clearance, "source_id":source_id,
            "applies_to":["path","zone"]}

def case(site_id, filename, region_id, anchors, guides, attractor, hole=None,
         exclusion=None, plant_radius=None, tin=False):
    source_path = P0 / filename
    source = json.loads(source_path.read_text())
    region = region_from_source(source, region_id)
    if hole:
        region["holes"].append(hole["outer"])
    masks = []
    if exclusion:
        r=region_from_source(source, exclusion) if isinstance(exclusion,int) else exclusion
        masks.append(mask("no-go",r,source_id=exclusion if isinstance(exclusion,int) else None))
    if plant_radius is not None:
        for i,r in source["records"]:
            if r["kind"]=="plant":
                # Presentation-independent author-defined test radius. Circle is
                # polygonal (64 vertices); coordinate exactness is explicit.
                radius=max(plant_radius, float(r["plant"].get("mature_crown_m",0))/2)
                rgn=as_region(Point(xy(r["plant"]["position"])).buffer(radius, quad_segs=16))
                masks.append(mask(f"plant-{i}", rgn, source_id=i))
    p=poly(region)
    existing=existing_paths(source)
    # Independent positive fixture centerline feasibility certificate at maximum
    # width, conservative round clearance, all immutable manual paths as obstacles.
    width=2.5
    clearance=.5
    previous=unary_union([LineString(r["points"]).buffer(r["width_m"]/2,cap_style="flat",join_style="mitre",mitre_limit=2) for r in existing])
    hard=unary_union([*[poly(m["region"]).buffer(m["clearance_m"],join_style="round",quad_segs=32) for m in masks],previous.buffer(clearance,quad_segs=32)])
    free=p.buffer(-width/2-clearance,join_style="round").difference(hard.buffer(width/2,quad_segs=32))
    components=list(free.geoms) if free.geom_type=="MultiPolygon" else [free]
    reachable=[i for i,g in enumerate(components) if all(g.covers(Point(x)) for x in anchors)]
    assert len(reachable)==1,(site_id,"positive reference blocked",[(x, free.distance(Point(x))) for x in anchors])
    previous_conflict=unary_union([LineString(r["points"]).buffer(r["width_m"]/2,cap_style="flat",join_style="mitre",mitre_limit=2) for r in existing])
    return {"name":site_id,"source":filename,"source_sha256":sha(source_path),"source_size_bytes":source_path.stat().st_size,
            "source_region_id":region_id,"site":region,"site_hole_added":hole is not None,
            "entrances":[{"id":i+1,"xy":p} for i,p in enumerate(anchors)],"guides":guides,"attractors":[{"id":1,"xy":attractor}],
            "masks":masks,"existing_paths":existing,"allow_existing_path_crossing":False,
            "path_width_m":width,"site_clearance_m":clearance,"zone_min_area_m2":8.0,
            "tin":tin,"max_surface_slope_deg":None,"max_longitudinal_grade_percent":25.0 if tin else None,
            "source_plant_ids":[i for i,r in source["records"] if r["kind"]=="plant"],
            "source_notes_ids":[i for i,r in source["records"] if r["kind"]=="note"],
            "preparation_diagnostic":{"site_area_m2":p.area,"feasible_centerline_component_area_m2":components[reachable[0]].area,
             "existing_path_preexisting_mask_overlap_m2":previous_conflict.intersection(unary_union([poly(m["region"]).buffer(m["clearance_m"],quad_segs=32) for m in masks])).area,
             "site_entrances_min_clearance_m":min(p.boundary.distance(Point(q)) for q in anchors)}}

def build():
    cases = [
        case("A","P0-01-flat-junctions.lndscp.json",3,[[5,9],[95,37],[5,59]], [21,23],[55,32],
             hole=rect(27,29,36,36),exclusion=rect(73,50,79,57)),
        case("B","P0-02-courtyard.lndscp.json",3,[[5,17],[5,59],[105,61],[109,25]], [7,9,11],[30,23],exclusion=5,plant_radius=1.5),
        case("C","P0-03-terrain-park.lndscp.json",4,[[11,5],[89,93],[5,95]], [6,8],[42,43],exclusion=10,plant_radius=1,tin=True)]
    # One full partition barrier in A; terminal groups on both sides.
    # Unlike merely tightening parameters, it is independently disconnected.
    bad=dict(cases[0],name="A-blocked",masks=[*cases[0]["masks"],mask("full-barrier",rect(49,-1,51,71))],expected_infeasible=True)
    allowed=poly(bad["site"]).difference(poly(bad["masks"][-1]["region"]))
    assert allowed.geom_type=="MultiPolygon" and not any(all(g.covers(Point(t["xy"])) for t in bad["entrances"]) for g in allowed.geoms)
    return {"schema":"landscape-p3-reference/1","note":"P0 originals immutable; all new guide/anchor/exclusion/clearance inputs are explicit QA assumptions.",
            "seeds":list(range(42,62)), "preview_seed":42,
            "cases":cases, "infeasible_cases":[bad]}

if __name__=="__main__":
    parser=argparse.ArgumentParser()
    parser.add_argument("--output", type=Path)
    args=parser.parse_args()
    result=json.dumps(build(),separators=(",",":"),allow_nan=False)+"\n"
    if args.output:
        args.output.write_text(result)
    else:
        print(result,end="")
