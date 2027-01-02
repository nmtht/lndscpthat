"""Independent verification of actual native State-action saves from the real
offscreen Studio harness. Does not synthesize result/acceptance counts."""
import argparse,json,math
from pathlib import Path
from copy import deepcopy
import numpy as np
from shapely.geometry import Point,box
from shapely.ops import unary_union
from shapely.strtree import STRtree
from check_actual import read,semantic,old_fields,close,xy,mpoly,Tin,station_curve,sha
from oracle import circle_inside,photometric_basis,parse_ies,point_direct,terrain_ray_intersection

def verify_history(p,name):
    b=read(p/f'{name}.before.json');a=read(p/f'{name}.applied.json');u=read(p/f'{name}.undo.json');r=read(p/f'{name}.redo.json');v=read(p/f'{name}.preview.json')
    assert semantic(b)==semantic(u) and semantic(a)==semantic(r),'native UndoRedo mismatch'
    assert (p/f'{name}.preview.json').read_bytes()==(p/f'{name}.applied.json').read_bytes()==(p/f'{name}.redo.json').read_bytes(),'preview/apply/redo bytes differ'
    return b,a,{'before_sha256':sha((p/f'{name}.before.json').read_bytes()),'applied_sha256':sha((p/f'{name}.applied.json').read_bytes())}

def group(p,name,actual):
    b,a,h=verify_history(p,name);old_fields(b,a);br,ar=dict(b['records']),dict(a['records']);assert all(ar[k]==v for k,v in br.items())
    new_groups=[x for x in a['living_v1']['groups'] if x['id'] not in {y['id'] for y in b['living_v1']['groups']}];assert len(new_groups)==1
    g=new_groups[0];spp={x['species_key']:x for x in g['species']};recipe=g['recipe'];sp={x['object_id']:x for x in a['living_v1']['plant_specs']};members=g['members']
    assert len({m['plant_id'] for m in members})==len(members) and len({tuple(m['key'].values()) for m in members})==len(members)
    inp=read(actual/('C-mix142-result.json' if name in ('mix','single') else 'C-hedge-result.json'))
    # Use exact independently checked B resolved masks for same source. Single
    # source is separately proved actual new (60,90); its domain is full site.
    d=mpoly(inp['input']['domain']);tin=Tin(inp['terrain_xyz']);ex=unary_union([mpoly(q) for q in inp['input']['exclusions']]);occ=[(xy(o['position']),o['radius_m']) for o in inp['input']['occupied']]
    if name=='single':
        # Before group mix source differs by the new plant at this very point and
        # P6 no-go. Single standalone source actual C original site boundary and
        # independent P5 constraints used here without the mix source's added new.
        from oracle import polygon
        from shapely.geometry import Polygon
        geom=b['geometry_v2'];d=polygon(geom['regions'][str(g['domain_owner'])]['region'])
        ex=unary_union([polygon(x['region']) for x in geom['network']['faces']]+[polygon(geom['regions'][str(x)]['region']) for x in geom['exclusions']]+[polygon(geom['regions'][str(v['owner_id'])]['region']) for v in b['detail_v1']['assignments'] if str(v['owner_id']) in geom['regions']])
        occ=[(xy(v['plant']['position']),v['plant']['planting_crown_m']/2) for _,v in b['records'] if v['kind']=='plant']
    positions=[];radii=[];spacings=[]
    for m in members:
        id=m['plant_id'];assert id not in br;plant=ar[id]['plant'];q=xy(plant['position']);r=spp[m['species_key']];radius=r['planting_crown_m' if recipe['footprint_policy']=='planting' else 'mature_crown_m']/2
        assert plant['source_concept']==m['source_symbol']==sp[id]['source_concept'];assert m['source_symbol'] not in br and ar[m['source_symbol']]['kind']=='symbol'
        assert circle_inside(d,q,radius) and circle_inside(tin.domain,q,radius)
        pt=Point(q);assert ex.is_empty or pt.distance(ex)+1e-7>=radius
        for q2,r2 in occ:assert math.dist(q,q2)+1e-7>=radius+r2
        assert tin.sample(q)
        spacing=max(recipe['spacing_m'],r['minimum_spacing_m']) if recipe['pattern'] in ('rows','staggered','organic') else r['minimum_spacing_m']
        positions.append(q);radii.append(radius);spacings.append(spacing)
        if recipe['pattern']=='single':assert xy(g['points'][0])==q
        elif recipe['pattern']=='hedge':
            line=station_curve(inp['input']['guide']);assert line.distance(pt)<=.0005;close(line.project(pt),m['key']['column']*recipe['spacing_m'],.0005,'actual hedge station')
        elif recipe['pattern'] in ('staggered','rows'):
            t=math.radians(recipe['rotation_deg']);co,si=math.cos(t),math.sin(t);ox,oy=xy(recipe['origin']);k=m['key'];step=recipe['spacing_m'];dy=step*math.sqrt(3)/2 if recipe['pattern']=='staggered' else step
            local=((q[0]-ox)*co+(q[1]-oy)*si,-(q[0]-ox)*si+(q[1]-oy)*co)
            expected=((k['column']+(.5 if recipe['pattern']=='staggered' and k['row']%2 else 0))*step,k['row']*dy)
            close(local,expected,1e-7,'native group lattice source')
    edges=[max(r,s) for r,s in zip(radii,spacings)];bounds=[box(q[0]-e,q[1]-e,q[0]+e,q[1]+e) for q,e in zip(positions,edges)];tree=STRtree(bounds)
    for i,q in enumerate(positions):
        for j in tree.query(bounds[i]):
            if j<=i:continue
            dist=math.dist(q,positions[j]);assert dist+1e-7>=max(spacings[i],spacings[j],.001)
            if not recipe['allow_group_crown_overlap']:assert dist+1e-7>=radii[i]+radii[j]
    return {**h,'group_id':g['id'],'count':len(members),'source_domain':g['domain_owner'],'pattern':recipe['pattern'],'all_real_native_ids':True}

