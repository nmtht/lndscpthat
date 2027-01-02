"""Independent P6 actual public model/output verification, not code-path reuse."""
import argparse,hashlib,importlib.util,json,math
from pathlib import Path
import numpy as np
from shapely.geometry import Point,Polygon,box,LineString
from shapely.ops import unary_union
from shapely.strtree import STRtree
from oracle import parse_ies,photometric_basis,point_direct,terrain_ray_intersection,polygon,circle_inside
from check_architecture import verify_sequence

def close(a,b,eps,msg):assert np.max(np.abs(np.asarray(a)-np.asarray(b)))<=eps,(msg,a,b,eps)
def xy(p):return (p['x'],p['y']) if isinstance(p,dict) else tuple(p[:2])
def mpoly(m):return unary_union([polygon(p) for p in m['regions']])
def sha(b):return hashlib.sha256(b).hexdigest()
def read(p):return json.load(open(p))
def semantic(p):
    import copy
    q=copy.deepcopy(p);q.pop('next_id',None)
    for key,fields in [('geometry_v2',['counters']),('detail_v1',['next_layer_id','next_grade_control_id']),('living_v1',['next_group_id','next_study_id'])]:
        if q.get(key):
            for f in fields:q[key].pop(f,None)
    return q
def old_fields(p,q,ignore=()):
    for k in ('site','geometry_v2','composition_v1','asset_catalog_v1','detail_v1'):
        if k not in ignore:assert p[k]==q[k],k
def tx(out,row):
    b=read(out/row['before']);a=read(out/row['project']);u=read(out/row['undo']);r=read(out/row['redo'])
    assert semantic(b)==semantic(u),row['name'];assert semantic(a)==semantic(r),row['name']
    return b,a

class Tin:
    def __init__(self,triangles):
        self.values=np.asarray(triangles,float);self.polys=[Polygon(t[:,:2]) for t in self.values];self.tree=STRtree(self.polys);self.domain=unary_union(self.polys)
    def sample(self,at):
        xy_=np.asarray(at,float);p=Point(at);hits=[]
        for i in self.tree.query(p.buffer(1e-8),predicate='intersects'):
            t=self.values[int(i)];m=(t[1:,:2]-t[0,:2]).T;u=np.linalg.solve(m,xy_-t[0,:2])
            if min(u)>=-1e-8 and sum(u)<=1+1e-8:
                z=t[0,2]+u@(t[1:,2]-t[0,2]);n=np.cross(t[1]-t[0],t[2]-t[0]);n*=np.sign(n[2]);n/=np.linalg.norm(n);hits.append((z,n))
        return hits
def station_curve(curve):
    p=xy(curve['start']);pts=[p]
    for s in curve['segments']:
        q=xy(s['end']);kind=s['kind']
        if kind=='line':pts.append(q)
        elif kind=='cubic':
            c1,c2=np.asarray(xy(s['c1'])),np.asarray(xy(s['c2']));a,b=np.asarray(p),np.asarray(q)
            t=np.linspace(0,1,8193)[1:,None];u=1-t
            pts.extend((u*u*u*a+3*u*u*t*c1+3*u*t*t*c2+t*t*t*b).tolist())
        else:raise AssertionError('unexpected hedge QA curve '+kind)
        p=q
    return LineString(pts)

