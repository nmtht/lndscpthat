#!/usr/bin/env python3
"""Independent B-project diagnostic: topology, actual partition, migration/edit."""
import argparse,collections,hashlib,json,sys
from pathlib import Path
import numpy as np
from shapely.geometry import LineString,Point
from shapely.ops import unary_union
import oracle as O
import check_actual as A

def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def audit_network(c,x):
 assert x.get('exact_save_reopen',True)
 v=A.check_case(c,x);assert 'network' in v and 'topology_counts' in v
 origin=c.get('origin',(0,0));paths=[]
 for p,q in zip(sorted(c['paths'],key=lambda p:p['object_id']),sorted(x['paths'],key=lambda p:p['object_id'])):
  assert p['object_id']==q['object_id']
  paths.append(dict(p,flattened=[dict(f,xy=A.point2(f['xy'])) for f in q['flattened']['points']]))
 site=O.poly_region(c['site'],origin) if c.get('site') else None
 source,owner,union=O.material_partition(paths,site,origin)
 n=x['network'];assert abs(n['area_m2']-union.area)<=O.area_tol(union.area)
 # Independently validate true source membership, not just winning material.
 max_wrong=0.;area_sum=0.
 for f in n['faces']:
  p=A.native_poly(f['region'],origin);area_sum+=p.area
  assert abs(p.area-f['area_m2'])<=O.area_tol(p.area)
  for id,g in source.items():
   e=p.difference(g).area if id in f['source_objects'] else p.intersection(g).area
   max_wrong=max(max_wrong,e)
   assert e<=O.area_tol(p.area),(c['name'],'face membership mismatch',f['id'],id,e)
   if id in f['source_objects']:assert id in source
 assert abs(area_sum-union.area)<=O.area_tol(union.area)
 # Stable source segment edges cover each source segment param [0,1] exactly.
 intervals=collections.defaultdict(list);map_path={p['object_id']:p for p in x['paths']};nodes={d['id']:d for d in n['nodes']}
 for e in n['edges']:
  assert e['source_object_id'] in map_path and e['segment_id'] in map_path[e['source_object_id']]['native_segment_ids']
  assert 0<=e['t0']<e['t1']<=1;intervals[(e['source_object_id'],e['segment_id'])].append([e['t0'],e['t1']])
 for p in x['paths']:
  for sid in p['native_segment_ids']:
   ts=sorted(intervals[(p['object_id'],sid)]);assert ts and abs(ts[0][0])<1e-8 and abs(ts[-1][1]-1)<1e-8
   assert all(abs(q[1]-r[0])<1e-8 for q,r in zip(ts,ts[1:])),(c['name'],'source param gap/overlap',sid,ts)
 # No missed topological nodes for exact proper crossings or T endpoints of
 # straight source segments. Curved intersections checked to kernel chord
 # tolerance separately (actual flatten cannot be claimed analytic exact).
 if not c.get('curve'):
  allsegments=[(p['object_id'],LineString([a,b])) for p in c['paths'] for a,b in zip(p['points'],p['points'][1:])]
  for i,(id,a) in enumerate(allsegments):
   for j,(jd,b) in enumerate(allsegments[:i]):
    z=a.intersection(b)
    if z.geom_type!='Point' or z.is_empty:continue
    nearest=[node for node in nodes.values() if Point(A.point2(node['xy'])).distance(z)<=O.EPS_AUTHOR]
    assert nearest,(c['name'],'missing shared crossing',id,jd,z.wkt)
 v['max_face_membership_error_m2']=max_wrong
 return v

def migrated_case(row,src):
 d=json.loads(src.read_text());paths=[]
 for id,record in d['records']:
  if record['kind']!='concept_path':continue
  p=record['path'];vertices=[A.point2(v) for v in d['entities'][str(p['axis'])]['shape']['vertices']]
  paths.append(O.path(id,vertices,p['width_m'],closed=len(vertices)>=4 and vertices[0]==vertices[-1]))
  paths[-1]['axis_id']=p['axis']
 return {'name':row['name'],'paths':paths}
