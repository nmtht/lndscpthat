"""Independent check of real emitted P6 author architecture geometry, not renderer proxies."""
import json, math, sys
from pathlib import Path
import numpy as np

def key(x):return tuple(x[k] for k in ('stem','primary','secondary'))
def leaf_key(x):return (*key(x['branch']),x['index'])
def close(a,b,eps,msg):assert np.max(np.abs(np.asarray(a)-np.asarray(b)))<=eps,(msg,a,b,eps)
def smooth(t):t=min(1.,max(0.,t));return t*t*(3-2*t)
def distance_polyline(p,points):
    d=np.diff(points,axis=0);q=p-points[:-1];t=np.clip((q*d).sum(axis=1)/(d*d).sum(axis=1),0,1)
    return float(np.min(np.linalg.norm(q-t[:,None]*d,axis=1)))

def verify(input_,output):
    g=input_['growth'];p=input_['phenology'];r=input_['recipe'];day=input_['day_of_year']
    t=smooth(g['age_years']/g['growth_years'])
    h=g['planting_height_m']+(g['mature_height_m']-g['planting_height_m'])*t;c=g['planting_crown_m']+(g['mature_crown_m']-g['planting_crown_m'])*t
    close(output['height_m'],h,1e-8,'independent growth height');close(output['crown_m'],c,1e-8,'independent growth crown')
    leaf=1. if p['kind']=='evergreen' else smooth((day-p['leaf_on_start'])/(p['leaf_on_end']-p['leaf_on_start']))*(1-smooth((day-p['autumn_start'])/(p['leaf_off_end']-p['autumn_start'])))
    a,b=p.get('bloom_start'),p.get('bloom_end')
    flower=0. if a is None else smooth((day-a)/(b-a)*5)*smooth((b-day)/(b-a)*5)
    close(output['leaf_fraction'],leaf,1e-8,'independent leaf phenology');close(output['flower_fraction'],flower,1e-8,'independent bloom')
    branches=output['branches'];leaves=output['leaves'];keys={key(x['key']):x for x in branches}
    assert len(keys)==len(branches) and len(set(leaf_key(v['key']) for v in leaves))==len(leaves)
    assert sum(x['parent'] is None for x in branches)==r['stem_count']
    corners=[];radial=0.;max_attach_error=0.;max_leaf_error=0.;root_count=0
    for x in branches:
        k=key(x['key']);ps=np.asarray(x['points']);rs=np.asarray(x['radii_m'])
        assert ps.ndim==2 and ps.shape[1]==3 and np.isfinite(ps).all() and ps.shape[0]==len(rs)>=2 and np.all(np.linalg.norm(np.diff(ps,axis=0),axis=1)>1e-10)
        assert np.isfinite(rs).all() and np.all(rs>0) and np.max(np.diff(rs))<=1e-9
        if x['parent'] is None:
            assert k[1:]==(0,0);assert x['attach_index'] is None;close(ps[0],[0,0,0],1e-8,'root pivot');root_count+=1
        else:
            k2=key(x['parent']);assert k2 in keys and k2!=k
            parent=keys[k2];i=x['attach_index'];assert 0<i<len(parent['points'])-1
            e=np.linalg.norm(ps[0]-parent['points'][i]);max_attach_error=max(max_attach_error,e);assert e<=1e-8
            assert rs[0]<=parent['radii_m'][i]+1e-8
            assert k2==(k[0],0,0) if k[2]==0 else k2==(k[0],k[1],0)
        low=ps-rs[:,None];low[:,1]=np.maximum(low[:,1],0.);high=ps+rs[:,None]
        corners.extend(low.tolist());corners.extend(high.tolist())
        radial=max(radial,float(np.max(np.linalg.norm(ps[:,[0,2]],axis=1)+rs)))
    active=flowers=0
    for l in leaves:
        b=keys[key(l['key']['branch'])];pos=np.asarray(l['position']);d=np.asarray(l['direction']);s=np.asarray(l['side'])
        close(np.linalg.norm(d),1,1e-8,'leaf direction');close(np.linalg.norm(s),1,1e-8,'leaf side');close(d@s,0,1e-8,'leaf basis')
        assert l['length_m']>0 and l['half_width_m']>0 and np.isfinite([l['length_m'],l['half_width_m']]).all()
        e=distance_polyline(pos,np.asarray(b['points']));max_leaf_error=max(max_leaf_error,e);assert e<=1e-8
        if l['active']:active+=1;flowers+=int(l['kind']=='flower')
        for v in (0.,1.):
            for u in (-1.,1.):
                q=pos+d*l['length_m']*v+s*l['half_width_m']*u
                corners.append(q.tolist());radial=max(radial,float(np.linalg.norm(q[[0,2]])))
    a=np.asarray(corners);mn=a.min(axis=0);mx=a.max(axis=0)
    close(mn,output['bounds_min'],1e-7,'actual full envelope min');close(mx,output['bounds_max'],1e-7,'actual full envelope max')
    assert abs(mx[1]-h)<=.015*h+1e-7,'actual architecture height mismatch'
    # C circular exclusion radius requirement. Ask A to explicitly freeze radial envelope convention.
    assert radial<=c/2+1e-7,('root-centered crown exceeded',radial,c/2)
    if leaf==0 and flower==0:assert active==0
    if r['form']=='conifer' and r['leaf_density']>0:assert leaves and all(x['kind']=='needle' for x in leaves) and active==len(leaves)
    return {'branches':len(branches),'leaves':len(leaves),'active_leaves':active,'active_flowers':flowers,'roots':root_count,'max_attach_error_m':max_attach_error,'max_leaf_attachment_error_m':max_leaf_error,'height_m':h,'crown_m':c,'actual_radial_extent_m':radial,'radial_over_declared_radius_m':radial-c/2,'bounds_min':mn.tolist(),'bounds_max':mx.tolist()}

def verify_sequence(rows):
    report=[]
    for x in rows:report.append({'name':x['name'],**verify(x['input'],x['geometry'])})
    by={x['name']:x for x in rows}
    # Same maturity and seed through seasonal views: structural data must be exactly unchanged;
    # leaves actual positions/keys stable, only mask/color seasonal.
    for form in ('broadleaf','conifer','shrub','herbaceous'):
        a=by.get(form+'-summer');b=by.get(form+'-winter')
        if a and b:
            x,y=a['geometry'],b['geometry'];assert x['branches']==y['branches']
            strip=lambda l:{k:v for k,v in l.items() if k not in ('active','color')}
            assert [strip(l) for l in x['leaves']]==[strip(l) for l in y['leaves']]
            young=by.get(form+'-young')
            if young:assert set(key(q['key']) for q in young['geometry']['branches'])<=set(key(q['key']) for q in x['branches']) and len(young['geometry']['branches'])<len(x['branches'])
    return report
if __name__=='__main__':print(json.dumps(verify_sequence(json.loads(Path(sys.argv[1]).read_text())),indent=2))