def verify_planting(w, before=None, applied=None):
    inp=w['input'];r=w['result'];d=mpoly(inp['domain']);recipe=inp['recipe'];spp={x['species_key']:x for x in inp['species']};tin=Tin(w['terrain_xyz'])
    ex=unary_union([mpoly(x) for x in inp['exclusions']]);occupied=[(xy(x['position']),x['radius_m']) for x in inp['occupied']]
    protected=STRtree([box(p[0]-r,p[1]-r,p[0]+r,p[1]+r) for p,r in occupied])
    assert r['examined']==len(r['accepted'])+sum(r['rejected_counts'].values())
    close(r['area_m2'],d.area,max(1e-6,d.area*1e-8),'actual canonical domain area')
    keys=set();positions=[];radii=[];spacings=[];max_z=0.;max_slope=0.;lattice=recipe['pattern'] in ('rows','staggered','organic')
    for candidate in r['accepted']:
        k=candidate['key'];key=(k['row'],k['column'],k['part']);assert key not in keys;keys.add(key)
        q=xy(candidate['position']);p=Point(q);s=spp[candidate['species_key']];rad=s['planting_crown_m' if recipe['footprint_policy']=='planting' else 'mature_crown_m']/2
        close(candidate['radius_m'],rad,1e-9,'true accepted radius')
        assert circle_inside(d,q,rad,tolerance=1e-7),('circle outside domain',candidate)
        assert circle_inside(tin.domain,q,rad,tolerance=1e-7),('circle outside TIN',candidate)
        if not ex.is_empty:assert p.distance(ex)+1e-7>=rad and not ex.covers(p),('hard exclusion',candidate)
        for i in protected.query(box(q[0]-rad,q[1]-rad,q[0]+rad,q[1]+rad)):
            other,rr=occupied[int(i)];assert math.dist(q,other)+1e-7>=rad+rr,('existing occupancy',candidate)
        hits=tin.sample(q);assert hits,('missing sampled TIN',candidate)
        dz=min(abs(z-candidate['elevation_m']) for z,n in hits);max_z=max(max_z,dz);assert dz<=1e-6
        slopes=[100*math.hypot(n[0],n[1])/n[2] for z,n in hits];assert min(slopes)<=recipe['max_slope_percent']+1e-6;max_slope=max(max_slope,min(slopes))
        spacing=max(recipe['spacing_m'],s['minimum_spacing_m']) if lattice else s['minimum_spacing_m']
        positions.append(q);radii.append(rad);spacings.append(spacing)
    # All apparent candidate disks and min-spacing, indexed by max allowed spherical extent.
    extent=[max(rad,spacing,1e-3) for rad,spacing in zip(radii,spacings)];bounds=[box(q[0]-e,q[1]-e,q[0]+e,q[1]+e) for q,e in zip(positions,extent)];tree=STRtree(bounds)
    for i,q in enumerate(positions):
        for j in tree.query(bounds[i]):
            if j<=i:continue
            dxy=math.dist(q,positions[j]);assert dxy+1e-7>=max(spacings[i],spacings[j],.001)
            if not recipe['allow_group_crown_overlap']:assert dxy+1e-7>=radii[i]+radii[j]
    if recipe['pattern']=='hedge':
        line=station_curve(inp['guide'])
        for q in positions:assert line.distance(Point(q))<=.0005,('not on actual guide',q)
        stations=[line.project(Point(q)) for q in positions]
        # Distinct station separation is expected across all accepted candidates;
        # missing stations explicitly rejected rather than changing station spacing.
        for station,ca in zip(stations,r['accepted']):assert abs(station-ca['key']['column']*recipe['spacing_m'])<=.0005 and ca['key']['part']==1
    if recipe['pattern'] in ('rows','staggered'):
        # Independently unrotate actual centers and check exact source grid.
        ang=math.radians(recipe['rotation_deg']);co,si=math.cos(ang),math.sin(ang);ox,oy=xy(recipe['origin'])
        step=recipe['spacing_m'];dy=step*math.sqrt(3)/2 if recipe['pattern']=='staggered' else step
        for q,ca in zip(positions,r['accepted']):
            local=((q[0]-ox)*co+(q[1]-oy)*si,-(q[0]-ox)*si+(q[1]-oy)*co);key=ca['key']
            expected=((key['column']+(.5 if recipe['pattern']=='staggered' and key['row']%2 else 0))*step,key['row']*dy)
            close(local,expected,1e-7,'actual lattice key position');assert key['part']==0
        rings=[q for reg in inp['domain']['regions'] for q in reg['outer']]
        coords=np.array([((xy(q)[0]-ox)*co+(xy(q)[1]-oy)*si,-(xy(q)[0]-ox)*si+(xy(q)[1]-oy)*co) for q in rings])
        lo=np.floor(coords.min(axis=0)/np.array([step,dy]));hi=np.floor(coords.max(axis=0)/np.array([step,dy]))
        expected_count=int(np.prod(hi-lo+3));assert r['examined']==expected_count,('full actual lattice count',r['examined'],expected_count)
    if before is not None:
        old_fields(before,applied);br,ar=dict(before['records']),dict(applied['records']);assert all(ar[k]==v for k,v in br.items())
        g=next(v for v in applied['living_v1']['groups'] if v['id']==w['group_id']);assert len(g['members'])==len(r['accepted'])==len(w['ids'])
        specs={v['object_id']:v for v in applied['living_v1']['plant_specs']}
        for ca,member,id in zip(r['accepted'],g['members'],w['ids'],strict=True):
            assert member['key']==ca['key'] and member['species_key']==ca['species_key'] and member['plant_id']==id and id not in br
            a=ar[id]['plant'];assert member['source_symbol']==a['source_concept']==specs[id]['source_concept']
            close(xy(a['position']),xy(ca['position']),1e-9,'applied source pose')
            assert ar[member['source_symbol']]['kind']=='symbol'
        assert len({m['plant_id'] for m in g['members']})==len(w['ids'])
    return {'examined':r['examined'],'accepted':len(r['accepted']),'rejected':r['rejected_counts'],'max_elevation_residual_m':max_z,'max_accepted_slope_percent':max_slope,'area_m2':r['area_m2']}

