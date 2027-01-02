"""Independent P5 actual exported witness verifier; diagnostic JSON from public API only."""
import argparse,json,math
from pathlib import Path
import numpy as np
from shapely.geometry import Polygon,LineString,box,Point
from shapely.strtree import STRtree
from shapely.ops import unary_union
from oracle import unit_grid,quantity_summary,partition_report,tin_overlay,polygons,oriented_footprint,compare_stations

# Frozen existing P2 area contract. This is a reporting cap, not production tolerance.
def tolerance(area):return max(1e-4,abs(area)*1e-6)
def kernel_area_policy(area):return max(1e-6,abs(area)*1e-8)
def close(a,b,eps,what):
    assert abs(a-b)<=eps,(what,a,b,eps)
def xy(p):return (p['x'],p['y']) if isinstance(p,dict) else tuple(p[:2])
def region(r):return Polygon([xy(p) for p in r['outer']],[[xy(p) for p in h] for h in r.get('holes',[])])
def multi(r):return unary_union([region(v) for v in r['regions']])
def triangles(t):return [Polygon([xy(v) for v in tri]) for tri in t]
def independent_domain(project,owner):
    g=project['geometry_v2'];key=str(owner)
    if key in g['paths']:
        return unary_union([region(f['region']) for f in g['network']['faces'] if f['owner_object_id']==owner])
    return region(g['regions'][key]['region'])

