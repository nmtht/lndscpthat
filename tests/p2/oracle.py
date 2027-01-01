#!/usr/bin/env python3
"""Independent P2 GEOS oracle, not the Rust geometry kernel/renderer.
Prep only, exact contract e235ce8a. Source fixtures are read-only.
Requires Python 3 + Shapely 2.1 / numpy; no external I/O.
"""
import argparse, collections, hashlib, json, math, sys
from pathlib import Path
import numpy as np
import shapely as S
from shapely.geometry import Polygon, LineString, Point, MultiPolygon, GeometryCollection, mapping, shape
from shapely.ops import unary_union
EPS_AUTHOR=.001
MITRE_RATIO=2.0
TOL_ABS=1e-4;TOL_REL=1e-6;TOL_PARTITION_OVERLAP=1e-4;TOL_UNCOVERED_FRAC=1e-4;TOL_OUTSIDE=1e-3;TOL_CHORD=.0005
ROOT=Path(__file__).parent
P0=ROOT.parent/'p0'
CONTRACT_SHA='e235ce8a8074b6c6a343ece6ccd85e4e489db5a44ef310b907d9c774b7de652a'
class Invalid(ValueError): pass
def finite(p):return np.isfinite(np.asarray(p,dtype=float)).all()
def close(a,b,tol=EPS_AUTHOR):return math.dist(a,b)<tol
def v2(v):
 a=np.asarray(v,dtype=float)
 if a.shape!=(2,) or not finite(a):raise Invalid('coordinate: finite 2D expected')
 return a
def area_tol(reference):return max(TOL_REL*abs(reference),TOL_ABS)
def poly_region(region,origin=(0,0)):
 o=np.asarray(origin);outer=[v2(p)-o for p in region['outer']];holes=[[v2(p)-o for p in r] for r in region.get('holes',[])]
 for r in [outer,*holes]:
  if len(r)<3 or any(close(x,y) for x,y in zip(r,r[1:]+r[:1])):raise Invalid('invalid/short/duplicate region edge')
  if not Polygon(r).is_valid or Polygon(r).area<EPS_AUTHOR**2:raise Invalid('invalid or degenerate ring')
 P=Polygon(outer)
 H=[Polygon(h) for h in holes]
 for i,h in enumerate(H):
  if not P.contains(h) or P.boundary.distance(h)<=0:raise Invalid('hole touches/crosses outer ring')
  if any(h.intersects(other) for other in H[:i]):raise Invalid('holes overlap or touch')
 g=Polygon(outer,holes)
 if not g.is_valid:raise Invalid('invalid region')
 return g
def check_width(k):
 if len(k)<2 or not finite(k):raise Invalid('width profile finite >=2 knots')
 if k[0][0]!=0 or k[-1][0]!=1 or any(b[0]<=a[0] for a,b in zip(k,k[1:])):raise Invalid('width knots require strict 0..1')
 if any(w<=0 or w>1000 for s,w in k):raise Invalid('width not positive/bounded')
 return np.array(k,float)
def cross(a,b):return float(a[0]*b[1]-a[1]*b[0])
def normalize(a):
 l=np.linalg.norm(a)
 if l<EPS_AUTHOR:raise Invalid('short/duplicate line segment')
 return a/l
def line_intersection(a,t,b,u):
 z=cross(t,u)
 if abs(z)<1e-12:return None
 return a+t*cross(b-a,u)/z
