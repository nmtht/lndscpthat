"""Comparator self-validation with deliberate error injection. NOT native evidence."""
import copy,json,math
from pathlib import Path
import numpy as np
import shapely as S
import oracle as O
import check_actual as A
from shapely.geometry import Polygon
from shapely.ops import unary_union

def triangles(g,o=(0,0)):
 rows=[]
 for p in ([g] if g.geom_type=='Polygon' else list(g.geoms)):
  for t in S.constrained_delaunay_triangles(p).geoms:
   a=list(S.orient_polygons(t).exterior.coords)[:3]
   rows.append([[float(x+o[0]),float(y+o[1])] for x,y in a])
 return rows
def synthetic_actual(c):
 o=c.get('origin',(0,0));paths=[]
 for p in c['paths']:
  xy=np.asarray(p['points'],float);lengths=np.linalg.norm(np.diff(xy,axis=0),axis=1);length=lengths.sum();stations=np.r_[0,np.cumsum(lengths)]/length
  fs=[{'xy':x.tolist(),'station':float(s),'segment_index':max(0,min(i,len(xy)-2)),'t':0. if i<len(xy)-1 else 1.} for i,(x,s) in enumerate(zip(xy,stations))]
  g=O.ref_footprint(fs,p['width_knots'],o,p['closed'])
  paths.append({'object_id':p['object_id'],'flattened':{'points':fs,'sampled_length_m':float(length),'length_upper_m':float(length)},'footprint':{'regions':O.features(g,o),'area_m2':g.area,'triangles':triangles(g,o)}})
 site=O.poly_region(c['site'],o) if c.get('site') else None
 _,owners,_=O.material_partition(c['paths'],site,o);faces=[]
 for id,g in owners.items():
  for r in O.features(g,o):
   p=A.native_poly(r,o);faces.append({'id':len(faces)+1,'owner_object_id':id,'source_objects':[id],'region':r,'triangles':triangles(p,o)})
 return {'case':c['name'],'paths':paths,'network':{'faces':faces}}

def main():
 r=O.make_report()
 for case in r['cases']:
  if case.get('curve'):continue
  A.check_case(case,synthetic_actual(case))
 c=r['cases'][0];a=synthetic_actual(c)
 x=copy.deepcopy(a);x['paths'][0]['footprint']['triangles'].pop()
 try:A.check_case(c,x)
 except AssertionError:pass
 else:raise AssertionError('missing triangle not detected')
 x=copy.deepcopy(a);x['paths'][0]['footprint']['triangles'].append(x['paths'][0]['footprint']['triangles'][0])
 try:A.check_case(c,x)
 except AssertionError:pass
 else:raise AssertionError('duplicate triangle not detected')
 x=copy.deepcopy(a);x['paths'][0]['footprint']['triangles'][0].reverse()
 try:A.check_case(c,x)
 except AssertionError:pass
 else:raise AssertionError('wrong winding not detected')
 x=copy.deepcopy(a);x['network']['faces'][1]['owner_object_id']=x['network']['faces'][0]['owner_object_id']
 try:A.check_case(c,x)
 except AssertionError:pass
 else:raise AssertionError('wrong owner not detected')
 for c in r['terrain_cases']:
  p=O.poly_region(c['footprint']);rows=[]
  for t in c['terrain_triangles_xyz']:
   v=np.asarray(t);q=p.intersection(Polygon(v[:,:2]));coeff=np.linalg.solve(np.column_stack([v[:,:2],np.ones(3)]),v[:,2])
   if q.area<=0:continue
   for xy in triangles(q):
    z=np.column_stack([xy,np.ones(3)])@coeff
    rows.append([[x,y,float(k+.01)] for (x,y),k in zip(xy,z)])
  actual={'triangles_xyz':rows,'visual_lift_m':.01}
  A.check_terrain(c,actual)
  bad=copy.deepcopy(actual);bad['triangles_xyz'][0][0][2]+=.01
  try:A.check_terrain(c,bad)
  except AssertionError:pass
  else:raise AssertionError('terrain z error not detected')
 print('SELF-TEST PASS: synthetic coverage/owner + 3 TIN planes, intentional missing/duplicate/reversed triangle, wrong owner, +1cm z failures detected. No native P2 results.')
if __name__=='__main__':main()