def verify_layout(input_,result,source_project=None,owner=None):
    D=multi(input_['domain']);core=multi(result['core']);edge=multi(result['edge']);r=input_['recipe'];m=result['metrics'];eps=tolerance(D.area)
    if source_project is not None:close(D.symmetric_difference(independent_domain(source_project,owner)).area,0.,eps,'author domain exact')
    # Independently derive closed ring bevel buffer/strip intersection, not production core.
    e=r.get('edging');expected_edge=unary_union([]);edge_length=0.
    if e:
        lines=[]
        for p in polygons(D):
            lines.append(LineString(p.exterior.coords))
            if e['include_holes']:lines.extend(LineString(h.coords) for h in p.interiors)
        edge_length=sum(q.length for q in lines);expected_edge=D.intersection(unary_union([q.buffer(e['width_mm']/1000,join_style='bevel') for q in lines]))
    expected_core=D.difference(expected_edge)
    close(expected_edge.symmetric_difference(edge).area,0,eps,'edge geometry');close(expected_core.symmetric_difference(core).area,0,eps,'core geometry');close(m['edge_length_m'],edge_length,1e-5,'edge length')
    for key,v in [('domain_area_m2',D.area),('core_area_m2',expected_core.area),('edge_area_m2',expected_edge.area)]:close(m[key],v,eps,key)
    for a,b in zip(m['gross_layer_volumes_m3'],[D.area*t/1000 for t in [input_['top_thickness_mm'],*input_['layer_thicknesses_mm']]],strict=True):close(a,b,eps,'layer volume')
    if r['kind']=='loose':
        assert all(m[k] is None for k in ('tile_area_m2','joint_area_m2','blank_units','cut_units','offcut_area_m2'));assert not result['tiles'];close(m['top_net_volume_m3'],D.area*input_['top_thickness_mm']/1000,eps,'loose volume');return {'kind':'loose','domain':D.area,'core_area_m2':expected_core.area,'edge_area_m2':expected_edge.area,'edge_length_m':edge_length,'gross_layer_volumes_m3':m['gross_layer_volumes_m3'],'tile_counts':None}
    l,w=[v/1000 for v in r['format_mm']];gap=r['joint_mm']/1000;pattern={'stack':'stack','running_bond':'run','herringbone':'herringbone'}[r['pattern']]
    # The independently checked P2-canonical core is authoritative for unit counts.
    # Reclip its exact coordinates, not the pre-canonical GEOS edge buffer (roundoff can create phantom touched blanks).
    # For stack/run format x=length, y=width; modular herringbone accepts short then long.
    a,b=(w,l) if pattern=='herringbone' else (l,w)
    nominal=unit_grid(core,a,b,gap,xy(r['origin']),r['rotation_deg'],pattern,r['bond_fraction'],include_cells=True)
    full_units={k:v['unit'] for k,v in nominal.items() if v['unit']}
    q=quantity_summary(full_units,l*w);ref_joint=sum(p.area for v in nominal.values() for p in v['joint']);ref_tile=q['installed_m2']
    counts={'blank_units':q['blank_count'],'full_units':q['full_count'],'cut_units':q['cut_count'],'cut_pieces':sum(len(v) for v in full_units.values() if abs(sum(x.area for x in v)-l*w)>max(1.,l*w)*1e-9)}
    for key,value in counts.items():assert m[key]==value,(key,m[key],value)
    for key,value in [('tile_area_m2',ref_tile),('joint_area_m2',ref_joint),('blank_area_m2',q['blank_m2']),('offcut_area_m2',q['theoretical_offcut_m2']),('top_net_volume_m3',(ref_tile+edge.area)*input_['top_thickness_mm']/1000),('top_joint_void_m3',ref_joint*input_['top_thickness_mm']/1000)]:close(m[key],value,eps,key)
    spare=input_.get('spare_percent');assert m['spare_units']==(None if spare is None else math.ceil(counts['blank_units']*spare/100))
    coverage=multi(result['preview_coverage']) if result.get('preview_coverage') is not None else None
    preview=input_.get('preview');expected_preview=core if preview is None else core.intersection(box(*xy(preview['min']),*xy(preview['max'])))
    if coverage is not None:close(coverage.symmetric_difference(expected_preview).area,0,eps,'exact preview coverage')
    unit_tri=[];joint_tri=[];keys=set();max_piece_error=0.
    for t in result['tiles']:
        key=tuple(t['key'][k] for k in ('row','column','part'));assert key not in keys;keys.add(key)
        actual_u=triangles(t['unit_triangles']);actual_j=triangles(t['joint_triangles']);unit_tri+=actual_u;joint_tri+=actual_j
        # Near-zero independent cells from quantization can have no meaningful area.
        if key not in nominal:
            assert sum(x.area for x in actual_u+actual_j)<=1e-8,(key,'unexpected actual key');continue
        n=nominal[key];u=unary_union(actual_u);j=unary_union(actual_j);nu=unary_union(n['unit']);nj=unary_union(n['joint']);view_u=nu;view_j=nj
        if preview is not None:
            view_u=nu.intersection(expected_preview);view_j=nj.intersection(expected_preview)
        delta=u.symmetric_difference(view_u).area+j.symmetric_difference(view_j).area;max_piece_error=max(max_piece_error,delta)
        close(delta,0,1e-4,'actual tile pieces vs independent grid');close(t['net_area_m2'],nu.area,1e-4,'actual tile net');close(t['joint_area_m2'],nj.area,1e-4,'actual tile joint')
        # Exact connected positive-area polygons; GEOS does not merge point contacts.
        if nu.area>1e-8:assert t['piece_count']==len(n['unit']),(key,'connected pieces',t['piece_count'],len(n['unit']))
    rview=None
    if coverage is not None:
        rview=partition_report(coverage,unit_tri,joint_tri);
        for v in ('overlap_m2','outside_m2','missing_m2'):close(rview[v],0,eps,'preview '+v)
    report=partition_report(D,unit_tri,joint_tri,polygons(edge))
    if not result['preview_truncated']:
        for v in ('overlap_m2','outside_m2','missing_m2'):close(report[v],0,eps,v)
        absent=set(nominal)-keys
        assert sum(sum(x.area for x in nominal[k]['unit']+nominal[k]['joint']) for k in absent)<=eps,('missing actual cells',len(absent))
    return {'kind':r['kind'],'pattern':r['pattern'],'metrics':counts,'partition':report,'preview_truncated':result['preview_truncated'],'expected_preview_partition':rview,'max_cell_symdiff_m2':max_piece_error}

def semantic(p):
    """Monotone allocator highwaters not author state; normalize only known fields."""
    import copy
    p=copy.deepcopy(p);p.pop('next_id',None)
    if p.get('detail_v1'):
        p['detail_v1'].pop('next_layer_id',None);p['detail_v1'].pop('next_grade_control_id',None)
    if p.get('geometry_v2'):
        p['geometry_v2'].pop('counters',None)
    return p

