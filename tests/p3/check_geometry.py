#!/usr/bin/env python3
"""Independent GEOS/P2-topology acceptance for actual P3 model snapshots.

No generator or Rust validity flag is trusted. Actual native f64 paths,
footprints, partition faces and topology must be exported by diagnostic.
"""
import collections
import hashlib
import json
import math
import sys
from pathlib import Path
import numpy as np
from shapely import STRtree
from shapely.geometry import GeometryCollection, LineString, Point, Polygon
from shapely.ops import unary_union

sys.path.insert(0,str(Path(__file__).resolve().parent.parent/"p2"))
# P2 independent oracle retained unchanged, not the Rust kernel.
import check_actual as P2
O = P2.O

TOL_AREA=1e-4
TOL_OUTSIDE=1e-3
TOL_CLEARANCE=1e-3+1e-8
TOL_NODE=1e-3

def require(ok,*msg):
    if not ok:
        raise AssertionError(msg)

def stable_json_digest(obj):
    return hashlib.sha256(json.dumps(obj,sort_keys=True,separators=(",",":"),allow_nan=False).encode()).hexdigest()

def xy(p):
    return P2.point2(p)

def poly(region):
    return P2.native_poly(region)

def multipoly(regions):
    if isinstance(regions,dict) and "outer" in regions:
        regions=[regions]
    return P2.read_regions(regions)

def normalized_curve(c):
    s={"start":xy(c["start"]),"segments":[],"closed":c.get("closed",False)}
    for segment in c["segments"]:
        # Actual native wire is internally tagged snake_case; P2's
        # independent analytic helper accepts explicit external case notation.
        if "kind" in segment:
            kind=segment["kind"].capitalize()
            args={k:v for k,v in segment.items() if k!="kind"}
        else:
            kind,args=next(iter(segment.items()))
        s["segments"].append({kind:{k:xy(v) if k in ("end","c1","c2","center") else v for k,v in args.items()}})
    return s

def width_knots(v):
    if isinstance(v,dict):
        v=v["knots"]
    return [[x["station"],x["width_m"]] if isinstance(x,dict) else list(x) for x in v]

def validate_flatten_vectorized(curve,flat):
    """Same P2 independent analytic checks at 17 t samples/chord; NumPy
    geometric projection replaces repeated Shapely object allocation, not
    sample count or tolerances. Compared against original P2 helper on actual
    native baseline path snapshots before use.
    """
    points=flat["points"];pos=np.array([xy(p["xy"]) for p in points],float)
    st=np.array([float(p["station"]) for p in points]);ids=np.array([int(p["segment_index"]) for p in points]);params=np.array([float(p["t"]) for p in points])
    require(pos.ndim==2 and pos.shape[1]==2 and len(pos)>=2 and np.isfinite(pos).all() and np.isfinite(st).all() and np.isfinite(params).all(),"invalid native flatten data")
    require(abs(st[0])<1e-12 and abs(st[-1]-1)<1e-12 and np.all(np.diff(st)>0),"invalid native station ordering")
    lens=np.linalg.norm(np.diff(pos,axis=0),axis=1);length=lens.sum()
    require(np.all(lens>0) and abs(length-flat["sampled_length_m"])<max(1e-7,length*1e-9),"native flatten length mismatch")
    expected=np.r_[0,np.cumsum(lens)]/length
    require(np.max(np.abs(expected-st))<1e-8,"native flatten stations mismatch")
    require(flat["length_upper_m"]>=length-1e-8 and flat["length_upper_m"]-length<=.00100001,"native length bound failed")
    segs=[];start=np.array(curve["start"],float)
    for segment in curve["segments"]:
        kind,v=next(iter(segment.items()));end=np.array(v["end"],float)
        if kind=="Arc":
            center=np.array(v["center"],float);r=np.linalg.norm(start-center)
            theta=math.atan2(start[1]-center[1],start[0]-center[0]);sweep=v["sweep_rad"]
            def evaluate(t,c=center,r=r,theta=theta,sweep=sweep):
                return c+r*np.stack([np.cos(theta+sweep*t),np.sin(theta+sweep*t)],axis=-1)
        elif kind=="Cubic":
            p0=start.copy();p1=np.array(v["c1"],float);p2=np.array(v["c2"],float);p3=end.copy()
            def evaluate(t,p0=p0,p1=p1,p2=p2,p3=p3):
                w=np.asarray(t)[...,None]
                return (1-w)**3*p0+3*(1-w)**2*w*p1+3*(1-w)*w*w*p2+w**3*p3
        else:
            p0=start.copy();p3=end.copy()
            def evaluate(t,p0=p0,p3=p3):
                return p0+np.asarray(t)[...,None]*(p3-p0)
        segs.append(evaluate);start=end
    require(np.all((ids>=0)&(ids<len(segs))) and np.all((params>=0)&(params<=1)),"invalid source segment param")
    require(np.all((np.diff(ids)>=0)&(np.diff(ids)<=1)),"flatten skipped source segment")
    # Match old P2 helper exactly when a chord crosses into the next native segment.
    chord_ids=ids[1:];t0=np.where(ids[:-1]==ids[1:],params[:-1],0.);t1=params[1:]
    point_error=0.;chord_error=0.
    for i,evaluate in enumerate(segs):
        ix=np.flatnonzero(ids==i)
        if ix.size:point_error=max(point_error,float(np.linalg.norm(evaluate(params[ix])-pos[ix],axis=-1).max()))
        ix=np.flatnonzero(chord_ids==i)
        if not ix.size:continue
        t=t0[ix,None]+(t1[ix,None]-t0[ix,None])*np.linspace(0,1,17)
        q=evaluate(t);a=pos[ix,None,:];v=(pos[ix+1]-pos[ix])[:,None,:];w=q-a
        frac=np.clip(np.sum(w*v,axis=-1)/np.sum(v*v,axis=-1),0.,1.)
        dist=np.linalg.norm(w-frac[...,None]*v,axis=-1)
        chord_error=max(chord_error,float(dist.max()))
    require(point_error<=1e-7,"curve source parameter mismatch",point_error)
    require(chord_error<=O.TOL_CHORD+1e-8,"curve chord bound exceeded",chord_error)
    return {"length_native":length,"upper_minus_chord":flat["length_upper_m"]-length,"source_t_max_error_m":point_error,
            "actual_sampled_chord_deviation_m":chord_error}

