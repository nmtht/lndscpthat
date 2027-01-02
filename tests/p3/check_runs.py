#!/usr/bin/env python3
"""Acceptance driver and independent persistence/determinism/diversity checks.

Consumes only actual p3_diagnostic output; no fake positive rows.
"""
import argparse
import collections
import hashlib
import json
import sys
from pathlib import Path

from check_geometry import audit, require, stable_json_digest, poly
from shapely.ops import unary_union
from shapely import STRtree

HERE=Path(__file__).resolve().parent

def read(p):
    return json.loads(p.read_text())

def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()

def invariant_equal(a,b,fields,label):
    for field in fields:
        require(a.get(field)==b.get(field),label,field)

def assert_preserved_source(source, prepared, case):
    require(prepared["schema_version"]==17, "wrong P3 schema",prepared["schema_version"])
    invariant_equal(source,prepared,["units","crs","frame","site"],"source fields rewritten")
    # Only A's explicit test hole edits the selected domain's original boundary.
    changed=[]
    if case["site_hole_added"]:
        changed=[str(dict(source["records"])[case["source_region_id"]]["surface"]["boundary"])]
    for i,e in source["entities"].items():
        if i not in changed:
            require(prepared["entities"].get(i)==e,"source entity altered",i)
    for i,r in source["records"]:
        require(dict(prepared["records"]).get(i)==r,"source record altered",i)
    receipt=prepared["geometry_v2"]["migration_receipt"]
    require(receipt["source_sha256"]==case["source_sha256"] and receipt["source_size_bytes"]==case["source_size_bytes"],"P2 receipt not preserved",receipt)

def assert_preserved_prepared(prepared,candidate):
    invariant_equal(prepared,candidate,["schema_version","units","crs","frame","site"],"prepared invariant changed")
    for i,e in prepared["entities"].items():
        require(candidate["entities"].get(i)==e,"existing native entity changed",i)
    records=dict(candidate["records"])
    for i,r in prepared["records"]:
        require(records.get(i)==r,"existing native record changed",i)
    ag=prepared["geometry_v2"];bg=candidate["geometry_v2"]
    invariant_equal(ag,bg,["migration_receipt","site_region","exclusions"],"canonical persistent source changed")
    for key in ["paths","regions"]:
        for i,r in ag[key].items():
            require(bg[key].get(i)==r,"existing canonical author changed",key,i)

def assert_saved(row,base,run_dir):
    path=run_dir / row["candidate_file"]
    require(path.is_file(),"candidate project file absent",str(path))
    candidate=read(path)
    if base.get("site"):
        require(row["input"]["raw_input"]["terrain"]==base["site"]["terrain"],"actual evaluator omitted or altered terrain samples/breaklines")
    assert_preserved_prepared(base,candidate)
    # Match actual persisted objects to snapshot IDs (not producer ID arrays).
    old=base["geometry_v2"];new=candidate["geometry_v2"]
    new_paths={int(i) for i in new["paths"]}-{int(i) for i in old["paths"]}
    new_regions={int(i) for i in new["regions"]}-{int(i) for i in old["regions"]}
    require(new_paths==set(row["generated_path_ids"]) and new_regions==set(row["generated_zone_ids"]),
            "actual persisted path/zone IDs differ from candidate export",new_paths,new_regions)
    for p in row["snapshot"]["paths"]:
        actual=new["paths"][str(p["object_id"])]
        require(actual["curve"]==p["curve"] and actual["width"]==p["width"] and actual["segment_ids"]==p["native_segment_ids"],"actual persisted path differs from native export",p["object_id"])
    for r in row["snapshot"]["regions"]:
        actual=new["regions"][str(r["object_id"])]
        require(actual["region"]==r["region"],"actual persisted region differs from native export",r["object_id"])
    return sha(path)

