#!/usr/bin/env python3
"""Compare normalized native read-only diagnostic JSON to independent GEOS oracle."""
import argparse,json,math,sys,collections
from pathlib import Path
import numpy as np
from shapely.geometry import Polygon,Point,LineString,GeometryCollection
from shapely.ops import unary_union
from shapely import STRtree
import oracle as O

def point2(p):return [float(p['x']),float(p['y'])] if isinstance(p,dict) else list(map(float,p))
def region2(r):return {'outer':[point2(p) for p in r['outer']],'holes':[[point2(p) for p in h] for h in r.get('holes',[])]}
def native_poly(r,origin=(0,0)):
 o=np.asarray(origin);r=region2(r);p=Polygon(np.asarray(r['outer'])-o,[np.asarray(h)-o for h in r['holes']])
 assert p.is_valid and p.area>0,('invalid derived polygon',p.wkt[:240])
 return p
def read_regions(regions,origin=(0,0)):
 if isinstance(regions,dict):regions=regions['regions']
 return unary_union([native_poly(r,origin) for r in regions]) if regions else GeometryCollection()
def normalized_triangles(rows,origin):
 o=np.asarray(origin);out=[]
 for r in rows:
  arr=np.asarray([point2(p) for p in r],float)-o
  assert arr.shape==(3,2) and O.finite(arr),'invalid triangle coordinate'
  assert O.cross(arr[1]-arr[0],arr[2]-arr[0])>0,'nonpositive triangle signed area'
  out.append(Polygon(arr))
 return out

def overlap_max(gs):
 if not gs:return 0.,0.,0
 tree=STRtree(gs);a,b=tree.query(gs,predicate='intersects');sel=a<b
 overlaps=[gs[int(i)].intersection(gs[int(j)]).area for i,j in zip(a[sel],b[sel])]
 return max(overlaps,default=0),sum(overlaps),sum(v>O.TOL_PARTITION_OVERLAP for v in overlaps)

def compare_coverage(expected,actual,context):
 a=actual.area; e=expected.area; missing=expected.difference(actual).area; outside=actual.difference(expected).area; tol=O.area_tol(e)
 assert abs(a-e)<=tol,(context,'area delta',a-e,tol)
 assert missing <= max(1e-8,e*O.TOL_UNCOVERED_FRAC),(context,'uncovered residual',missing)
 assert outside<=O.TOL_OUTSIDE,(context,'outside',outside)
 assert missing+outside <= max(tol,2*O.TOL_OUTSIDE),(context,'symmetric difference',missing+outside)
 return {'area_reference':e,'area_native':a,'delta':a-e,'missing':missing,'outside':outside,'symdiff':missing+outside}

def validate_flatten(curve,flat):
 points=flat['points'];pos=np.array([point2(p['xy']) for p in points],float)
 st=np.array([float(p['station']) for p in points]);assert abs(st[0])<1e-12 and abs(st[-1]-1)<1e-12 and np.all(np.diff(st)>0)
 lens=np.linalg.norm(np.diff(pos,axis=0),axis=1);length=lens.sum();assert abs(length-flat['sampled_length_m'])<max(1e-7,length*1e-9)
 expected=np.r_[0,np.cumsum(lens)]/length;assert np.max(np.abs(expected-st))<1e-8
 assert flat['length_upper_m']>=length-1e-8 and flat['length_upper_m']-length<=.00100001
 if not curve:return {'length_native':length,'upper_minus_chord':flat['length_upper_m']-length}
 s=np.array(curve['start'],float);segments=[]
 for row in curve['segments']:
  kind,v=next(iter(row.items()));e=np.array(v['end'],float)
  if kind=='Arc':
   c=np.array(v['center']);r=np.linalg.norm(s-c);a=math.atan2(s[1]-c[1],s[0]-c[0]);sweep=v['sweep_rad'];f=lambda t,c=c,r=r,a=a,sweep=sweep:c+r*np.array([math.cos(a+sweep*t),math.sin(a+sweep*t)])
  elif kind=='Cubic':
   ctr=[s,np.array(v['c1']),np.array(v['c2']),e];f=lambda t,ctr=ctr:O.bezier(ctr,t)
  else:f=lambda t,s=s,e=e:s+(e-s)*t
  segments.append(f);s=e
 point_error=0.;chord_error=0.
 for p,v in zip(points,pos):
  seg=int(p['segment_index']);t=float(p['t']);assert 0<=seg<len(segments) and 0<=t<=1
  point_error=max(point_error,float(np.linalg.norm(segments[seg](t)-v)))
 for i,(p,q) in enumerate(zip(points,points[1:])):
  if p['segment_index']!=q['segment_index']:
   ss=int(q['segment_index']);t0=0.;t1=q['t'];assert abs(ss-p['segment_index'])<=1
  else:ss=int(p['segment_index']);t0=p['t'];t1=q['t']
  line=LineString(pos[i:i+2])
  for t in np.linspace(t0,t1,17):chord_error=max(chord_error,line.distance(Point(segments[ss](t))))
 assert point_error<=1e-7,('curve source param',point_error)
 assert chord_error<=O.TOL_CHORD+1e-8,('curve chord exceed',chord_error)
 return {'length_native':length,'upper_minus_chord':flat['length_upper_m']-length,'source_t_max_error_m':point_error,'actual_sampled_chord_deviation_m':chord_error}