def validate_authored_segments(curve):
    """P2 1mm author validation, separate from positive derived sample chords."""
    start=np.array(curve["start"],float)
    for segment in curve["segments"]:
        kind,v=next(iter(segment.items()));end=np.array(v["end"],float)
        if kind=="Line":
            require(np.linalg.norm(end-start)>=.001-1e-12,"authored native line shorter than 1mm")
        elif kind=="Arc":
            radius=np.linalg.norm(start-np.array(v["center"],float))
            require(radius>=.001-1e-12 and radius*abs(v["sweep_rad"])>=.001-1e-12 and abs(v["sweep_rad"])<=2*math.pi+1e-12,"authored native arc degenerate")
        else:
            c1=np.array(v["c1"],float);c2=np.array(v["c2"],float)
            require(np.linalg.norm(c1-start)+np.linalg.norm(c2-c1)+np.linalg.norm(end-c2)>=.001-1e-12,"authored native cubic degenerate")
        start=end

def reference_derived_footprint(flattened,knots,closed):
    """Independent P2 trapezoid/miter2/bevel construction, same as P2 oracle
    except positive adaptive derived chord lengths may be submillimetric.
    Actual source segment 1mm tolerance is independently checked first; this
    distinction matches kernel unit() (zero/nonfinite derived chords refused).
    """
    k=O.check_width(knots)
    points=np.array([xy(p["xy"]) for p in flattened],float)
    stations=np.array([float(p["station"]) for p in flattened])
    require(len(points)>=2 and np.isfinite(points).all() and np.isfinite(stations).all(),"invalid derived samples")
    require(not closed or (len(points)>=4 and O.close(points[0],points[-1]) and abs(k[0,1]-k[-1,1])<=1e-12),"invalid closed source seam")
    lengths=np.linalg.norm(np.diff(points,axis=0),axis=1)
    require(np.all(lengths>0),"duplicate or zero derived chord")
    require(abs(stations[0])<=1e-12 and abs(stations[-1]-1)<=1e-12 and np.all(np.diff(stations)>0),"invalid width station ordering")
    pts=[points[0]];st=[stations[0]]
    for i in range(len(points)-1):
        for sk in k[:,0]:
            if stations[i]+1e-12<sk<stations[i+1]-1e-12:
                f=(sk-stations[i])/(stations[i+1]-stations[i])
                pts.append(points[i]+f*(points[i+1]-points[i]));st.append(sk)
        pts.append(points[i+1]);st.append(stations[i+1])
    pts=np.array(pts);w=np.interp(st,k[:,0],k[:,1])/2
    directions=np.diff(pts,axis=0);ls=np.linalg.norm(directions,axis=1)
    require(np.all(np.isfinite(ls)) and np.all(ls>0),"zero derived width knot chord")
    directions/=ls[:,None];normals=np.column_stack((-directions[:,1],directions[:,0]))
    pieces=[]
    for i,(a,b) in enumerate(zip(pts,pts[1:])):
        n=normals[i];p=Polygon([a+n*w[i],b+n*w[i+1],b-n*w[i+1],a-n*w[i]])
        require(p.is_valid and p.area>0,"invalid exact derived width strip")
        pieces.append(p)
    indices=list(range(1,len(pts)-1))
    if closed:indices.append(0)
    for i in indices:
        ip=(i-1)%len(directions);it=i%len(directions);t,u=directions[ip],directions[it]
        z=O.cross(t,u)
        if abs(z)<1e-12:continue
        side=-1 if z>0 else 1;center=pts[i];a=center+side*w[i]*normals[ip];b=center+side*w[i]*normals[it]
        wedge=Polygon([center,a,b])
        if wedge.area>1e-14:pieces.append(wedge)
        mitre=O.line_intersection(a,t,b,u)
        if mitre is not None and np.linalg.norm(mitre-center)<=O.MITRE_RATIO*w[i]+1e-12:
            tip=Polygon([a,mitre,b])
            if tip.area>1e-14:pieces.append(tip)
    g=unary_union(pieces)
    require(g.is_valid and not g.is_empty,"invalid independent exact derived footprint union")
    return g