def read(out,name):return json.load(open(out/name))
def tx(out,row,before=None):
    a=read(out,row['project']);u=read(out,row['undo']);r=read(out,row['redo'])
    assert semantic(a)==semantic(r),('redo mismatch',row)
    if before is not None:assert semantic(u)==semantic(before),('undo mismatch',row)
    return a,u,r

def verify_earthwork(data):
    D=multi(data['input']['domain']);E=data['existing_triangles'];P=data['proposed_triangles'];r=data['result'];ref=tin_overlay(E,P,D);eps=tolerance(D.area)
    for key in ('cut_m3','fill_m3','net_m3','covered_m2','uncovered_m2','max_grade_percent'):close(r[key],ref[key],eps,key)
    assert r['complete']==(ref['uncovered_m2']<=kernel_area_policy(D.area))
    close(ref['overlay_sum_m2'],ref['covered_m2'],eps,'overlay coverage')
    close(ref['triangle_overlap_m2'],0,eps,'source triangle overlap')
    shapes=[];cut=fill=0.
    for t in r['triangles']:
        plane=Polygon([xy(q) for q in t['xy']]);diff=np.asarray(t['proposed_z'])-np.asarray(t['existing_z']);assert np.isfinite(diff).all();assert min(diff)>=-1e-7 or max(diff)<=1e-7,('mixed sign actual triangle',diff)
        v=plane.area*diff.mean();cut+=max(0.,-v);fill+=max(0.,v);shapes.append(plane)
    U=unary_union(shapes);close(sum(x.area for x in shapes)-U.area,0,eps,'actual signed overlay overlap');close(U.difference(D).area,0,eps,'actual signed overlay outside');close(U.area,ref['covered_m2'],eps,'actual signed triangle coverage');close(cut,ref['cut_m3'],eps,'actual signed cut');close(fill,ref['fill_m3'],eps,'actual signed fill')
    return ref

def verify_grade(out,row):
    data=read(out,row['file']);ref=verify_earthwork(data);effect=read(out,row['affected']);before=read(out,row['before']);a=tx(out,row,before)[0]
    assert before['site']['terrain']==data['input']['existing'];assert a['site']['terrain']==data['input']['proposed'];assert before['detail_v1']['baseline']==a['detail_v1']['baseline'];assert before['geometry_v2']==a['geometry_v2'];assert before['composition_v1']==a['composition_v1'];assert before['asset_catalog_v1']==a['asset_catalog_v1'];assert before['records']==a['records']
    # Actual original and proposed hull difference cannot silently shrink exterior support.
    old=unary_union([Polygon(np.asarray(t)[:,:2]) for t in data['existing_triangles']]);new=unary_union([Polygon(np.asarray(t)[:,:2]) for t in data['proposed_triangles']]);close(old.symmetric_difference(new).area,0,tolerance(old.area),'terrain coverage changed')
    affected=multi(effect['affected']);outside=old.difference(affected);r=tin_overlay(data['existing_triangles'],data['proposed_triangles'],outside)
    close(r['max_abs_delta_m'],0,1e-6,'exterior changed elevation');close(r['cut_m3']+r['fill_m3'],0,1e-5,'exterior changed volume');close(effect['max_outside_delta_m'],r['max_abs_delta_m'],1e-6,'reported exterior proof')
    return {'earthwork':ref,'outside':r}

def _asset(p,id):return dict(p['records'])[id]['asset']
def _height_sampler(tris):
    v=np.asarray(tris,float);g=[Polygon(t[:,:2]) for t in v];tree=STRtree(g)
    def sample(at):
        q=np.asarray(at,float);pt=Point(at)
        for i in tree.query(pt.buffer(1e-8),predicate='intersects'):
            t=v[int(i)];u=np.linalg.solve((t[1:,:2]-t[0,:2]).T,q-t[0,:2]);
            if u.min()>=-1e-8 and u.sum()<=1+1e-8:return float(t[0,2]+u@(t[1:,2]-t[0,2]))
        return None
    return sample