def p4oracle():
    p=Path(__file__).parent.parent/'p4/oracle.py';s=importlib.util.spec_from_file_location('p4independent',p);m=importlib.util.module_from_spec(s);s.loader.exec_module(m);return m
def raw_profile(out,profile):
    if profile=='relative':
        _,r=p4oracle().lta_bytes((out/'packages/qa-relative.lta').read_bytes());return parse_ies(next(v for k,v in r.items() if k.endswith('.ies')))
    return parse_ies((Path(__file__).parent/'fixtures'/profile).read_bytes())
def verify_direct(out):
    rows=read(out/'direct-cases.json');rep=[]
    for row in rows:
        p=raw_profile(out,row['profile']);frame=row['frame'];R=photometric_basis(*row['angles'])
        close(frame['origin_xyz'],row['source'],1e-8,'emitter position')
        close(np.stack([frame['c0'],frame['c90'],frame['down']],axis=1),R,1e-8,'independent frame')
        near=max(row['near'] or 0,5*max(p.dimensions_m));result=row['result'];c=result['contributions'][0]
        if p.lumens!=-1:assert c['status']=='relative_profile' and c['lux'] is None
        elif near==0:assert c['status']=='unknown_near_limit' and c['lux'] is None
        else:
            ref=point_direct(p,row['source'],row['point'],row['normal'],R,row['dimmer'],near)
            if ref is None:assert c['status'] in ('unknown_angular','near_field') and c['lux'] is None
            elif row['terrain_occlusion'] and terrain_ray_intersection(row['source'],row['point'],row['terrain_xyz']) is not None:
                assert c['status']=='occluded_terrain' and c['lux']==0
            else:
                assert c['status']=='known';close(c['lux'],ref['lux'],1e-7,'direct candela/cosine/inverse square')
        rep.append({'name':row['name'],'status':c['status'],'lux':c['lux']})
    return rep