def ref_footprint(flattened,knots,origin=(0,0),closed=False):
 """GEOS union of author segment trapezoids and explicit corner wedges.
 Prep policy: width linearly interpolated in cumulative chord station; join
 miter intersection of tangent offsets at common width (A final policy pending).
 True bevel beyond ratio2 rather than GEOS clipped-miter behavior.
 The caller may pass authoritative station values from verified flattening;
 these are validated monotone and used for knots; otherwise cumulative lengths.
 """
 k=check_width(knots);o=np.asarray(origin)
 with_station=isinstance(flattened[0],dict)
 xy=np.array([v2(p['xy'] if with_station else p)-o for p in flattened])
 if len(xy)<2:raise Invalid('path needs >=2 points')
 if closed:
  if len(xy)<4 or not close(xy[0],xy[-1]):raise Invalid('closed endpoint mismatch')
  if abs(k[0,1]-k[-1,1])>1e-12:raise Invalid('closed width seam mismatch')
 elif close(xy[0],xy[-1]) and len(xy)>2:
  # Source closed flag must govern intent. Exact repeated endpoint open path
  # retained only if explicitly modeled as open; P0 legacy infers closed.
  pass
 lengths=np.linalg.norm(np.diff(xy,axis=0),axis=1)
 if np.min(lengths)<EPS_AUTHOR:raise Invalid('path has short/duplicate segment')
 stations=np.asarray([p['station'] for p in flattened],float) if with_station else np.r_[0,np.cumsum(lengths)]/sum(lengths)
 if not finite(stations) or abs(stations[0])>1e-12 or abs(stations[-1]-1)>1e-12 or np.any(np.diff(stations)<=0):raise Invalid('invalid flatten station')
 # Split at interior width knots before making segment strips; no extra
 # author control IDs or topology nodes for width-only splits.
 points=[xy[0]]
 st=[stations[0]]
 for i in range(len(xy)-1):
  for sk in k[:,0]:
   if stations[i]+1e-12<sk<stations[i+1]-1e-12:
    f=(sk-stations[i])/(stations[i+1]-stations[i]);points.append(xy[i]+f*(xy[i+1]-xy[i]));st.append(sk)
  points.append(xy[i+1]);st.append(stations[i+1])
 points=np.array(points);w=np.interp(st,k[:,0],k[:,1])/2
 directions=np.diff(points,axis=0);direction_lengths=np.linalg.norm(directions,axis=1)
 directions/=direction_lengths[:,None]; normals=np.column_stack((-directions[:,1],directions[:,0]))
 pieces=[]
 for i,(a,b) in enumerate(zip(points,points[1:])):
  n=normals[i];p=Polygon([a+n*w[i],b+n*w[i+1],b-n*w[i+1],a-n*w[i]])
  if not p.is_valid or p.area<=0:raise Invalid('invalid tapered strip')
  pieces.append(p)
 indices=list(range(1,len(points)-1))
 if closed:indices.append(0)
 for i in indices:
  ip=(i-1)%len(directions);it=i%len(directions);t,u=directions[ip],directions[it]
  z=cross(t,u);dot=float(t@u)
  if abs(z)<1e-12:
   if dot<0:pass # exact reversal: retraced butt strips, no nonzero join
   continue
  side=-1 if z>0 else 1;center=points[i];a=center+side*w[i]*normals[ip];b=center+side*w[i]*normals[it]
  wedge=Polygon([center,a,b]);
  if wedge.area>1e-14:pieces.append(wedge)
  m=line_intersection(a,t,b,u)
  if m is not None and np.linalg.norm(m-center)<=MITRE_RATIO*w[i]+1e-12:
   tip=Polygon([a,m,b])
   if tip.area>1e-14:pieces.append(tip)
 result=unary_union(pieces)
 if not result.is_valid or result.is_empty:raise Invalid('invalid union')
 return result
def material_partition(paths,site=None,origin=(0,0)):
 """Highest priority first, stable owner lower ID on ties (pending confirmation).
 Geometric source membership remains multi-valued at intersections.
 """
 source={}
 for p in paths:
  flat=p.get('flattened',p.get('points'));g=ref_footprint(flat,p['width_knots'],origin,p.get('closed',False));source[p['object_id']]=g.intersection(site) if site is not None else g
 claimed=GeometryCollection();owned={}
 for p in sorted(paths,key=lambda r:(-r['priority'],r['object_id'])):
  id=p['object_id'];owned[id]=source[id].difference(claimed);claimed=claimed.union(source[id])
 union=unary_union(list(source.values()))
 return source,owned,union