def audit_migration(row,actual,p0,save):
 src=p0/row['name'];assert sha(src)==row['source_sha256']
 c=migrated_case(row,src);v=audit_network(c,actual)
 checks=actual['checks'];assert checks and all(checks.values()),checks
 before=json.loads(src.read_text());after=json.loads((save/actual['saved_relative_path']).read_text())
 assert before['schema_version']==13 and after['schema_version']==16
 assert all(before[k]==after[k] for k in ('units','crs','frame','entities','records','site'))
 g=after['geometry_v2'];assert g['migration_receipt']['source_sha256']==sha(src);assert g['migration_receipt']['source_size_bytes']==src.stat().st_size
 assert g['exclusions']==[] and all(not item['region']['holes'] for item in g['regions'].values())
 assert {p['axis_id'] for p in g['paths'].values()}=={p['axis_id'] for p in c['paths']}
 assert {p['object_id'] for p in g['paths'].values()}=={p['object_id'] for p in c['paths']}
 assert sha(src)==row['source_sha256']
 new=dict(c,paths=[dict(p,width_knots=[[s,w+.5] for s,w in p['width_knots']]) if p['object_id']==min(q['object_id'] for q in c['paths']) else p for p in c['paths']])
 edit=audit_network(new,actual['width_edit_after']);v['width_edit']=edit
 v['source_sha256']=sha(src);v['new_sha256']=sha(save/actual['saved_relative_path']);v['history_checks']=checks
 return v

def main():
 a=argparse.ArgumentParser();a.add_argument('--reference',type=Path,required=True);a.add_argument('--actual',type=Path,required=True);a.add_argument('--p0',type=Path,required=True);a.add_argument('--saved-dir',type=Path,required=True);args=a.parse_args()
 ref=json.loads(args.reference.read_text());native=json.loads(args.actual.read_text());actual={x['case']:x for x in native['cases']};migrations={x['case']:x for x in native['migrations']};results=[]
 for c in ref['cases']:
  x=actual.get(c['name'])
  if x is None:res={'status':'NOT_RUN'}
  elif x.get('project_rejected'):
   # B author tool has explicit width bounds [0.5,20] and may reject
   # ambiguous collinearity; not a positive topology pass.
   reason=x.get('error','')
   expected_width_limit=any(w<.5 or w>20 for p in c['paths'] for _,w in p['width_knots'])
   expected_ambiguous=c['name'] in ('collinear-overlap','exact-reversal-retraced-strip')
   res={'status':'BOUNDED_UNSUPPORTED' if (expected_width_limit or expected_ambiguous) and reason else 'FAIL','error':reason,'width_bound':expected_width_limit,'ambiguity':expected_ambiguous}
  else:
   try:res=dict(audit_network(c,x),status='PASS')
   except Exception as e:res={'status':'FAIL','error':str(e)}
  results.append(dict(res,case=c['name']))
 for c in ref['invalid_cases']:
  x=actual.get(c['name']);results.append({'case':c['name'],'status':'PASS' if x and x.get('rejected') and x.get('error') else 'FAIL' if x else 'NOT_RUN','error':x.get('error') if x else None})
 for row in ref['p0']:
  x=migrations.get(row['name'])
  if x and 'error' not in x:
   try:res=dict(audit_migration(row,x,args.p0,args.saved_dir),status='PASS')
   except Exception as e:res={'status':'FAIL','error':str(e)}
  else:res={'status':'FAIL' if x else 'NOT_RUN','error':x.get('error') if x else None}
  results.append(dict(res,case=row['name']))
 counts=collections.Counter(r['status'] for r in results);print(json.dumps({'counts':counts,'results':results,'note':'BOUNDED_UNSUPPORTED is explicit project limit, not a positive topology pass.'},indent=2));sys.exit(1 if counts['FAIL'] else 2 if counts['NOT_RUN'] else 0)
if __name__=='__main__':main()