def audit_flattened_path(p):
    f=p["flattened"]
    fpoints=[dict(v,xy=xy(v["xy"])) for v in f["points"]]
    c=normalized_curve(p["curve"])
    validate_authored_segments(c)
    flatten=validate_flatten_vectorized(c,dict(f,points=fpoints))
    expected=reference_derived_footprint(fpoints,width_knots(p["width"]),c["closed"])
    actual=multipoly(p["footprint"]["regions"])
    require(abs(actual.area-p["footprint"]["area_m2"])<=O.area_tol(actual.area),"native footprint quantity mismatch")
    audit_triangles(actual,p["footprint"]["triangles"],("raw native path mesh",p["object_id"]))
    cov=P2.compare_coverage(expected,actual,("actual native path",p["object_id"]))
    require(actual.area>0,"empty path footprint",p["object_id"])
    return actual,LineString([v["xy"] for v in fpoints]),dict(coverage=cov,**flatten)

def audit_triangles(g,triangles,label):
    ts=P2.normalized_triangles(triangles,(0,0))
    require(bool(ts),"empty triangle mesh",label)
    overlap,overlap_sum,_=P2.overlap_max(ts)
    require(overlap<=TOL_AREA and overlap_sum<=TOL_AREA,"triangle overlap",label,overlap,overlap_sum)
    return P2.compare_coverage(g,unary_union(ts),label)