def features(g,origin=(0,0)):
 if g.is_empty:return []
 polys=[g] if g.geom_type=='Polygon' else list(g.geoms) if g.geom_type=='MultiPolygon' else [q for q in g.geoms if q.geom_type=='Polygon']
 result=[]
 for p in polys:
  def coords(r):return [[float(x+origin[0]),float(y+origin[1])] for x,y in list(r.coords)[:-1]]
  result.append({'outer':coords(p.exterior),'holes':[coords(h) for h in p.interiors]})
 return result
def path(id,pts,width,priority=0,material='neutral',closed=False):
 return dict(object_id=id,axis_id=id+1000,points=pts,width_knots=[[0,width],[1,width]] if isinstance(width,(int,float)) else width,priority=priority,material=material,closed=closed)
def region(outer,holes=None):return {'outer':outer,'holes':holes or []}
def bezier(c,t):
 a,b,d,e=np.array(c);return (1-t)**3*a+3*(1-t)**2*t*b+3*(1-t)*t*t*d+t**3*e
def arc_points(center,r,start,sweep,epsilon=TOL_CHORD):
 n=max(1,math.ceil(abs(sweep)/(2*math.acos(1-epsilon/r))))
 return [[center[0]+r*math.cos(start+sweep*i/n),center[1]+r*math.sin(start+sweep*i/n)] for i in range(n+1)]
def cubic_flat(c,epsilon=TOL_CHORD):
 """Independent conservative de Casteljau bound from distance of control points to chord segment."""
 def recur(p,t0,t1,depth):
  if depth>40:raise Invalid('cubic sample budget')
  a,b,d,e=p;line=LineString([a,e]);err=max(line.distance(Point(b)),line.distance(Point(d)))
  if err<=epsilon:return [(a,t0),(e,t1)]
  u=(a+b)/2;v=(b+d)/2;w=(d+e)/2;x=(u+v)/2;y=(v+w)/2;z=(x+y)/2;m=(t0+t1)/2
  return recur([a,u,x,z],t0,m,depth+1)[:-1]+recur([z,y,w,e],m,t1,depth+1)
 return recur(list(np.array(c,float)),0,1,0)