def curve_reference(curve,stations,offset):
    """Independent high-resolution cubic arclength inverse, no production P2 flatten.
    Actual path90 uses lines and cubics. Error convergence 4096/8192 each cubic.
    """
    chunks=[];start=np.array(xy(curve['start']));total=0.
    for s in curve['segments']:
        end=np.array(xy(s['end']));kind=s['kind']
        if kind=='line': t=np.array([0.,1.]);pos=np.array([start,end]);controls=None
        elif kind=='cubic':
            controls=np.array([start,xy(s['c1']),xy(s['c2']),end]);t=np.linspace(0,1,8193);v=t[:,None];u=1-v;pos=u**3*controls[0]+3*u**2*v*controls[1]+3*u*v**2*controls[2]+v**3*controls[3]
        else:raise AssertionError('actual curved fixture unsupported segment '+kind)
        length=np.r_[0,np.cumsum(np.linalg.norm(np.diff(pos,axis=0),axis=1))];chunks.append((total,length,t,start,end,controls));total+=length[-1];start=end
    result=[]
    for station in stations:
        chunk=next((x for x in chunks if station<=x[0]+x[1][-1]),chunks[-1]);q,len_,ts,a,b,c=chunk;t=np.interp(station-q,len_,ts);u=1-t
        if c is None:p=a+(b-a)*t;d=b-a
        else:p=u**3*c[0]+3*u*u*t*c[1]+3*u*t*t*c[2]+t**3*c[3];d=3*(u*u*(c[1]-c[0])+2*u*t*(c[2]-c[1])+t*t*(c[3]-c[2]))
        d=d/np.linalg.norm(d);result.append(((p+offset*np.array([-d[1],d[0]])).tolist(),math.degrees(math.atan2(d[1],d[0]))))
    return total,result

def verify_planting_warnings(data,before,footprints):
    if 'planting_warnings' not in data:return None
    # Conservative circumscribed 32-gon per frozen B contract; not trunk/root data.
    def envelope(at,diameter):
        x,y=xy(at);rad=diameter*0.5/math.cos(math.pi/32);return Polygon([(x+rad*math.cos(math.tau*(i+.5)/32),y+rad*math.sin(math.tau*(i+.5)/32)) for i in range(32)])
    linked={r['plant']['source_concept'] for _,r in before['records'] if r['kind']=='plant'};env=[]
    for id,r in before['records']:
        if r['kind']=='plant':a=r['plant'];env.append((id,envelope(a['position'],a['planting_crown_m']),envelope(a['position'],a['mature_crown_m']),False))
        elif r['kind']=='symbol' and id not in linked:a=r['symbol'];p=envelope(a['position'],a['diameter_m']);env.append((id,p,p,True))
    expected={}
    for i,p in enumerate(footprints):
        for id,a,b,conceptual in env:
            area=p.intersection(b).area
            if area>1e-7:expected[i,id]=(p.intersection(a).area,area,conceptual)
    actual={(v['station_index'],v['plant_id']):v for v in data['planting_warnings']};assert set(actual)==set(expected),('planting warning keys',set(expected)-set(actual),set(actual)-set(expected))
    for key,(a,b,c) in expected.items():
        w=actual[key];close(w['planting_overlap_m2'],a,1e-5,'planting envelope area');close(w['mature_overlap_m2'],b,1e-5,'mature envelope area');assert w['conceptual']==c
    return len(actual)