def audit_topology(snapshot,entrances,generated_ids):
    net=snapshot["network"]
    nodes={n["id"]:n for n in net["nodes"]}
    edges={e["id"]:e for e in net["edges"]}
    require(len(nodes)==len(net["nodes"]) and len(edges)==len(net["edges"]) and 0 not in nodes and 0 not in edges,
            "duplicate or zero native topology IDs")
    graph=collections.defaultdict(set)
    incident=collections.defaultdict(set)
    known={p["object_id"]:p for p in snapshot["paths"]}
    intervals=collections.defaultdict(list)
    for i,e in edges.items():
        a,b=e["a"],e["b"]
        obj=e["source_object_id"]
        require(a in nodes and b in nodes and a!=b and obj in known,"bad native topology edge",i)
        require(i in nodes[a]["incident"] and i in nodes[b]["incident"],"incident mismatch",i)
        incident[a].add(i);incident[b].add(i)
        require(e["segment_id"] in known[obj]["native_segment_ids"] and 0<=e["t0"]<e["t1"]<=1,"segment interval invalid",i)
        intervals[obj,e["segment_id"]].append((e["t0"],e["t1"]))
        if obj in generated_ids:
            graph[a].add(b);graph[b].add(a)
    for n, node in nodes.items():
        require(set(node["incident"])==incident[n],"extra incident IDs",n)
    for obj in generated_ids:
        for seg in known[obj]["native_segment_ids"]:
            s=sorted(intervals[obj,seg])
            require(s and abs(s[0][0])<1e-8 and abs(s[-1][1]-1)<1e-8 and all(abs(a[1]-b[0])<1e-8 for a,b in zip(s,s[1:])),
                    "generated segment param gap/overlap",obj,seg,s)
    # Entrance must correspond to a real generated topology node at exact
    # anchor position. A visually crossing but disconnected line cannot pass.
    terminal_sets=[]
    for t in entrances:
        target=Point(t["xy"])
        match={n for n in graph if Point(xy(nodes[n]["xy"])).distance(target)<=TOL_NODE}
        require(match,"required entrance not in generated native graph",t)
        terminal_sets.append(match)
    require(bool(terminal_sets),"no required anchors")
    def reachable(s):
        seen=set(s);queue=collections.deque(s)
        while queue:
            for v in graph[queue.popleft()]:
                if v not in seen:seen.add(v);queue.append(v)
        return seen
    # If multiple coincident IDs exist, they must not be treated as equivalent:
    # try actual distinct connectivity and ensure no disconnected geometry.
    valid=[reachable({start}) for start in terminal_sets[0]]
    valid=[s for s in valid if all(s&t for t in terminal_sets)]
    require(valid,"required terminals disconnected in real native topology",terminal_sets)
    main=max(valid,key=len)
    require(set(graph)==main,"orphan/disconnected generated topology",len(set(graph)-main))
    return {"generated_nodes":len(graph),"generated_edges":sum(len(x) for x in graph.values())//2,
            "reachable_entrances":len(terminal_sets),"branch_nodes":sum(len(v)>=3 for v in graph.values()),"components":1}

def audit_grade(lines,tin):
    """Grade along each exact flattened chord split by actual TIN faces.
    Slope (surface steepest gradient) is reported separately, never confused
    with longitudinal corridor grade.
    """
    arrays=[np.array(t,float) for t in tin]
    require(arrays and all(t.shape==(3,3) and np.isfinite(t).all() for t in arrays),"missing/invalid actual TIN")
    tris=[Polygon(t[:,:2]) for t in arrays]
    require(all(t.is_valid and t.area>0 for t in tris),"bad actual TIN face")
    cf=[np.linalg.solve(np.column_stack([t[:,:2],np.ones(3)]),t[:,2]) for t in arrays]
    st=STRtree(tris)
    max_grade=0.
    max_slope=0.
    covered=0.
    for line in lines:
        pts=list(line.coords)
        for p,q in zip(pts,pts[1:]):
            chord=LineString([p,q])
            sub=[]
            for i in st.query(chord,predicate="intersects"):
                z=chord.intersection(tris[i])
                pieces=[z] if z.geom_type=="LineString" else [x for x in getattr(z,"geoms",[]) if x.geom_type=="LineString"]
                for t in pieces:
                    if t.length<=1e-9:continue
                    a,b=np.array(t.coords[0]),np.array(t.coords[-1])
                    coeff=cf[i][:2]
                    grade=100*abs(float((b-a)@coeff))/t.length
                    max_grade=max(max_grade,grade)
                    max_slope=max(max_slope,math.degrees(math.atan(np.linalg.norm(coeff))))
                    sub.append(sorted((chord.project(Point(a)),chord.project(Point(b)))))
            # Verify coverage by projected intervals rather than exact GEOS
            # geometric equality of collinear float intersection pieces.
            missing=0.; end=0.
            for a,b in sorted(sub):
                if a>end:missing+=a-end
                end=max(end,b)
            missing+=max(0.,chord.length-end)
            require(missing<=1e-6,"terrain gap along generated corridor",p,q,missing)
            covered+=chord.length
    return {"max_longitudinal_grade_percent":max_grade,"max_surface_slope_deg":max_slope,"covered_chord_m":covered}