def verify_study(out,row):
    b,a=tx(out,row);old_fields(b,a);assert b['records']==a['records']
    s=next(x for x in a['living_v1']['studies'] if x['id']==row['study_id']);w=read(out/row['file']);assert s['result']==w['result'];tin=Tin(w['terrain_xyz']);domain=mpoly(w['domain'])
    profiles={};sources={x['spec']['object_id']:x for x in s['sources']}
    for id,v in sources.items():
        spec=v['spec'];asset=dict(b['records'])[id]['asset'];q=xy(asset['position']);z=tin.sample(q)[0][0];x,up,zz=spec['emitter_local_m'];yaw=math.radians(asset['yaw_deg']);co,si=math.cos(yaw),math.sin(yaw)
        origin=[q[0]+x*co+zz*si,q[1]+x*si-zz*co,z+up];basis=photometric_basis(asset['yaw_deg']+spec['yaw_deg'],spec['pitch_deg'],spec['roll_deg'])
        close(v['frame']['origin_xyz'],origin,1e-6,'actual asset emitter terrain/base/pivot transform');close(np.stack([v['frame']['c0'],v['frame']['c90'],v['frame']['down']],axis=1),basis,1e-8,'actual asset photometric basis')
        for f in (out/'packages').glob('*.lta'):
            if sha(f.read_bytes())==spec['identity']['package_sha256']:
                _,res=p4oracle().lta_bytes(f.read_bytes());ies=next(x for n,x in res.items() if n.endswith('.ies'));assert sha(ies)==spec['ies_sha256'];profiles[id]=parse_ies(ies);break
        assert id in profiles
    known=[];incomplete=0;statuses={}
    ox,oy=xy(w['origin']);step=w['spacing_m'];x0,y0,x1,y1=domain.bounds
    expected={(i,j) for i in range(math.floor((x0-ox)/step),math.floor((x1-ox)/step)+2) for j in range(math.floor((y0-oy)/step),math.floor((y1-oy)/step)+2) if domain.covers(Point(ox+i*step,oy+j*step))}
    actual=set()
    for sample in w['result']['samples']:
        x,y=xy(sample['position']);key=(round((x-ox)/step),round((y-oy)/step));close([x,y],[ox+key[0]*step,oy+key[1]*step],1e-7,'actual lighting grid lattice');assert key not in actual;actual.add(key)
    assert expected==actual,('actual lighting grid coverage',expected-actual,actual-expected)

    for sample in w['result']['samples']:
        q=xy(sample['position']);assert domain.covers(Point(q)) or Point(q).distance(domain)<1e-7
        hits=tin.sample(q)
        if sample['normal_xyz'] is None:
            assert sample['lux'] is None;incomplete+=1;continue
        assert hits;z=sample['elevation_m'];assert min(abs(z-x[0]) for x in hits)<1e-6
        n=np.array(sample['normal_xyz']);close(np.linalg.norm(n),1,1e-7,'receiver normal unit')
        if s['normal_mode']=='horizontal':close(n,[0,0,1],1e-8,'horizontal normal')
        else:assert min(np.linalg.norm(n-k) for _,k in hits)<1e-6,'actual terrain normal mismatch'
        partial=0;complete=True
        for v in sample['contributions']:
            id=v['owner_id'];src=sources[id];spec=src['spec'];p=profiles[id];f=src['frame'];R=np.stack([f['c0'],f['c90'],f['down']],axis=1);near=max(spec['minimum_distance_m'] or 0,5*max(p.dimensions_m));point=[*q,z];orig=f['origin_xyz'];status=v['status'];statuses[status]=statuses.get(status,0)+1
            if p.lumens!=-1:assert status=='relative_profile' and v['lux'] is None;complete=False;continue
            ref=point_direct(p,orig,point,n,R,spec['dimmer'],near)
            if ref is None:assert status in ('near_field','unknown_angular','unknown_near_limit') and v['lux'] is None;complete=False;continue
            if s['terrain_occlusion'] and terrain_ray_intersection(orig,point,w['terrain_xyz']) is not None:
                assert status=='occluded_terrain' and v['lux']==0
            else:
                assert status=='known';close(v['lux'],ref['lux'],1e-7,'actual study direct lux')
                close(v['distance_m'],ref['distance_m'],1e-7,'actual distance')
            partial+=v['lux']
        close(sample['partial_lux'],partial,1e-7,'actual partial known subtotal')
        if complete:close(sample['lux'],partial,1e-7,'actual complete lux');known.append(partial)
        else:assert sample['lux'] is None;incomplete+=1
    result=w['result'];assert result['complete_count']==len(known) and result['incomplete_count']==incomplete
    if known:
        for k,v in [('min_lux',min(known)),('max_lux',max(known)),('mean_lux',sum(known)/len(known))]:close(result[k],v,1e-7,k)
    else:assert all(result[k] is None for k in ('min_lux','max_lux','mean_lux'))
    return {'known':len(known),'incomplete':incomplete,'contribution_statuses':statuses}

def verify_portable(out,index):
    bundle=(out/'C-complete.ltp').read_bytes();raw,pkgs=p4oracle().ltp_bytes(bundle);assert raw==(out/'C-restored.json').read_bytes() and sha(raw)==index['raw_sha256'] and sha(bundle)==index['bundle_sha256']
    p=json.loads(raw);deps={x['identity']['package_sha256'] for x in p['asset_catalog_v1']['versions']}|{x['identity']['package_sha256'] for x in p['detail_v1']['material_pins']}|{x['identity']['package_sha256'] for x in p['living_v1']['plant_pins']};assert set(pkgs)==deps
    actual={sha(f.read_bytes()):f.read_bytes() for f in (out/'clean-lib').glob('*.lta')};assert actual==pkgs
    return {'deps':len(deps),'raw_sha256':sha(raw),'bundle_sha256':sha(bundle)}