def prepare_cases():
 square=region([[-5,-5],[5,-5],[5,5],[-5,5]],[[[-1,-1],[-1,1],[1,1],[1,-1]]])
 X=[path(10,[[-5,0],[5,0]],2,1,'gravel'),path(20,[[0,-5],[0,5]],2,2,'stone')]
 T=[path(10,[[-5,0],[5,0]],2),path(20,[[0,0],[0,5]],2)]
 Y=[path(10,[[0,0],[10,0]],2),path(20,[[0,0],[-5,5*math.sqrt(3)]],3),path(30,[[0,0],[-5,-5*math.sqrt(3)]],4)]
 cases=[
 {'name':'X-two-materials','paths':X,'known_area':36,'known_prepartition_overlap':4,'known_node_degrees':[1,1,1,1,4],'known_owner_area':{'10':16,'20':20}},
 {'name':'X-tie-lower-ID','paths':[dict(p,priority=0) for p in X],'known_area':36,'known_owner_area':{'10':20,'20':16}},
 {'name':'T-endpoint-on-segment','paths':T,'known_area':28,'known_prepartition_overlap':2,'known_node_degrees':[1,1,1,3]},
 {'name':'Y-unequal-width','paths':Y,'known_node_degrees':[1,1,1,3]},
 {'name':'loop-with-hole','paths':[path(10,[[0,0],[10,0],[10,10],[0,10],[0,0]],2,closed=True)],'known_area':80,'known_holes':1},
 {'name':'right-angle-true-miter','paths':[path(10,[[0,0],[10,0],[10,10]],2)],'known_area':40},
 {'name':'acute-turn-bevel','paths':[path(10,[[0,0],[10,0],[2,2]],2)],'policy':'true bevel, not GEOS limit-clipped mitre'},
 {'name':'U-tight-self-union','paths':[path(10,[[0,0],[0,8],[1,8],[1,0]],3)]},
 {'name':'exact-reversal-retraced-strip','paths':[path(10,[[0,0],[10,0],[0,0]],2)],'known_area':20},
 {'name':'collinear-overlap','paths':[path(10,[[0,0],[10,0]],2),path(20,[[5,0],[15,0]],2)],'known_area':30,'known_prepartition_overlap':10,'topology':'shared memberships or diagnostic per contract, never double area'},
 {'name':'tangent-touch','paths':[path(10,[[0,0],[10,0]],2),path(20,[[10,2],[20,2]],2)],'known_area':40,'known_prepartition_overlap':0},
 {'name':'variable-width-straight','paths':[path(10,[[0,0],[10,0]],[[0,2],[.25,6],[1,2]])],'known_area':40},
 {'name':'variable-width-turn','paths':[path(10,[[0,0],[10,0],[10,10]],[[0,2],[.3,4],[.7,3],[1,2]])],'policy':'A frozen tangent-width join'},
 {'name':'explicit-site-hole','paths':[path(10,[[-7,0],[7,0]],2)],'site':square,'known_area':16,'known_components':2,'expected_author_axis_unchanged':True},
 {'name':'concave-site-hole','paths':[path(10,[[-2,5],[15,5]],2),path(20,[[2,-2],[2,15]],2)],'site':region([[0,0],[12,0],[12,12],[7,12],[7,7],[0,7]],[[[3,2],[3,4],[5,4],[5,2]]])},
 ]
 for size in (10,30,300):
  for org in ((0,0),(500000,6000000)):
   s=size/10;p=[dict(r,points=[[org[0]+v[0]*s,org[1]+v[1]*s] for v in r['points']],width_knots=[[t,w*s] for t,w in r['width_knots']]) for r in X]
   cases.append({'name':f'X-{size}m-origin-{org[0]}-{org[1]}','origin':org,'paths':p,'known_area':36*s*s,'known_prepartition_overlap':4*s*s})
 # Genuine project-scale case: 300m extent, realistic 2m and 5m widths,
 # separate from the scaled pure-kernel width60 case outside Project limits.
 for org in ((0,0),(500000,6000000)):
  ox,oy=org
  p=[path(10,[[ox-150,oy],[ox+150,oy]],2,1,'gravel'),path(20,[[ox,oy-150],[ox,oy+150]],5,2,'stone')]
  cases.append({'name':f'X-300m-project-realistic-width-origin-{ox}-{oy}','origin':org,'paths':p,'known_area':2090,'known_prepartition_overlap':10,'known_node_degrees':[1,1,1,1,4],'known_owner_area':{'10':590,'20':1500}})
 pts=arc_points((0,0),10,0,math.pi/2);cases.append({'name':'analytic-quarter-arc','paths':[path(10,pts,2)],'curve':{'start':[10,0],'segments':[{'Arc':{'center':[0,0],'sweep_rad':math.pi/2,'end':[0,10]}}]},'analytic_length_m':5*math.pi,'analytic_ribbon_area_m2':10*math.pi,'curve_sagitta_m':10*(1-math.cos(math.pi/4/(len(pts)-1)))})
 C=[[0,0],[3,8],[8,-5],[12,3]];f=cubic_flat(C);pts=[p.tolist() for p,t in f];cases.append({'name':'analytic-cubic','paths':[path(10,pts,2)],'curve':{'start':C[0],'segments':[{'Cubic':{'c1':C[1],'c2':C[2],'end':C[3]}}]},'reference_t':[t for p,t in f],'analytic_description':'independent cubic de Casteljau bound; compare actual flattened t/xy separately'})
 invalid=[
 {'name':'duplicate-point','paths':[path(10,[[0,0],[0,0],[10,0]],2)]},
 {'name':'short-edge-0.5mm','paths':[path(10,[[0,0],[.0005,0],[10,0]],2)]},
 {'name':'negative-width','paths':[path(10,[[0,0],[10,0]],-2)]},
 {'name':'unordered-width-knots','paths':[path(10,[[0,0],[10,0]],[[0,2],[.7,4],[.5,2],[1,2]])]},
 {'name':'closed-width-seam-mismatch','paths':[path(10,[[0,0],[10,0],[10,10],[0,10],[0,0]],[[0,2],[1,3]],closed=True)]},
 {'name':'open-end-closed-flag','paths':[path(10,[[0,0],[10,0],[10,10],[0,10]],2,closed=True)]},
 {'name':'self-crossing-region','site':region([[0,0],[10,10],[0,10],[10,0]]),'paths':[]},
 {'name':'outer-touching-hole','site':region([[0,0],[10,0],[10,10],[0,10]],[[[0,2],[3,2],[3,4],[0,4]]]),'paths':[]},
 {'name':'touching-holes','site':region([[0,0],[10,0],[10,10],[0,10]],[[[1,1],[3,1],[3,3],[1,3]],[[3,3],[5,3],[5,5],[3,5]]]),'paths':[]},
 ]
 return cases,invalid