def lamp(p,name):
    b,a,h=verify_history(p,name);old_fields(b,a);assert b['records']==a['records'];new=[s for s in a['living_v1']['lights'] if s not in b['living_v1']['lights']];assert len(new)==1;v=new[0];asset=dict(b['records'])[v['object_id']]['asset'];assert v['mount_dimensions_m']==[asset['width_m'],asset['depth_m'],asset['height_m']]
    return {**h,'owner':v['object_id'],'ies_sha256':v['ies_sha256'],'enabled':v['enabled'],'local_emitter':v['emitter_local_m'],'dimmer':v['dimmer']}

def study(p,name,actual):
    b,a,h=verify_history(p,name);old_fields(b,a);assert b['records']==a['records'];new=[v for v in a['living_v1']['studies'] if v not in b['living_v1']['studies']];assert len(new)==1;s=new[0];w=read(actual/'C-study-absolute-result.json');tin=Tin(w['terrain_xyz']);domain=mpoly(w['domain'])
    profile=parse_ies((Path(__file__).parent/'fixtures/absolute-asym.ies').read_bytes());result=s['result'];known=[]
    assert len(s['sources'])==1;v=s['sources'][0];spec=v['spec'];asset=dict(b['records'])[spec['object_id']]['asset'];x,y=xy(asset['position']);z=tin.sample((x,y))[0][0];xx,up,zz=spec['emitter_local_m'];yaw=math.radians(asset['yaw_deg']);origin=(x+xx*math.cos(yaw)+zz*math.sin(yaw),y+xx*math.sin(yaw)-zz*math.cos(yaw),z+up);R=photometric_basis(asset['yaw_deg']+spec['yaw_deg'],spec['pitch_deg'],spec['roll_deg'])
    close(origin,v['frame']['origin_xyz'],1e-6,'native actual emission transform');close(R,np.stack([v['frame']['c0'],v['frame']['c90'],v['frame']['down']],axis=1),1e-8,'native photometric frame')
    ox,oy=xy(s['origin']);step=s['spacing_m'];x0,y0,x1,y1=domain.bounds
    expected={(i,j) for i in range(math.floor((x0-ox)/step),math.floor((x1-ox)/step)+2) for j in range(math.floor((y0-oy)/step),math.floor((y1-oy)/step)+2) if domain.contains(Point(ox+i*step,oy+j*step))}
    actual_keys=set()
    for row in result['samples']:
        xq,yq=xy(row['position']);k=(round((xq-ox)/step),round((yq-oy)/step));assert k not in actual_keys;actual_keys.add(k);close([xq,yq],[ox+k[0]*step,oy+k[1]*step],1e-7,'native study grid lattice')
    assert actual_keys==expected,('native exact grid count',actual_keys-expected,expected-actual_keys)
    for row in result['samples']:
        pt=xy(row['position']);assert domain.covers(Point(pt));ptz=[*pt,row['elevation_m']];n=row['normal_xyz'];assert n is not None
        ref=point_direct(profile,origin,ptz,n,R,spec['dimmer'],max(spec['minimum_distance_m'] or 0,5*max(profile.dimensions_m)));c=row['contributions'][0]
        if ref is None:assert c['lux'] is None and row['lux'] is None
        elif s['terrain_occlusion'] and terrain_ray_intersection(origin,ptz,w['terrain_xyz']) is not None:assert c['status']=='occluded_terrain' and row['lux']==0;known.append(0.)
        else:close(c['lux'],ref['lux'],1e-7,'native actual direct lux');close(row['lux'],ref['lux'],1e-7,'native actual total');known.append(row['lux'])
    assert len(known)==result['complete_count'] and len(result['samples'])-len(known)==result['incomplete_count']
    return {**h,'study_id':s['id'],'actual_samples':len(result['samples']),'complete':len(known),'incomplete':result['incomplete_count'],'min_lux':result['min_lux'],'max_lux':result['max_lux']}

if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('capture',type=Path);p.add_argument('actual',type=Path);p.add_argument('name');args=p.parse_args()
    name=args.name
    report=group(args.capture,name,args.actual) if name in ('single','mix','hedge') else lamp(args.capture,name) if name=='lamp' else study(args.capture,name,args.actual)
    print(json.dumps(report,indent=2))