def main():
    p=argparse.ArgumentParser();p.add_argument('output',type=Path);p.add_argument('source',type=Path);args=p.parse_args();o=args.output;src=args.source;idx=read(o/'index.json');results={}
    for n in ('A-base','B-base','C-restored'):
        a=read(src/'model'/f'{n}.json');b=read(o/f'{n}-migrated.json');old_fields(a,b);assert a['records']==b['records'];r=b['living_v1']['migration_receipt'];assert r['source_schema']==19 and r['source_sha256']==sha((src/'model'/f'{n}.json').read_bytes())
    results['architecture']=verify_sequence(read(o/'architectures.json'))
    results['native_architecture']=verify_sequence(read(o/'native-plant-architecture.json'))
    results['new_single_architecture']=verify_sequence(read(o/'C-single-geometry.json'))
    a=read(o/'C-single-before.json');b=read(o/'C-single-applied.json');old_fields(a,b)
    assert semantic(a)==semantic(read(o/'C-single-undo.json')) and semantic(b)==semantic(read(o/'C-single-redo.json'))
    ar,br=dict(a['records']),dict(b['records']);id=idx['new_plant'];assert id not in ar and all(br[k]==v for k,v in ar.items())
    plant=br[id]['plant'];source=plant['source_concept'];assert source not in ar and br[source]['kind']=='symbol'
    assert xy(plant['position'])==(60.,90.) and plant['planting_crown_m']==.9
    spec=next(v for v in b['living_v1']['plant_specs'] if v['object_id']==id);assert spec['source_concept']==source

    for n in ('C-plant','C-static'):
        a=read(o/f'{n}-before.json');b=read(o/f'{n}-applied.json');assert semantic(a)==semantic(read(o/f'{n}-undo.json'));assert semantic(b)==semantic(read(o/f'{n}-redo.json'));old_fields(a,b)
        ar,br=dict(a['records']),dict(b['records']);assert ar.keys()==br.keys()
    # Exact static plant actual pin; no fake procedural morphology.
    a=read(o/'C-static-before.json');b=read(o/'C-static-applied.json');spec=next(x for x in b['living_v1']['plant_specs'] if x['object_id']==14)
    assert spec['visual']['kind']=='static_package'
    raw=(o/'packages/p6-static-plant.lta').read_bytes();manifest,res=p4oracle().lta_bytes(raw);assert spec['visual']['identity']['package_sha256']==sha(raw)
    pinned=next(x for x in b['living_v1']['plant_pins'] if x['identity']['package_sha256']==sha(raw));assert pinned['manifest']==manifest
    fixture=Path(__file__).parent/'fixtures';reference=read(fixture/'static-plant-reference.json')
    original=(fixture/'static-plant.glb').read_bytes();assert res['models/static-plant.glb']==original and sha(original)==reference['sha256']
    close(manifest['model']['dimensions_m'],reference['dimensions_m'],1e-7,'actual static decoded dimensions');close(manifest['model']['pivot_m'],reference['pivot_m'],1e-7,'actual static pivot')
    ar,br=dict(a['records']),dict(b['records']);assert all(ar[k]==br[k] for k in ar if k!=14);assert ar[14]['plant']['source_concept']==br[14]['plant']['source_concept']==spec['source_concept']
    results['static_pin']={'digest':sha(raw),'source_geometry_sha256':sha(original),'dimensions_m':reference['dimensions_m'],'pivot_m':reference['pivot_m']}
    results['group']={}

    for row in idx['groups']:
        a,b=tx(o,row);results['group'][row['name']]=verify_planting(read(o/row['file']),a,b)
    for name in ('C-dense-1k','C-dense-10k'):
        results['group'][name]=verify_planting(read(o/f'{name}.json'))
    results['direct']=verify_direct(o)
    results['study']={r['name']:verify_study(o,r) for r in idx['studies']}
    results['portable']=verify_portable(o,idx);print(json.dumps(results,indent=2))
if __name__=='__main__':main()