def terrain_cases():
 def xyz(x,y,z):return [x,y,z]
 def tri(a,b,c,fn):return [xyz(*p,fn(*p)) for p in (a,b,c)]
 cases=[]
 # Uniform planes on rectangular site, then a slope crease at x=0. All model
 # quantities report XY area; 3D surface area is a separate diagnostic.
 for name,f in [('flat',lambda x,y:100.),('sloped',lambda x,y:100.+.1*x+.2*y)]:
  triangles=[tri((-5,-5),(5,-5),(5,5),f),tri((-5,-5),(5,5),(-5,5),f)]
  factor=1. if name=='flat' else math.sqrt(1+.1**2+.2**2)
  cases.append({'name':name,'footprint':region([[-4,-1],[4,-1],[4,1],[-4,1]]),'terrain_triangles_xyz':triangles,'expected_xy_area_m2':16.,'expected_surface_area_m2':16*factor,'lift_m':'renderer explicit documented constant only'})
 left=lambda x,y:100.+.1*x+.2*y;right=lambda x,y:100.+.4*x+.2*y
 triangles=[tri((-5,-5),(0,-5),(0,5),left),tri((-5,-5),(0,5),(-5,5),left),tri((0,-5),(5,-5),(5,5),right),tri((0,-5),(5,5),(0,5),right)]
 cases.append({'name':'piecewise-linear-TIN-crease','footprint':region([[-4,-1],[4,-1],[4,1],[-4,1]]),'terrain_triangles_xyz':triangles,'expected_xy_area_m2':16.,'expected_surface_area_m2':8*math.sqrt(1+.1**2+.2**2)+8*math.sqrt(1+.4**2+.2**2),'crosses_crease_at_x':0,'lift_m':'renderer explicit documented constant only'})
 return cases
def p0_reference():
 baseline={r['name']:r for r in json.loads((P0/'baseline-model.json').read_text())['projects']};out=[]
 for file in sorted(P0.glob('P0-*.json')):
  d=json.loads(file.read_text());paths=[];g=[];rows=[]
  old=baseline[file.name]['path_coverage']
  for id,r in d['records']:
   if r['kind']!='concept_path':continue
   p=r['path'];pts=[[v['x'],v['y']] for v in d['entities'][str(p['axis'])]['shape']['vertices']]
   pathrow=path(id,pts,p['width_m'],closed=(len(pts)>=4 and pts[0]==pts[-1]));pathrow['axis_id']=p['axis'];paths.append(pathrow)
   # Independent GEOS closed loop/butt cap; P0 mitre_limit 2 reproduces
   # baseline for these fixtures; no renderer triangle/self-comparison.
   footprint=LineString(pts).buffer(p['width_m']/2,cap_style='flat',join_style='mitre',mitre_limit=2)
   a=next(x['area_m2'] for x in old['individual_paths'] if x['id']==id)
   assert abs(footprint.area-a)<=area_tol(a);rows.append({'record_id':id,'axis_id':p['axis'],'source_width_m':p['width_m'],'GEOS_area':footprint.area,'P0_reported_area':a,'delta_m2':footprint.area-a});g.append(footprint)
  s=sum(p.area for p in g);u=unary_union(g).area;delta=s-u-old['duplicated_coverage_m2'];assert abs(delta)<=area_tol(old['duplicated_coverage_m2'])
  _,owned,new_union=material_partition(paths)
  assert abs(new_union.area-u)<=area_tol(u)
  # Legacy B and C separate exclusion surfaces remain separate; no inferred clip.
  out.append({'name':file.name,'source_sha256':hashlib.sha256(file.read_bytes()).hexdigest(),'wire_schema':d['schema_version'],'source_record_count':len(d['records']),'source_entity_count':len(d['entities']),'legacy_source_record_ids':[id for id,r in d['records']],'source_axis_ids':[p['axis_id'] for p in paths],'paths':rows,'GEOS_sum':s,'GEOS_union':u,'GEOS_overlap':s-u,'P0_overlap':old['duplicated_coverage_m2'],'delta_m2':delta,'P2_proposed_unclipped_union':new_union.area,'P2_proposed_disjoint_owned_area':sum(p.area for p in owned.values()),'legacy_surface_role':'do not infer holes/exclusion or site clip absent explicit assignment'})
 return out