def check_case(case,actual):
 origin=case.get('origin',(0,0));by={p['object_id']:p for p in actual['paths']};assert set(by)=={p['object_id'] for p in case['paths']}
 source_inputs=[]; per=[]
 for p in case['paths']:
  q=by[p['object_id']];f=q['flattened'];curve=case.get('curve') if len(case['paths'])==1 else None
  fpoints=[dict(r,xy=point2(r['xy'])) for r in f['points']]
  checks=validate_flatten(curve,dict(f,points=fpoints))
  if not curve:
   line=LineString(p['points'])
   assert all(line.distance(Point(r['xy']))<=1e-7 for r in fpoints)
   assert O.close(fpoints[0]['xy'],p['points'][0],1e-7) and O.close(fpoints[-1]['xy'],p['points'][-1],1e-7)
  pp=dict(p,flattened=fpoints)
  expected=O.ref_footprint(fpoints,p['width_knots'],origin,p.get('closed',False));got=read_regions(q['footprint']['regions'],origin)
  report=compare_coverage(expected,got,('path',p['object_id']))
  assert abs(q['footprint']['area_m2']-expected.area)<=O.area_tol(expected.area)
  tri=normalized_triangles(q['footprint']['triangles'],origin);m,s,n=overlap_max(tri);assert m<=O.TOL_PARTITION_OVERLAP and s<=O.TOL_PARTITION_OVERLAP
  assert abs(sum(g.area for g in tri)-got.area)<=O.area_tol(got.area)
  tc=compare_coverage(got,unary_union(tri),('path triangles',p['object_id']))
  per.append({'object_id':p['object_id'],'geometry':report,'triangles':tc,'triangle_pair_overlap':m,'flatten':checks});source_inputs.append(pp)
 site=O.poly_region(case['site'],origin) if case.get('site') else None
 source,own,expected=O.material_partition(source_inputs,site,origin)
 result={'case':case['name'],'paths':per}
 if 'network' in actual:
  n=actual['network'];faces=n['faces'];ids=set();byowner=collections.defaultdict(list);allfaces=[];alltri=[]
  for face in faces:
   id=face['id'];assert id!=0 and id not in ids;ids.add(id);owner=face['owner_object_id'];assert owner in own and owner in face['source_objects'];assert set(face['source_objects'])<=set(own)
   g=native_poly(face['region'],origin);allfaces.append(g);byowner[owner].append(g)
   if 'triangles' in face:
    t=normalized_triangles(face['triangles'],origin);compare_coverage(g,unary_union(t),('face triangles',id));alltri.extend(t)
  for id,g in own.items():compare_coverage(g,unary_union(byowner[id]),('material owner',id))
  m,s,n_bad=overlap_max(allfaces);assert m<=O.TOL_PARTITION_OVERLAP and s<=O.TOL_PARTITION_OVERLAP
  result['network']=compare_coverage(expected,unary_union(allfaces),'partition')
  result['network']['overlap_max']=m;result['network']['overlap_sum']=s
  if alltri:
   m,s,n_bad=overlap_max(alltri);assert m<=O.TOL_PARTITION_OVERLAP and s<=O.TOL_PARTITION_OVERLAP
   result['network']['mesh_count']=len(alltri);result['network']['mesh_coverage']=compare_coverage(expected,unary_union(alltri),'material partition mesh')
  if 'nodes' in n and 'edges' in n:
   nodes={node['id']:node for node in n['nodes']};edges={e['id']:e for e in n['edges']};assert len(nodes)==len(n['nodes']) and len(edges)==len(n['edges'])
   assert 0 not in nodes and 0 not in edges
   for eid,e in edges.items():
    assert e['a'] in nodes and e['b'] in nodes and eid in nodes[e['a']]['incident'] and eid in nodes[e['b']]['incident'];assert e['source_object_id'] in own
   if 'known_node_degrees' in case:
    degrees=sorted(len(set(v['incident'])) for v in nodes.values());assert degrees==case['known_node_degrees'],(case['name'],'node degrees',degrees)
   result['topology_counts']={'nodes':len(nodes),'edges':len(edges),'faces':len(ids)}
 return result