def diversity(cases,good):
    report={}
    def partition_change(a,b):
        # Weighted best IoU correspondence of actual unlabelled zone polygons,
        # symmetric to tolerate split/merge without rewarding recolor.
        def directed(x,y):
            index=STRtree(y);total=sum(g.area for g in x)
            return 1-sum(g.area*max((g.intersection(y[int(i)]).area/g.union(y[int(i)]).area
                                     for i in index.query(g,predicate="intersects")),default=0.) for g in x)/total
        return .5*(directed(a,b)+directed(b,a))
    for name in cases:
        rows=good[name]
        diffs={}
        for i,a in enumerate(rows):
            for j,b in enumerate(rows[:i]):
                p,q=a["poly"],b["poly"]
                route_ratio=p.symmetric_difference(q).area/min(p.area,q.area)
                u,v=a["zone_boundary_poly"],b["zone_boundary_poly"]
                boundary_ratio=u.symmetric_difference(v).area/min(u.area,v.area) if min(u.area,v.area)>1e-8 else float(max(u.area,v.area)>1e-8)
                # Only compute expensive zone matching when route criterion
                # does not already meet the independent threshold.
                allocation=partition_change(a["zone_parts"],b["zone_parts"]) if route_ratio<.05 and boundary_ratio>=.1 else None
                distinct=route_ratio>=.05 or (boundary_ratio>=.1 and allocation is not None and allocation>=.1)
                diffs[j,i]={"path_union_symdiff_ratio":route_ratio,"internal_zone_boundary_symdiff_ratio":boundary_ratio,
                            "zone_geometry_correspondence_loss":allocation,"distinct":distinct}
        clique=[]
        for i in range(len(rows)):
            for j in range(i):
                for k in range(j):
                    if len({rows[k]["recipe"],rows[j]["recipe"],rows[i]["recipe"]})==3 and all(diffs[a,b]["distinct"] for a,b in ((k,j),(k,i),(j,i))):
                        clique=[k,j,i];break
                if clique:break
            if clique:break
        samples=[{"seed":rows[i]["seed"],"recipe":rows[i]["recipe"]} for i in clique]
        selected=[dict(first=samples[a],second=samples[b],**diffs[clique[a],clique[b]]) for a,b in ((0,1),(0,2),(1,2))] if clique else []
        report[name]={"valid_count":len(rows),"materially_distinct_three":samples,"pairwise_selected":selected,
                      "min_path_symdiff_ratio":min((d["path_union_symdiff_ratio"] for d in diffs.values()),default=None),
                      "max_path_symdiff_ratio":max((d["path_union_symdiff_ratio"] for d in diffs.values()),default=None),
                      "min_zone_boundary_symdiff_ratio":min((d["internal_zone_boundary_symdiff_ratio"] for d in diffs.values()),default=None),
                      "max_zone_boundary_symdiff_ratio":max((d["internal_zone_boundary_symdiff_ratio"] for d in diffs.values()),default=None),
                      "status":"PASS" if clique else "FAIL"}
    return report

def semantic_model(obj):
    """Undo uses highwater IDs by design, so compare semantic author graph,
    not byte-equivalence of counters which intentionally never roll back.
    """
    v=json.loads(json.dumps(obj))
    v.pop("next_id",None)
    g=v.get("geometry_v2",{})
    g.pop("counters",None)
    # Topology IDs and lineage remain semantic; only monotonic allocators
    # ignored. Do not hide missing geometry/different graph.
    if isinstance(v.get("composition_v1"),dict):
        st=v["composition_v1"]
        st.pop("next_id",None)
        st.pop("next_variant_id",None)
        for rec in st.get("compositions",[]):
            for key in ("next_node","next_edge","next_anchor"):
                rec.pop(key,None)
    return v