def make_report():
 cases,invalid=prepare_cases();reports=[]
 for c in cases:
  o=c.get('origin',(0,0));site=poly_region(c['site'],o) if c.get('site') else None
  source,owned,union=material_partition(c['paths'],site,o)
  actual=union.area
  if 'known_area' in c:assert abs(actual-c['known_area'])<=area_tol(c['known_area']),(c['name'],actual,c['known_area'])
  overlap=sum(g.area for g in source.values())-actual
  if 'known_prepartition_overlap' in c:assert abs(overlap-c['known_prepartition_overlap'])<=TOL_ABS
  if 'known_owner_area' in c:
   for id,a in c['known_owner_area'].items():assert abs(owned[int(id)].area-a)<=area_tol(a)
  if 'known_holes' in c:assert sum(len(p['holes']) for p in features(union,o))==c['known_holes']
  if 'known_components' in c:assert len(features(union,o))==c['known_components']
  a=sum(p.area for p in owned.values());assert abs(a-actual)<=TOL_ABS
  r={**c,'reference_union_area_m2':actual,'reference_overlap_before_partition_m2':overlap,'reference_owner_area_m2':{str(k):p.area for k,p in owned.items()},'reference_union':features(union,o),'reference_owner_regions':{str(k):features(p,o) for k,p in owned.items()}}
  if 'analytic_length_m' in c:r['flattened_length_m']=LineString(c['paths'][0]['points']).length;r['curve_area_error_m2']=abs(actual-c['analytic_ribbon_area_m2'])
  reports.append(r)
 rejected=[]
 for c in invalid:
  try:
   site=poly_region(c['site']) if c.get('site') else None;material_partition(c['paths'],site)
  except Invalid as e:rejected.append({'name':c['name'],'rejected_by_oracle':str(e),'input':c})
  else:raise AssertionError(c['name'])
 return {'status':'PREP only; no P2 native outputs evaluated','contract_sha256':CONTRACT_SHA,'GEOS':S.geos_version_string,'Shapely':S.__version__,'python':sys.version,'tolerances':{'author_short_edge_m':EPS_AUTHOR,'chord_m':TOL_CHORD,'area_absolute_m2':TOL_ABS,'area_relative':TOL_REL,'partition_overlap_m2':TOL_PARTITION_OVERLAP,'uncovered_fraction':TOL_UNCOVERED_FRAC,'outside_m2':TOL_OUTSIDE},'provisional_semantics':['A frozen: normalized cumulative sampled chord arclength width knots and local tangent miter ratio≤2 otherwise true bevel','A frozen: exact reversal has no nonzero join; closed width seam requires equality','material priority higher wins, tie lower stable object ID pending B'],'p0':p0_reference(),'cases':reports,'invalid_cases':rejected,'terrain_cases':terrain_cases()}
if __name__=='__main__':print(json.dumps(make_report(),ensure_ascii=False,indent=2,allow_nan=False))