def check_terrain(case,actual):
 footprint=O.poly_region(case['footprint']);lift=float(actual['visual_lift_m']);tin=[np.asarray(t,float) for t in case['terrain_triangles_xyz']];tc=[Polygon(t[:,:2]) for t in tin];planes=[np.linalg.solve(np.column_stack([t[:,:2],np.ones(3)]),t[:,2]) for t in tin]
 tri=[];surface_area=0.;res=0.
 for t in actual['triangles_xyz']:
  v=np.asarray(t,float);assert v.shape==(3,3) and np.isfinite(v).all();g=Polygon(v[:,:2]);assert g.is_valid and g.area>0
  match=[]
  for p,coeff in zip(tc,planes):
   if g.difference(p).area<1e-8:
    z=np.column_stack([v[:,:2],np.ones(3)])@coeff
    match.append(float(np.max(abs(v[:,2]-lift-z))))
  assert match,('triangle crosses authoritative TIN face',t)
  e=min(match);res=max(res,e);assert e<=1e-5,('elevation',e)
  surface_area+=np.linalg.norm(np.cross(v[1]-v[0],v[2]-v[0]))/2;tri.append(g)
 result=compare_coverage(footprint,unary_union(tri),'terrain mesh XY')
 assert abs(surface_area-case['expected_surface_area_m2'])<=O.area_tol(case['expected_surface_area_m2'])
 m,s,n=overlap_max(tri);assert m<=O.TOL_PARTITION_OVERLAP and s<=O.TOL_PARTITION_OVERLAP
 return dict(case=case['name'],coverage=result,actual_surface_area_m2=surface_area,max_elevation_residual_m=res,mesh_triangles=len(tri))

def main():
 a=argparse.ArgumentParser();a.add_argument('--reference',type=Path,required=True);a.add_argument('--actual',type=Path,required=True);args=a.parse_args();ref=json.loads(args.reference.read_text());native=json.loads(args.actual.read_text());actual={x['case']:x for x in native['cases']};results=[]
 for case in ref['cases']:
  if case['name'] not in actual:results.append({'case':case['name'],'status':'NOT_RUN'});continue
  try:results.append(dict(check_case(case,actual[case['name']]),status='PASS'))
  except Exception as e:results.append({'case':case['name'],'status':'FAIL','error':str(e)})
 for case in ref['invalid_cases']:
  v=actual.get(case['name'])
  if v is None:status='NOT_RUN'
  else:status='PASS' if v.get('rejected') and v.get('error') else 'FAIL'
  results.append({'case':case['name'],'status':status})
 for case in ref['terrain_cases']:
  v=actual.get(case['name'])
  if v is None:results.append({'case':case['name'],'status':'NOT_RUN'});continue
  try:results.append(dict(check_terrain(case,v),status='PASS'))
  except Exception as e:results.append({'case':case['name'],'status':'FAIL','error':str(e)})
 counts=collections.Counter(r['status'] for r in results);print(json.dumps({'status':'PASS' if counts['FAIL']==counts['NOT_RUN']==0 else 'INCOMPLETE_OR_FAIL','counts':counts,'results':results},indent=2));sys.exit(1 if counts['FAIL'] else 2 if counts['NOT_RUN'] else 0)
if __name__=='__main__':main()