def transactions(run_dir,report):
    """Compare separately persisted actual transaction witnesses, not booleans.
    Names/keys fixed at diagnostic adapter. All must exist for final acceptance.
    """
    tx=report.get("transactions")
    failures=report.get("transaction_errors",{})
    if not tx:
        return {"status":"FAIL" if failures else "NOT_RUN","error":"transaction snapshots missing","results":[{"case":case,"status":"FAIL","error":str(e)} for case,e in failures.items()]}
    result=[{"case":case,"status":"FAIL","error":str(e)} for case,e in failures.items()]
    for case,t in tx.items():
        try:
            before=read(run_dir/t["before"]);after=read(run_dir/t["after"])
            canceled=read(run_dir/t["canceled"]);stale_before=read(run_dir/t["stale_before"]);stale_after=read(run_dir/t["stale_after"])
            require(before==canceled,"preview/cancel project changed")
            require(stale_before==stale_after,"stale refusal changed project")
            require(semantic_model(before)==semantic_model(read(run_dir/t["undo"])),"one Undo did not restore exact semantic graph/geometry")
            require(semantic_model(after)==semantic_model(read(run_dir/t["redo"])),"one Redo differed from actual apply")
            require(after==read(run_dir/t["reopened"]),"save/reopen changed serialized project")
            state=after["composition_v1"]["compositions"]
            require(len(state)==1 and len(state[0]["variants"])==3,"A/B/C variant snapshots not persisted")
            variants={v["id"]:v for v in state[0]["variants"]}
            require(state[0]["active_variant"] in variants,"active variant missing")
            require(len({v["result_digest"] for v in variants.values()})==3,"stored alternatives identical")
            require(len({v["source_digest"] for v in variants.values()})==1,"stored alternatives different source revision")
            sv=variants[t["saved_alternative_id"]]
            sv_native=read(run_dir/t["saved_preview_file"])["geometry_v2"]
            actual_owners={stable_json_digest(k):i for k,i in t["saved_preview_owners"]}
            require(len(actual_owners)==len(sv["result"]["outputs"]),"saved alternative actual owner count mismatch")
            for proposed in sv["result"]["outputs"]:
                i=str(actual_owners[stable_json_digest(proposed["key"])]);geometry=proposed["geometry"]
                if geometry["kind"]=="path":
                    require(sv_native["paths"][i]["curve"]==geometry["curve"] and sv_native["paths"][i]["width"]==geometry["width"],"actual saved alternative path differs from frozen proposal",i)
                else:
                    require(sv_native["regions"][i]["region"]==geometry["region"],"actual saved alternative zone differs from frozen proposal",i)
            require(int(t["after_revision"])==int(t["before_revision"])+1,"apply not one revision")
            # Native pinned author snapshot before/after reseed.
            pin_before=read(run_dir/t["pin_before"]);pin_after=read(run_dir/t["pin_after"])
            obj=str(t["pinned_id"]);kind=t["pinned_kind"]
            require(pin_before["geometry_v2"][kind][obj]==pin_after["geometry_v2"][kind][obj],"pinned/manual canonical geometry changed",kind,obj)
            require(dict(pin_before["records"])[int(obj)]==dict(pin_after["records"])[int(obj)],"pinned/manual compatibility record changed")
            # At least one other generated entity remains or changes; no
            # successful no-op regeneration disguised as parameter update.
            require(semantic_model(pin_before)!=semantic_model(pin_after),"no-op reseed")
            manual_before=read(run_dir/t["manual_before"]);manual_after=read(run_dir/t["manual_after"])
            require(manual_before["geometry_v2"][kind][obj]==manual_after["geometry_v2"][kind][obj],"manual canonical material overwritten")
            require(manual_after["geometry_v2"][kind][obj]["material"]!=after["geometry_v2"][kind][obj]["material"],"no real material edit")
            old_region=after["geometry_v2"][kind][obj]["region"];edited_region=manual_after["geometry_v2"][kind][obj]["region"]
            require(len(edited_region["holes"])==len(old_region["holes"])+1,"actual manual region did not gain exactly one real hole")
            removed=poly(old_region).difference(poly(edited_region)).area
            require(.02<removed<8.,"manual geometry edit did not remove the intended genuine interior area",removed)
            require(poly(edited_region).difference(poly(old_region)).area<=1e-4,"manual geometry expanded outside old zone")
            require(dict(manual_before["records"])[int(obj)]==dict(manual_after["records"])[int(obj)],"manual record rewritten")
            for p in (pin_after,manual_after):
                v={v["id"]:v for v in p["composition_v1"]["compositions"][0]["variants"]}
                require(all(v.get(i)==old for i,old in variants.items()),"immutable original variant rewritten")
            local_before=read(run_dir/t["local_refusal_before"])
            require(local_before==read(run_dir/t["local_refusal_after"]),"failed local mask generated mutation")
            cutter=poly(local_before["geometry_v2"]["regions"][str(t["local_refusal_mask"])]["region"])
            crossed=poly(local_before["geometry_v2"]["regions"][str(t["local_refusal_crossed"])]["region"])
            part=cutter.intersection(crossed).area
            require(.01<part<crossed.area-.01,"negative test mask didn't partially overlap an actual author")
            require("локальную маску" in t["local_refusal_error"],"wrong error for partial crossing",t["local_refusal_error"])
            if case=="A":
                loc=t["local_positive"]
                base=read(run_dir/loc["base"]);first=read(run_dir/loc["first"]);second=read(run_dir/loc["second"])
                assert_preserved_prepared(base,first);assert_preserved_prepared(base,second)
                mask=poly(base["geometry_v2"]["regions"][str(loc["mask"])]["region"])
                for tag,doc in (("first",first),("second",second)):
                    g=doc["geometry_v2"];owners=set(loc[tag+"_owners"])
                    faces=[poly(f["region"]) for f in g["network"]["faces"] if f["owner_object_id"] in owners]
                    zones=[poly(r["region"]) for i,r in g["regions"].items() if int(i) in owners]
                    require(faces and zones,"positive local mask blank path/zone",tag)
                    require(unary_union([*faces,*zones]).difference(mask).area<=.001,"actual local generation outside mask",tag)
                require(semantic_model(first)!=semantic_model(second),"positive local reseed no-op")
            result.append({"case":case,"status":"PASS"})
        except Exception as e:
            result.append({"case":case,"status":"FAIL","error":str(e)})
    return {"status":"PASS" if result and all(r["status"]=="PASS" for r in result) else "FAIL","results":result}

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--reference",type=Path,default=HERE/"reference.json")
    p.add_argument("--actual",type=Path,required=True)
    p.add_argument("--p0",type=Path,default=HERE.parent/"p0")
    p.add_argument("--subset",action="store_true")
    args=p.parse_args()
    ref=read(args.reference);actual=read(args.actual);run_dir=args.actual.parent
    cases={c["name"]:c for c in ref["cases"]};bad={c["name"]:c for c in ref["infeasible_cases"]}
    seeds=ref["seeds"][:3] if args.subset else ref["seeds"]
    good=collections.defaultdict(list);same_seed=collections.defaultdict(list);results=[];base={};seen={}
    for name,c in {**cases,**bad}.items():
        try:
            source=args.p0/c["source"]
            require(sha(source)==c["source_sha256"] and source.stat().st_size==c["source_size_bytes"],"source bytes changed")
            b=read(run_dir/actual["prepared_files"][name])
            assert_preserved_source(read(source),b,c)
            v16_file=run_dir / f"{name}-v16.json"
            receipt=b["composition_v1"]["migration_receipt"]
            require(receipt["source_schema"]==16 and receipt["source_sha256"]==sha(v16_file) and receipt["source_size_bytes"]==v16_file.stat().st_size,"P3 migration receipt differs from exact v16 bytes")
            base[name]=b
        except Exception as e:
            results.append({"case":name,"status":"FAIL","error":"fixture: "+str(e)})
    row_source=(read(run_dir/x) for x in actual["run_files"]) if "run_files" in actual else iter(actual["runs"])
    for row in row_source:
        name=row["case"];seed=row["seed"];recipe=row["recipe"];kind=row.get("kind","baseline")
        label={"case":name,"seed":seed,"recipe":recipe,"kind":kind}
        c={**cases,**bad}.get(name)
        if c is None or name not in base:
            results.append(dict(label,status="FAIL",error="unknown/unprepared case"));continue
        key=(name,seed,recipe)
        # A rejected candidate counts only as explicit infeasible/budget, and
        # cannot impersonate accepted geometry. All error reasons retained.
        if row.get("error"):
            reason=row["error"]
            explicit_infeasible="Нет допустимого решения" in reason
            bounded_budget="предел вычислений" in reason
            status="EXPECTED_INFEASIBLE" if name in bad and explicit_infeasible else "REJECTED_INFEASIBLE" if name not in bad and explicit_infeasible else "REJECTED_BUDGET" if name not in bad and bounded_budget else "FAIL"
            if row.get("mutated") or row.get("candidate_file") or not reason:
                status="FAIL"
            results.append(dict(label,status=status,error=row["error"]))
            print(f"audit {name} {seed} {recipe} {kind} {status}",file=sys.stderr,flush=True)
            if kind=="baseline":
                seen[key]={"status":status,"error":row["error"]}
            continue
        try:
            require(name not in bad,"impossible barrier accepted")
            require(not row.get("mutated"),"preview changed current model")
            saved_sha=assert_saved(row,base[name],run_dir)
            m=audit(c,row)
            # Same-seed results must retain exact canonical normalized snapshot.
            digest=stable_json_digest({"snapshot":row["snapshot"],"generated_path_ids":row["generated_path_ids"],"generated_zone_ids":row["generated_zone_ids"],"input":row["input"]})
            if kind=="recipe_compare":
                same_seed[name].append(dict(m,seed=seed,recipe=recipe))
            elif kind=="repeat":
                require(key in seen and seen[key].get("digest")==digest,"determinism failure",key,digest,seen.get(key))
            elif key in seen:
                raise AssertionError(("duplicate baseline job",key))
            else:
                seen[key]={"status":"PASS","digest":digest}
                good[name].append(dict(m,seed=seed,recipe=recipe))
                if seed==ref["preview_seed"]:same_seed[name].append(dict(m,seed=seed,recipe=recipe))
            # Report actual measurements, not Rust metrics flags.
            results.append(dict(label,status="PASS",actual_snapshot_digest=digest,candidate_sha256=saved_sha,
                                wall_ms=row.get("wall_ms"),phase_ms=row.get("phase_ms"),**{k:v for k,v in m.items() if k not in ("poly","zone_poly","zone_boundary_poly","zone_parts","path_reports")}))
            print(f"audit {name} {seed} {recipe} {kind} PASS",file=sys.stderr,flush=True)
        except Exception as e:
            results.append(dict(label,status="FAIL",error=str(e)))
            print(f"audit {name} {seed} {recipe} {kind} FAIL: {e}",file=sys.stderr,flush=True)
            if kind=="baseline":
                seen[key]={"status":"FAIL"}
    for name in cases:
        for seed in seeds:
            require_recipe = [r for (n,s,r),v in seen.items() if n==name and s==seed]
            if len(require_recipe)!=1:
                results.append({"case":name,"seed":seed,"status":"NOT_RUN" if not require_recipe else "FAIL","error":"expected exactly one baseline recipe job"})
        if not any(r["case"]==name and r.get("kind")=="repeat" and r["status"]=="PASS" for r in results):
            results.append({"case":name,"status":"NOT_RUN","error":"actual repeat not verified"})
    for name in bad:
        if not any(r["case"]==name and r["status"]=="EXPECTED_INFEASIBLE" for r in results):
            results.append({"case":name,"status":"FAIL","error":"impossible fixture not explicitly refused"})
    d=diversity(cases,good)
    same_seed_d=diversity(cases,same_seed)
    tr=transactions(run_dir,actual)
    counts=collections.Counter(r["status"] for r in results)
    final=(actual.get("complete",True) and counts["FAIL"]==counts["NOT_RUN"]==0 and all(v["status"]=="PASS" for v in d.values()) and all(v["status"]=="PASS" for v in same_seed_d.values()) and tr["status"]=="PASS")
    rate={}
    for name in cases:
        rows=[r for r in results if r.get("case")==name and r.get("kind")=="baseline"]
        statuses=collections.Counter(r["status"] for r in rows)
        rate[name]={"baseline_jobs":len(rows),"accepted":statuses["PASS"],"accepted_fraction":statuses["PASS"]/len(seeds),"statuses":statuses,
                    "note":"Continuously feasible frozen source fixture; explicit recipe refusals are bounded limitations, not positive passes."}
    out={"status":"PASS" if final else "INCOMPLETE_OR_FAIL","counts":counts,"results":results,"acceptance_rate":rate,"diversity":d,"same_seed_recipe_diversity":same_seed_d,"transactions":tr,
         "note":"REJECTED_INFEASIBLE/BUDGET are explicit bounded diagnostic outcomes, not successes; other unexpected errors fail; visual review separate."}
    print(json.dumps(out,indent=2,allow_nan=False))
    return 0 if final else 1

if __name__=="__main__":
    sys.exit(main())