def verify_array_data(data,before,applied=None,moving=()):
    # Actual chosen C path6 is line-only. Curves must use an independent dense parameter integration test (not this one).
    g=before['geometry_v2'];curve=g['paths'][str(data['path'])]['curve'];line=[xy(curve['start']),*[xy(s['end']) for s in curve['segments']]];curved=any(s['kind']!='line' for s in curve['segments']);length=curve_reference(curve,[],0.)[0] if curved else LineString(line).length
    proto=_asset(before,data['prototype']);w=proto['width_m'];d=proto['depth_m'];count=math.floor((length-data['end_offset_m']-data['start_m'])/data['spacing_m'])+1
    expected=[data['start_m']+i*data['spacing_m'] for i in range(count)];assert len(data['poses'])==count
    poses=curve_reference(curve,expected,data['lateral_m'])[1] if curved else compare_stations(line,expected,data['lateral_m']);domain=independent_domain(before,g['site_region']);obstacles=[]
    for i,r in before['records']:
        if r['kind']=='detailed_asset' and i not in moving:
            a=r['asset'];obstacles.append(oriented_footprint(xy(a['position']),a['width_m'],a['depth_m'],a['yaw_deg']))
    for i in g['exclusions']:obstacles.append(independent_domain(before,i))
    footprint=[];issues=[];sample_relief=[];has_relief=all('footprint_sample_relief_m' in p for p in data['poses']);height=_height_sampler(data['terrain_xyz'])
    for k,(act,(pos,yaw)) in enumerate(zip(data['poses'],poses,strict=True)):
        close(act['station_m'],expected[k],1e-5,'station');assert act['index']==k;close(math.dist(xy(act['position']),pos),0,0.0005 if curved else 1e-5,'station pose');ref_yaw=(yaw if data['align_tangent'] else 0)+data['yaw_offset_deg'];close(abs((act['yaw_deg']-ref_yaw+180)%360-180),0,0.05 if curved else 1e-5,'station tangent yaw')
        p=oriented_footprint(xy(act['position']),w,d,act['yaw_deg']);close(p.symmetric_difference(region(act['footprint'])).area,0,1e-5,'oriented footprint');footprint.append(p);i=[]
        if p.difference(domain).area>kernel_area_policy(p.area):i.append('outside_boundary')
        if any(p.intersection(o).area>kernel_area_policy(p.area) for o in obstacles):i.append('collision')
        z=height(xy(act['position']));zs=[z,*[height(q) for q in list(p.exterior.coords)[:-1]]];zout=any(q is None for q in zs)
        expected_relief=None if zout else max(zs)-min(zs);recorded_relief=act.get('footprint_sample_relief_m')
        if 'footprint_sample_relief_m' in act:
            if expected_relief is None:assert recorded_relief is None,('unexpected relief with incomplete TIN support',act)
            else:assert recorded_relief is not None;close(recorded_relief,expected_relief,1e-6,'native sampled footprint relief')
        if expected_relief is not None:sample_relief.append(expected_relief)
        if zout:i.append('outside_terrain')
        if act['elevation_m'] is not None and z is not None:close(act['elevation_m'],z,1e-6,'actual TIN elevation')
        issues.append(i)
    for i,p in enumerate(footprint):
        for j in range(i+1,len(footprint)):
            if p.intersection(footprint[j]).area>kernel_area_policy(p.area):
                if 'overlap_candidate' not in issues[i]:issues[i].append('overlap_candidate')
                if 'overlap_candidate' not in issues[j]:issues[j].append('overlap_candidate')
    for act,i in zip(data['poses'],issues,strict=True):assert sorted(act['issues'])==sorted(i),('pose issues',act,i)
    assert data['can_apply']==(all(not i for i in issues) and len(issues)>0)
    if applied is not None:
        ids=data['ids'];assert len(ids)==len(expected) and len(set(ids))==len(ids);pins={x['object_id']:x['identity'] for x in applied['asset_catalog_v1']['bindings']};prototype_pin=pins[data['prototype']]
        for id,act in zip(ids,data['poses'],strict=True):
            a=_asset(applied,id);assert pins[id]==prototype_pin;assert [a[k] for k in ('width_m','depth_m','height_m')]==[proto[k] for k in ('width_m','depth_m','height_m')];close(math.dist(xy(a['position']),xy(act['position'])),0,1e-6,'applied position')
        assert _asset(applied,data['prototype'])==proto
    return {'count':count,'issues':sum(bool(i) for i in issues),'can_apply':data['can_apply'],'planting_warnings':verify_planting_warnings(data,before,footprint),'independent_max_sampled_relief_m':max(sample_relief,default=None),'native_sampled_relief_checked':has_relief}

def verify_array(out,row):
    before=read(out,row['before']);applied=tx(out,row,before)[0];a=verify_array_data(read(out,row['file']),before,applied);bad=verify_array_data(read(out,row['negative']),before);assert bad['issues']>0 and not bad['can_apply'];curve=verify_array_data(read(out,row['curved']),before);assert curve['can_apply']
    align=row['alignment'];bd=read(out,align['before']);ad=tx(out,align,bd)[0];d=read(out,align['file']);rev=verify_array_data(d,bd,ad,moving=d['ids']);assert all(_asset(bd,i)['source_concept']==_asset(ad,i)['source_concept'] for i in d['ids']);assert set(dict(bd['records']))==set(dict(ad['records']));return {'array':a,'negative':bad,'curved':curve,'aligned':rev}