def audit(case,row,require_producer_metrics=True):
    """Audit accepted result. The diagnostic must export normalized actual data
    from PreparedComposition::preview_project and persisted object records.
    """
    require(not row.get("error"),"accepted row contains error")
    x=row["snapshot"]
    site=poly(case["site"])
    # Verify exact selected domain; do not rely on generator's site metadata.
    P2.compare_coverage(site,poly(row["input"]["boundary"]),"resolved site")
    raw=row["input"]["raw_input"]
    require(set(g["owner"] for g in raw["guides"])==set(case["guides"]),"resolved source guide IDs mismatch")
    for g in raw["guides"]:
        orig=next(p for p in case["existing_paths"] if p["id"]==g["owner"])
        curve=normalized_curve(g["curve"])
        expected=orig["points"]
        require(curve["start"]==expected[0] and all(v.get("Line",{}).get("end")==pt for v,pt in zip(curve["segments"],expected[1:])) and len(curve["segments"])==len(expected)-1,"resolved source guide differs from actual P0 native curve",g["owner"])
    require(raw["seed"]==row["seed"],"actual evaluation source seed differs")
    require(any(n["operator"].get("style")==row["recipe"] for n in raw["graph"]["nodes"] if n["operator"]["kind"]=="field"),"actual typed operator style differs")
    for expected in case["attractors"]:
        require(any(a["role"]=="attractor" and Point(xy(a["at"])).distance(Point(expected["xy"]))<=1e-9 for a in raw["anchors"]),"lost explicit attractor",expected)
    for expected in case["entrances"]:
        require(any(Point(t["xy"]).distance(Point(expected["xy"]))<=1e-9 for t in row["input"]["entrances"]),"lost source entrance",expected)
    # Actual exclusions must include independent explicitly authored masks and
    # protected existing paths (including selected guide path footprints).
    # All masks expected + clearance checked directly below in addition.
    excluded=multipoly(row["input"]["exclusions"])
    all_paths={}
    all_lines={}
    path_reports={}
    for p in x["paths"]:
        i=p["object_id"]
        require(i not in all_paths and i!=0,"duplicate path",i)
        g,l,r=audit_flattened_path(p)
        all_paths[i]=g; all_lines[i]=l; path_reports[i]=r
    generated=set(row["generated_path_ids"]); generated_zones=set(row["generated_zone_ids"])
    require(generated and generated<=all_paths.keys(),"blank or invalid generated paths")
    require(generated_zones,"blank generated zones")
    old_ids={p["id"] for p in case["existing_paths"]}
    require(not generated&old_ids and old_ids<=all_paths.keys(),"original path IDs lost/reused",old_ids,generated)
    for p in x["paths"]:
        if p["object_id"] in generated:
            require(all(case["path_width_m"]*.88-1e-9<=w<=case["path_width_m"]+1e-9 for _,w in width_knots(p["width"])),"actual width outside declared trunk/branch ratio",p["object_id"])
    path_geom=unary_union([all_paths[i] for i in generated])
    old_geom=unary_union([all_paths[i] for i in old_ids])
    require(old_geom.difference(excluded).area<=TOL_OUTSIDE,"existing protected curves missing from resolved exclusion geometry",old_geom.difference(excluded).area)
    require(path_geom.difference(site).area<=TOL_OUTSIDE,"generated raw path over site/hole",path_geom.difference(site).area)
    require(path_geom.distance(site.boundary)>=case["site_clearance_m"]-TOL_CLEARANCE,"generated path site clearance",path_geom.distance(site.boundary))
    require(path_geom.intersection(excluded).area<=TOL_AREA,"generated raw path overlaps resolved hard exclusion",path_geom.intersection(excluded).area)
    require(path_geom.distance(excluded)>=case["site_clearance_m"]-TOL_CLEARANCE,"generated raw path violates resolved setback",path_geom.distance(excluded))
    require(path_geom.intersection(old_geom).area<=TOL_AREA,"generated crosses protected native old path")
    require(path_geom.distance(old_geom)>=case["site_clearance_m"]-TOL_CLEARANCE,"generated crosses protected path setback")
    mask_min={}
    for m in case["masks"]:
        g=poly(m["region"])
        require(g.difference(excluded).area<=TOL_OUTSIDE,"required mask missing in resolved input",m["id"],g.difference(excluded).area)
        distance=path_geom.distance(g);mask_min[m["id"]]=distance
        require(path_geom.intersection(g).area<=TOL_AREA and distance>=m["clearance_m"]-TOL_CLEARANCE,
                "generated path violates independent source mask",m["id"],distance)
    # Native partition coverage and ownership. Old and new paths can't overlap
    # each other, generated branch joints may overlap in raw author strips.
    facepolys=[];byowner=collections.defaultdict(list);seen=set();max_membership_error=0.;omitted_membership_sum=0.
    for f in x["network"]["faces"]:
        id=f["id"];owner=f["owner_object_id"];src=set(f["source_objects"])
        require(id not in seen and id!=0 and owner in src and src<=all_paths.keys(),"bad face id/owner/source",id,owner,src)
        seen.add(id);g=poly(f["region"]);facepolys.append(g);byowner[owner].append(g)
        require(abs(g.area-f["area_m2"])<=O.area_tol(g.area),"face quantity mismatch",id,g.area,f["area_m2"])
        audit_triangles(g,f["triangles"],("face mesh",id))
        for srcid,raw_path in all_paths.items():
            error_area=g.difference(raw_path).area if srcid in src else g.intersection(raw_path).area
            max_membership_error=max(max_membership_error,error_area)
            if srcid not in src:omitted_membership_sum+=error_area
            require(error_area<=O.area_tol(g.area),"actual native face source membership differs",id,srcid,error_area)
    require(x["network"]["membership_residual_m2"]<=1e-4,"native declared residual exceeds precision budget")
    require(omitted_membership_sum<=1e-4,"actual GEOS omitted source memberships exceed precision aggregate bound",omitted_membership_sum)
    overlap,overlap_sum,_=P2.overlap_max(facepolys)
    require(overlap<=TOL_AREA and overlap_sum<=TOL_AREA,"canonical face overlaps",overlap,overlap_sum)
    owned_new=unary_union([p for owner,polys in byowner.items() if owner in generated for p in polys])
    newcov=P2.compare_coverage(path_geom,owned_new,"actual generated partition")
    require(abs(sum(p.area for p in facepolys)-x["network"]["area_m2"])<=O.area_tol(x["network"]["area_m2"]),"native network area mismatch")
    zones=[]
    zr={};zone_function_areas=collections.defaultdict(float);active_zone_distances=[]
    for r in x["regions"]:
        if r["object_id"] not in generated_zones:continue
        id=r["object_id"];g=poly(r["region"]);zones.append(g);zr[id]=g
        material=r["material"].get("name","")
        zone_function_areas[material]+=g.area
        if material in ("composition:recreation","composition:activity"):
            active_zone_distances.append(g.distance(path_geom))
        require(g.area>=case["zone_min_area_m2"]-TOL_AREA,"tiny generated zone",id,g.area)
        require(g.difference(site).area<=TOL_OUTSIDE,"generated zone outside site or hole",id)
        require(g.intersection(path_geom).area<=TOL_AREA and g.intersection(old_geom).area<=TOL_AREA,"generated zone overlaps actual path",id)
        require(g.intersection(excluded).area<=TOL_AREA,"generated zone inside resolved exclusion",id)
        require(abs(g.area-r["area_m2"])<=O.area_tol(g.area),"zone quantity mismatch",id)
        audit_triangles(g,r["triangles"],("generated zone mesh",id))
    require(set(zr)==generated_zones,"generated zones not canonical or duplicate IDs")
    zone_overlap,zone_overlap_sum,_=P2.overlap_max(zones)
    require(zone_overlap<=TOL_AREA and zone_overlap_sum<=TOL_AREA,"generated zone overlap",zone_overlap,zone_overlap_sum)
    zgeom=unary_union(zones)
    # Internal design subdivision edges only, not source outline, no-go
    # edges or route sides. Generated seam gaps are about 8cm; 15cm
    # removal margin prevents external edge noise counting as diversity.
    locked_edges=unary_union([site.boundary,excluded.boundary,path_geom.boundary]).buffer(.15,quad_segs=8)
    zone_boundary_poly=unary_union([z.boundary for z in zones]).difference(locked_edges).buffer(.25,quad_segs=8)
    for m in case["masks"]:
        g=poly(m["region"])
        require(zgeom.intersection(g).area<=TOL_AREA,"zone violates independent mask",m["id"])
    topology=audit_topology(x,case["entrances"],generated)
    metrics=row.get("result",{}).get("metrics")
    require(metrics is not None or not require_producer_metrics,"missing producer metrics")
    if metrics is not None:
        require(metrics["required_entrances"]==len(case["entrances"]) and metrics["reachable_entrances"]==len(case["entrances"]),"reported connectivity differs from exact native")
        require(abs(metrics["path_area_m2"]-path_geom.area)<=O.area_tol(path_geom.area),"reported path area differs from independent native")
        require(abs(metrics["zone_area_m2"]-zgeom.area)<=O.area_tol(zgeom.area),"reported zone area differs from independent native")
    grade=None
    if case["tin"]:
        grade=audit_grade([all_lines[i] for i in generated],row["input"]["terrain_triangles_xyz"])
        require(grade["max_longitudinal_grade_percent"]<=case["max_longitudinal_grade_percent"]+1e-5,"actual Tin grade exceeds hard bound",grade)
        if metrics is not None:require(metrics["grade_max"] is not None and abs(metrics["grade_max"]-grade["max_longitudinal_grade_percent"])<=1e-4,"reported longitudinal grade differs from independent TIN",metrics["grade_max"],grade)
    # Actual source persistence must independently be checked by caller from
    # saved JSON. This field is descriptive; no reliance on booleans here.
    footprint_metrics={"path_area_m2":path_geom.area,"zone_area_m2":zgeom.area,"available_area_m2":site.difference(excluded).area,
                       "unallocated_area_m2":site.difference(unary_union([excluded,path_geom,zgeom])).area,
                       "path_length_m":sum(all_lines[i].length for i in generated)}
    if metrics is not None:
        require(abs(metrics["unallocated_m2"]-footprint_metrics["unallocated_area_m2"])<=O.area_tol(footprint_metrics["available_area_m2"]),"unallocated area accounting differs from independent domain partition",metrics["unallocated_m2"],footprint_metrics)
        require(abs(metrics["path_length_m"]-footprint_metrics["path_length_m"])<=.001*len(generated)+1e-7,"reported path length differs from actual native centerline",metrics["path_length_m"],footprint_metrics["path_length_m"])
        if "max_attractor_distance_m" in metrics:
            nearest=max((path_geom.distance(Point(a["xy"])) for a in case["attractors"]),default=None)
            measured=metrics["max_attractor_distance_m"]
            require((nearest is None and measured is None) or (nearest is not None and measured is not None and abs(nearest-measured)<=.001),"actual attractor distance metric differs",nearest,measured)
            require(max(active_zone_distances,default=0.)<=1.201,"claimed activity/recreation area too far from actual generated path",max(active_zone_distances,default=0.))
    zone_areas=sorted(z.area for z in zones)
    curve_kinds=collections.Counter(k for p in x["paths"] if p["object_id"] in generated for s in normalized_curve(p["curve"])["segments"] for k in s)
    visual_diagnostics={"curve_segment_types":dict(curve_kinds),"zone_area_min_m2":min(zone_areas),"zone_area_median_m2":float(np.median(zone_areas)),
        "zone_area_max_m2":max(zone_areas),"largest_zone_fraction":max(zone_areas)/sum(zone_areas),"zone_circularity_median":float(np.median([4*math.pi*z.area/z.length**2 for z in zones])),
        "zone_function_areas_m2":dict(zone_function_areas),"activity_recreation_max_nearest_path_distance_m":max(active_zone_distances,default=None)}
    # Keep geometry for pairwise diversity; not a scalar metric alone.
    return {"footprint_metrics":footprint_metrics,"path_partition":newcov,"max_face_overlap":overlap,
            "max_zone_overlap":zone_overlap,"max_membership_error_m2":max_membership_error,"omitted_membership_sum_m2":omitted_membership_sum,
            "native_membership_residual_m2":x["network"]["membership_residual_m2"],"native_membership_residual_events":x["network"]["membership_residual_events"],"min_mask_clearance_m":min(mask_min.values(),default=None),
            "boundary_clearance_m":path_geom.distance(site.boundary),"topology":topology,"grade":grade,
            "generated_paths":len(generated),"generated_zones":len(zones),"visual_diagnostics":visual_diagnostics,"path_reports":path_reports,
            "poly":path_geom,"zone_poly":zgeom,"zone_boundary_poly":zone_boundary_poly,"zone_parts":zones}
