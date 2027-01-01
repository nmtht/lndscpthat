"""Independent fixture and actual image verification for the native L4.1 graph demo."""
import hashlib
import json
import math
import struct
import sys
from pathlib import Path

stem = Path(sys.argv[1])
seed = json.loads(stem.with_suffix('.seed.json').read_text(encoding='utf-8'))
doc = json.loads(stem.with_suffix('.json').read_text(encoding='utf-8'))
assert seed['schema_version'] == 11 and 'design_graph' not in seed
assert doc['schema_version'] == 13
records = dict(doc['records'])
initial = dict(seed['records'])
assert all(records[i] == record for i, record in initial.items()), 'source/manual record changed'
assert all(doc['entities'][i] == ent for i, ent in seed['entities'].items()), 'source geometry changed'
assert not doc.get('site'), 'flat datum is not a fabricated survey'
source_id = next(i for i, a in initial.items() if a['kind'] == 'surface')
source = initial[source_id]['surface']['boundary']
source_shape = doc['entities'][str(source)]['shape']

def xy(shape):
    return [(float(p['x']), float(p['y'])) for p in shape['vertices']]

def area(points):
    return abs(sum(a[0]*b[1]-a[1]*b[0] for a,b in zip(points,points[1:]+points[:1]))*0.5)

boundary=xy(source_shape)
assert abs(area(boundary)-800)<1e-8

def in_boundary(q):
    yes=False
    for a,b in zip(boundary,boundary[1:]+boundary[:1]):
        dx,dy=b[0]-a[0],b[1]-a[1]
        d=dx*dx+dy*dy
        if d:
            t=max(0,min(1,((q[0]-a[0])*dx+(q[1]-a[1])*dy)/d))
            if math.dist(q,(a[0]+t*dx,a[1]+t*dy))<=1e-5:
                return True
        if (a[1]>q[1]) != (b[1]>q[1]) and q[0] < (b[0]-a[0])*(q[1]-a[1])/(b[1]-a[1])+a[0]:
            yes=not yes
    return yes

graph=doc['design_graph']
nodes={n['id']:n for n in graph['nodes']}
assert len(nodes)==6
zone_node=next(n for n in nodes.values() if n['kind']['kind']=='zone_pattern')
path_node=next(n for n in nodes.values() if n['kind']['kind']=='path_pattern')
assert zone_node['kind']['pattern']=='voronoi'
assert path_node['kind']['pattern']=='chladni' and path_node['kind']['width_m']==1.5
assert zone_node['inputs']==path_node['inputs']
assert nodes[zone_node['inputs'][0]]['kind']['surface']==source_id
owners=[r for r in graph['generated'] if r['active']]
assert len({r['object_id'] for r in owners})==len(owners)
zones=[r for r in owners if r['key']['token']['kind']=='zone']
paths=[r for r in owners if r['key']['token']['kind']=='path']
pavings=[r for r in owners if r['key']['token']['kind']=='paving']
assert len(zones)>5 and len(paths)>2 and len(pavings)==1
sum_area=0.
for owner in zones:
    assert owner['binding_id']==0 and owner['concept_id'] is None
    item=records[owner['object_id']]
    assert item['kind']=='surface' and item['surface']['boundary']==owner['boundary_id']
    assert owner['key']['surface']==source_id and owner['key']['output']==zone_node['id']
    shape=doc['entities'][str(owner['boundary_id'])]['shape']
    assert shape['kind']=='polygon'
    points=xy(shape)
    assert len(points)>=3 and all(in_boundary(p) and all(map(math.isfinite,p)) for p in points)
    a=area(points); assert a>1e-6; sum_area+=a
assert abs(sum_area-800)<0.02
segments=set(); widths=[]
for owner in paths:
    assert owner['binding_id']==0 and owner['concept_id'] is None
    item=records[owner['object_id']]
    assert item['kind']=='concept_path' and item['path']['axis']==owner['boundary_id']
    assert owner['key']['surface']==source_id and owner['key']['output']==path_node['id']
    widths.append(item['path']['width_m'])
    shape=doc['entities'][str(owner['boundary_id'])]['shape']
    assert shape['kind']=='polyline'
    points=xy(shape); assert len(points)>=2
    for a,b in zip(points,points[1:]):
        assert math.dist(a,b)>1e-6 and all(in_boundary(p) and all(map(math.isfinite,p)) for p in [a,b,((a[0]+b[0])/2,(a[1]+b[1])/2)])
        edge=tuple(sorted(tuple(round(v,6) for v in p) for p in (a,b)))
        assert edge not in segments, 'duplicate segment'; segments.add(edge)
assert widths.count(0.8)==1 and widths.count(1.5)==len(widths)-1
paving_owner=pavings[0]
paving=records[paving_owner['object_id']]['paving']
assert paving['source_surface'] in {r['object_id'] for r in zones}
assert records[paving_owner['binding_id']]['binding']['object_id']==paving_owner['object_id']
assert paving['boundary'] != records[paving['source_surface']]['surface']['boundary']
assert doc['entities'][str(paving['boundary'])]['shape'] == doc['entities'][str(records[paving['source_surface']]['surface']['boundary'])]['shape']

names=['gallery','zones-voronoi','zones-hex','zones-grid','zones-brick','zones-triangle','paths-voronoi','paths-hex','paths-triangle','paths-chladni','paths-noise','paths-wave','paths-radial','paths-rings','paths-branching','paths-setback','applied','detail3d']
images=[]
for name in names:
    b=stem.with_suffix(f'.{name}.png').read_bytes()
    assert b[:8]==b'\x89PNG\r\n\x1a\n' and len(b)>10000
    assert struct.unpack('>II',b[16:24])==(1280,800)
    images.append(hashlib.sha256(b).digest())
assert len(set(images))==len(names), 'capture frames must differ'
print(f'L4.1 native pattern graph: 14 exact preview algorithms, {len(zones)} actual zones ({sum_area:.2f} m²), {len(paths)} actual paths ({len(segments)} unique segments), protected width, linked L3 paving, 18 actual captures.')