def verify_portable(out,index):
    import importlib.util,hashlib
    path=Path(__file__).parent.parent/'p4/oracle.py';spec=importlib.util.spec_from_file_location('independent_p4_oracle',path);m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
    bundle=(out/'C-complete.ltp').read_bytes();assert hashlib.sha256(bundle).hexdigest()==index['bundle_sha256'];raw,packages=m.ltp_bytes(bundle);assert raw==(out/'C-restored.json').read_bytes();assert hashlib.sha256(raw).hexdigest()==index['raw_sha256']
    pr=json.loads(raw);deps={x['identity']['package_sha256'] for x in pr['asset_catalog_v1']['versions']}|{x['identity']['package_sha256'] for x in pr['detail_v1']['material_pins']};assert set(packages)==deps
    files={hashlib.sha256(x.read_bytes()).hexdigest():x.read_bytes() for x in (out/'clean-lib').glob('*.lta')};assert files==packages
    return {'dependency_count':len(deps),'raw_sha256':index['raw_sha256'],'bundle_sha256':index['bundle_sha256']}

def main():
    p=argparse.ArgumentParser();p.add_argument('output',type=Path);args=p.parse_args();out=args.output
    index=json.load(open(out/'index.json'));reports=[]
    for row in index['layouts']:
        data=json.load(open(out/row['file']));project=json.load(open(out/row['project']))
        r=verify_layout(data['input'],data['result'],project,row['owner']);
        if 'undo' in row:
            before=read(out,row['before']);after=tx(out,row,before)[0]
            assert before['site']==after['site'] and before['composition_v1']==after['composition_v1'] and before['asset_catalog_v1']==after['asset_catalog_v1']
            for key in ('paths','regions'):
                assert all(v==after['geometry_v2'][key][k] for k,v in before['geometry_v2'][key].items()),('canonical author changed',row['name'],key)
            assert before['geometry_v2']['network']==after['geometry_v2']['network']
            assert all(x in after['records'] for x in before['records']),('source record changed',row['name'])
            assignment=next(x for x in after['detail_v1']['assignments'] if x['owner_id']==row['owner']);assert assignment['source_id']==row['source'];assert len({x['id'] for x in assignment['layers']})==len(assignment['layers'])
            mapping=assignment['layers'][0]['material'];assert mapping['kind']=='package' and mapping['identity']['package_sha256']=='536e4881719a2ec4c569c5a9da1469ef81c87d903d268f31989b315b6f1f0de2';assert mapping['mapping']['repeat_m']==[1.25,.75] and mapping['mapping']['rotation_deg']==23.
        reports.append({'name':row['name'],**r});print('PASS',row['name'],r['pattern'] if 'pattern'in r else 'loose')
    if index.get('analytical'):
        d=verify_earthwork(read(out,index['analytical']['file']));close(d['cut_m3'],1.,1e-9,'analytic cut');close(d['fill_m3'],1.,1e-9,'analytic fill');reports.append({'name':'analytic-cross-zero',**d});print('PASS analytic cross-zero')
    if index['grade']:reports.append({'name':'C-grade',**verify_grade(out,index['grade'])});print('PASS C grade')
    for d in index.get('alternatives',[]):reports.append({'name':d['name'],**verify_grade(out,d)});print('PASS',d['name'])
    if index.get('dwg'):
        d=index['dwg'];reports.append({'name':'DWG-grade',**verify_grade(out,d)});assert __import__('hashlib').sha256((out/'survey-own.dwg').read_bytes()).hexdigest()==d['source_sha256'];print('PASS own DWG grade')
    if index['array']:reports.append({'name':'C-array',**verify_array(out,index['array'])});print('PASS C array')
    reports.append({'name':'portable closure',**verify_portable(out,index)});print('PASS portable closure')
    assert not index['failures'],index['failures']
    print(json.dumps(reports,indent=2))
if __name__=='__main__':main()
