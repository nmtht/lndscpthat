"""Verify actual L4.2 native preview geometry, committed owners and real frames."""
import hashlib,json,math,struct,sys
from pathlib import Path
stem=Path(sys.argv[1]);seed=json.loads(stem.with_suffix('.seed.json').read_text(encoding='utf8'));doc=json.loads(stem.with_suffix('.json').read_text(encoding='utf8'))
assert seed['schema_version']==13 and 'design_graph' not in seed
assert doc['schema_version']==14 and not doc.get('site')
initial=dict(seed['records']);records=dict(doc['records']);assert all(records[i]==r for i,r in initial.items());assert all(doc['entities'][i]==r for i,r in seed['entities'].items())
source_ids=[i for i,r in initial.items() if r['kind']=='surface'];assert len(source_ids)==2
source,obstacle=source_ids;guide=next(i for i,r in initial.items() if r['kind']=='concept_path')
def pts(v):return [(float(p['x']),float(p['y'])) for p in v]
def shape(id):return doc['entities'][str(id)]['shape']
def polygon(id):return pts(shape(records[id]['surface']['boundary'])['vertices'])
boundary,forbidden=polygon(source),polygon(obstacle);guide_pts=pts(shape(records[guide]['path']['axis'])['vertices']);assert records[guide]['path']['width_m']==3
def area(v):return abs(sum(a[0]*b[1]-a[1]*b[0] for a,b in zip(v,v[1:]+v[:1]))*.5)
def distseg(q,a,b):
    dx,dy=b[0]-a[0],b[1]-a[1];d=dx*dx+dy*dy
    t=max(0,min(1,((q[0]-a[0])*dx+(q[1]-a[1])*dy)/d)) if d else 0
    return math.dist(q,(a[0]+t*dx,a[1]+t*dy))
def contains(q,v,include_boundary=True):
    yes=False
    for a,b in zip(v,v[1:]+v[:1]):
        if distseg(q,a,b)<0.0001:return include_boundary
        if (a[1]>q[1])!=(b[1]>q[1]) and q[0]<(b[0]-a[0])*(q[1]-a[1])/(b[1]-a[1])+a[0]:yes=not yes
    return yes
def check_path(v):
    assert len(v)>1 and v!=guide_pts and v!=list(reversed(guide_pts))
    for a,b in zip(v,v[1:]):
        assert math.dist(a,b)>1e-6
        for q in (a,b,((a[0]+b[0])/2,(a[1]+b[1])/2)):
            assert all(map(math.isfinite,q)) and contains(q,boundary) and not contains(q,forbidden,False)
def check_zone(v):
    assert len(v)>=3 and area(v)>0.01
    for q in v:
        assert all(map(math.isfinite,q)) and contains(q,boundary) and not contains(q,forbidden,False)
        assert min(distseg(q,a,b) for a,b in zip(guide_pts,guide_pts[1:]))>1.49,'island overlaps physical guide width'
previews=[json.loads(line) for line in stem.with_suffix('.previews.jsonl').read_text(encoding='utf8').splitlines()]
assert [p['phase'] for p in previews]==[1,2,3,4]
assert [p['options']['preset'] for p in previews]==['flow_islands','branching_veins','meadow_pods','flow_islands']
assert previews[0]['options']['seed']!=previews[3]['options']['seed']
assert {k:v for k,v in previews[0]['options'].items() if k!='seed'}=={k:v for k,v in previews[3]['options'].items() if k!='seed'}
assert len({hashlib.sha256(json.dumps([p['paths'],p['zones']],sort_keys=True).encode()).digest() for p in previews})==4
for p in previews:
    assert len(p['paths'])>=2 and len(p['zones'])>=4
    for path in p['paths']:check_path(pts(path['points']))
    for zone in p['zones']:
        v=pts(zone['vertices']);check_zone(v);assert abs(area(v)-zone['area_m2'])<0.001
nodes={n['id']:n for n in doc['design_graph']['nodes']};f=next(n for n in nodes.values() if n['kind']['kind']=='flow_field');fp=next(n for n in nodes.values() if n['kind']['kind']=='flow_paths');fz=next(n for n in nodes.values() if n['kind']['kind']=='flow_zones');assert fp['inputs']==fz['inputs']==[f['id']]
assert nodes[f['inputs'][0]]['kind']['surface']==source and nodes[f['inputs'][1]]['kind']['path']==guide and nodes[f['inputs'][2]]['kind']['surface']==obstacle
assert f['kind']['options']['preset']=='branching_veins' and f['kind']['options']['seed']==42 and f['kind']['options']['branch_probability']==.8
owners=[r for r in doc['design_graph']['generated'] if r['active']];paths=[r for r in owners if r['key']['token']['kind']=='flow_path'];zones=[r for r in owners if r['key']['token']['kind']=='flow_zone'];plants=[r for r in owners if r['key']['token']['kind']=='cell']
assert len(paths)>=2 and len(zones)>=4 and len({r['object_id'] for r in owners})==len(owners)
for owner in paths:
    assert owner['binding_id']==0 and owner['key']['output']==fp['id'] and owner['object_id']!=guide
    r=records[owner['object_id']];assert r['kind']=='concept_path' and r['path']['axis']==owner['boundary_id'] and r['path']['width_m']==f['kind']['options']['path_width_m'];check_path(pts(shape(owner['boundary_id'])['vertices']))
for owner in zones:
    assert owner['binding_id']==0 and owner['key']['output']==fz['id'];r=records[owner['object_id']];assert r['kind']=='surface' and r['surface']['boundary']==owner['boundary_id'];check_zone(polygon(owner['object_id']))
assert sum(area(polygon(r['object_id'])) for r in zones)>100,'nontrivial actual islands'
assert len(plants)>0,'expected actual planting catalog linkage on generated island'
assert all(r['key']['surface'] in {z['object_id'] for z in zones} and records[r['binding_id']]['binding']['object_id']==r['object_id'] for r in plants)
names=['gallery','flow-islands','branching-veins','meadow-pods','seed-variant','applied','detail3d'];digests=[]
for name in names:
    b=stem.with_suffix(f'.{name}.png').read_bytes();assert b[:8]==b'\x89PNG\r\n\x1a\n' and len(b)>10000 and struct.unpack('>II',b[16:24])==(1280,800);digests.append(hashlib.sha256(b).digest())
assert len(set(digests))==len(names)
print(f'L4.2 organic flow: 3 actual guide-driven presets, distinct stored seed variant, {len(paths)} real paths + {len(zones)} real islands + {len(plants)} catalog-linked plants, unchanged guide/no-go, seven actual frames.')
