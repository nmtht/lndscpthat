"""Independent actual P4 DTO and native persistence cross-check, no project APIs.
Compare original GLB/IES/PBR source bytes and LTA/LTP framing independently.
"""
from pathlib import Path
import argparse,json,sys,math,hashlib
import numpy as np
from oracle import geometry, image_summary,photometry,sha,lta_bytes,ltp_bytes


def diff(a,b,tol,label):
    x,y=np.array(a,dtype=np.float64),np.array(b,dtype=np.float64);assert x.shape==y.shape,(label,x.shape,y.shape);e=float(np.max(np.abs(x-y))) if x.size else 0.;assert e<=tol,(label,e,tol);return e

def compare_texture(act,expected,source_images,srgb=None):
    if expected is None:assert act is None;return 0
    assert act is not None
    h=expected['image'] if 'image' in expected else expected['sha256'];s=source_images[h];assert act['sha256']==h and act['dimensions']==s['dimensions']
    assert act['srgb']==(expected['srgb'] if 'srgb'in expected else srgb)
    if s['format']=='PNG':assert act['rgba_sha256']==s['rgba_sha256'];return 0
    # JPEG independent decoders can differ in IDCT/upsampling by a few LSBs.
    return max(diff(act['selected_rgba'][k],v,5,'JPEG pixel decode '+k) for k,v in s['selected_rgba'].items())

def decoded_row(r,source,packages):
    d=source/r['file'];b=(packages/(r['file']+'.lta')).read_bytes();m,payloads=lta_bytes(b);assert r['raw_sha256']==sha(b)==r['identity']['package_sha256']; assert m==json.load(open(d/'manifest.json')); assert all(v==(d/n).read_bytes() for n,v in payloads.items())
    # serde_json::to_value inside the diagnostic expands typed f32 LOD
    # threshold into its exact f64 numeric representation; wire serialization
    # separately verified byte-exact by the independent LTA/CLI audit. Compare
    # this known typed field at f32 value, not widened tolerance or all floats.
    import copy
    dto_manifest=copy.deepcopy(m)
    if dto_manifest['model']:
        for q in dto_manifest['model']['lods']:q['min_screen_fraction']=float(np.float32(q['min_screen_fraction']))
    assert r['manifest']==dto_manifest,"decoded manifest differs beyond exact typed f32 representation"
    expected_model='Present' if m['model'] else ('NotApplicable' if m['kind']=='material' else 'Missing');expected_ies='Present' if m['photometry'] else ('Missing' if m['kind']=='lamp' else 'NotApplicable');assert r['model_status']==expected_model and r['photometry_status']==expected_ies
    maxima={'positions_m':0.,'normals':0.,'tangents':0.,'uv':0.,'jpeg_sample_lsb':0.}; totals={'vertices':0,'triangles':0,'source_degenerate_triangles':0}; models=m['model']['lods'] if m['model'] else [];assert len(models)==len(r['models'])
    fields=['base_color_texture','metallic_roughness_texture','normal_texture','occlusion_texture','emissive_texture']
    for lod,ac in zip(models,r['models']):
        e=geometry(d/lod['resource'],include_arrays=True);pivot=np.array(m['model']['pivot_m']);assert abs(ac['min_screen_fraction']-lod['min_screen_fraction'])<1e-6;diff(ac['min'],np.array(e['min'])-pivot,2e-5,'AABB min');diff(ac['max'],np.array(e['max'])-pivot,2e-5,'AABB max');diff(ac['dimensions_m'],e['dimensions_m'],3e-5,'physical dims XZY');diff(ac['base_pivot_m'],np.zeros(3),3e-5,'normalized pivot');assert len(ac['primitives'])==len(e['primitives']); assert len(ac['materials'])==len(e['materials'])+1
        for a,p in zip(ac['primitives'],e['primitives']):
            assert a['material_index']==p['material'];assert np.array_equal(np.array(a['indices']),p['indices']);totals['triangles']+=len(a['indices'])//3;totals['vertices']+=len(a['positions']);totals['source_degenerate_triangles']+=p['degenerate_triangles'];
            for key,x,y,t in [('positions_m',a['positions'],p['positions']-pivot,2e-5),('normals',a['normals'],p['normals'],3e-6),('uv',a['uv0'],p['uv'],2e-6),('tangents',a['tangents'],p['tangents'],5e-6)]:
                if y is None:assert x is None
                else:maxima[key]=max(maxima[key],diff(x,y,t,key))
            # Surface area from actual triangles after pivot, compared original
            # raw world geometry (float32 native representation tolerance).
            pts=np.array(a['positions']);tri=pts[np.array(a['indices'])].reshape(-1,3,3);area=float((np.linalg.norm(np.cross(tri[:,1]-tri[:,0],tri[:,2]-tri[:,0]),axis=1)*.5).sum());assert abs(area-p['surface_area'])<=max(1e-5,p['surface_area']*8e-6),(area,p['surface_area'])
        images={s['sha256']:s for s in e['images']}
        for a,v in zip(ac['materials'],e['materials']):
            for k in ['base_color','metallic','roughness','emissive']:diff(a[k],v[k],1e-6,'PBR factors')
            assert a['alpha_mode']==v['alpha_mode'] and a['double_sided']==v['double_sided'];
            for f in fields:maxima['jpeg_sample_lsb']=max(maxima['jpeg_sample_lsb'],compare_texture(a[f],v[f],images))
    if m['material']:
        a=r['material'];v=m['material'];assert a is not None;images={sha(b):image_summary(b) for n,b in payloads.items() if n.endswith(('.png','.jpg','.jpeg'))}
        for k in ['base_color','metallic','roughness','emissive','alpha_cutoff']:diff(a[k],v[k],1e-6,'standalone material')
        assert a['alpha_mode']==v['alpha_mode']and a['double_sided']==v['double_sided']
        for f in fields:
            h=sha(payloads[v[f]]) if v[f] is not None else None;maxima['jpeg_sample_lsb']=max(maxima['jpeg_sample_lsb'],compare_texture(a[f],{'sha256':h} if h else None,images,srgb=f in ('base_color_texture','emissive_texture')))
    else:assert r['material'] is None
    if m['photometry']:
        a=r['photometry'];v=photometry(payloads[m['photometry']['resource']]);assert a['version']==v['header'] and a['units']==v['units'] and a['lamp_count']==v['lamp_count'];diff(a['dimensions_m'],np.array(v['dimensions'])*(.3048 if v['units']==1 else 1),1e-12,'IES metre conversion');diff(a['vertical_angles'],v['vertical_angles'],0,'vertical exact');diff(a['horizontal_angles'],v['horizontal_angles'],0,'horizontal exact');diff(a['candela'],np.array(v['candela_raw']).ravel(),0,'raw candela');assert a['multiplier']==v['candela_multiplier'] and a['input_watts']==v['input_watts'] and a['lumens_per_lamp']==v['lumens_per_lamp'];c=np.array(v['candela_scaled']);
        for sample in a['samples']:
            h,vv=sample['h']%360,sample['v'];
            if not v['vertical_angles'][0]<=vv<=v['vertical_angles'][-1]:assert sample['candela'] is None
            else:
                z=np.interp(h,v['horizontal_angles'],[np.interp(vv,v['vertical_angles'],row) for row in c]);assert abs(z-sample['candela'])<1e-9,(sample,z)
    else:assert r['photometry'] is None
    return {'case':r['file'],'status':'PASS',**totals,'max_errors':maxima,'model_status':expected_model,'photometry_status':expected_ies}


def transactions(out,src,packages):
    t=json.load(open(out/'transaction-report.json'));assert t['status']=='PASS' and t['source_sha256']==sha(src.read_bytes());old=json.load(open(src));mig=json.load(open(out/'migrated18.json'));assert old['schema_version']==17 and mig['schema_version']==18;receipt=mig['asset_catalog_v1']['migration_receipt'];assert receipt=={'source_schema':17,'source_size_bytes':src.stat().st_size,'source_sha256':sha(src.read_bytes())};old0=old.copy();old0['schema_version']=18;old0['asset_catalog_v1']=mig['asset_catalog_v1'];assert mig==old0, 'migration exact old project values';assert not mig['asset_catalog_v1']['versions'] and not mig['asset_catalog_v1']['bindings'];
    raw=(out/'final18.json').read_bytes();final=json.loads(raw);assert sha(raw)==t['final_sha256'];
    for k in ['geometry_v2','composition_v1','site','entities','crs','frame','units']:assert final[k]==mig[k],('old preserved',k)
    orig_records=dict(mig['records']);new_records=dict(final['records']);assert all(new_records[k]==v for k,v in orig_records.items());
    for n in ['before-upgrade','after-upgrade','after-undo','after-redo']:
        q=json.load(open(out/(n+'.json')));assert q['geometry_v2']==mig['geometry_v2'] and q['composition_v1']==mig['composition_v1']
    def normalized(n):q=json.load(open(out/(n+'.json')));q.pop('next_id');return q
    assert normalized('before-upgrade')==normalized('after-undo') and normalized('after-upgrade')==normalized('after-redo')
    for k in ['before_upgrade','after_upgrade','priced']:
        a=t[k];assert a['id']==t['base_id'] and a['detail']['source_concept']==t['source_concept'];assert a['detail']['position']=={'x':22.5,'y':25.5} and a['detail']['yaw_deg']==90 and a['dimensions']==[2.,.6,.95];assert abs(a['area_m2']-1.2)<1e-12 and a['count']==1
        pts=a['footprint'];expect=[[22.5+.3,25.5-1],[22.5+.3,25.5+1],[22.5-.3,25.5+1],[22.5-.3,25.5-1]];diff([[x['x'],x['y']] for x in pts],expect,1e-10,'native plan footprint 90deg')
    assert t['before_upgrade']['identity']['package_sha256']==sha((packages/'bench-v1.lta').read_bytes()) and t['after_upgrade']['identity']['package_sha256']==sha((packages/'bench-v2.lta').read_bytes()) and t['priced']['identity']['package_sha256']==sha((packages/'bench-v3-priced.lta').read_bytes())
    assert t['priced']['declared_price']['amount']==1234.5 and t['priced']['declared_price']['as_of']=='2027-01-02';assert t['peer_before']['id']==t['peer_v2']['id']==t['peer_replaced']['id']==t['peer_id'];assert t['peer_replaced']['identity']['package_sha256']==sha((packages/'real-picnic.lta').read_bytes())
    j,pk=ltp_bytes((out/'complete-project.ltp').read_bytes());assert j==raw and sha((out/'complete-project.ltp').read_bytes())==t['bundle_sha256'];pins=final['asset_catalog_v1']['versions'];assert set(pk)=={v['identity']['package_sha256'] for v in pins}; assert all(lta_bytes(pk[v['identity']['package_sha256']])[0]==v['manifest'] for v in pins)
    # Exact independent library filenames and bytes, sorted version key.
    for v in pins:
        i=v['identity'];ver=i['version'];key=sha(f"{i['asset_id']}\0{i['variant_id']}\0{ver['major']}.{ver['minor']}.{ver['patch']}".encode());name=key+'-'+i['package_sha256']+'.lta';assert (out/'clean-library'/name).read_bytes()==pk[i['package_sha256']]
    assert len(list((out/'clean-library').glob('*.lta')))==len(pk);assert len(list((out/'conflict-library').glob('*.lta')))==1;assert next((out/'conflict-library').glob('*.lta')).read_bytes()==(packages/'bench-v1-collision.lta').read_bytes()
    j,p2=ltp_bytes((out/'portable-small.ltp').read_bytes());assert j==(out/'portable-small.json').read_bytes() and sha(j)==t['small_project_sha256'];assert sha((out/'portable-small.ltp').read_bytes())==t['small_bundle_sha256'];assert set(p2)=={sha((packages/n).read_bytes()) for n in ['bench-v1.lta','bench-v2.lta','qa-lamp.lta']}
    return {'status':'PASS','source_p3_sha256':sha(src.read_bytes()),'migrated_fields_exact':True,'source_existing_records_exact':len(orig_records),'original_paths_regions_compositions_exact':True,'undo_redo_values_exact_except_next_id_highwater':True,'native_manual_pose_dims_ids_and_price_exact':True,'complete_bundle_sha256':t['bundle_sha256'],'complete_dependencies':len(pk),'clean_install_exact_closure':True,'conflict_library_unchanged':True,'small_bundle_sha256':t['small_bundle_sha256'],'small_dependencies':len(p2),'native_failure_assertions':t['negative'],'read_only':t['read_only']}

if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('actual_dir',type=Path);p.add_argument('source_dir',type=Path);p.add_argument('package_dir',type=Path);p.add_argument('p3_source',type=Path);a=p.parse_args();rows=[]
    for f in sorted(a.actual_dir.glob('decoded-*.json')):
        if f.name=='decoded-index.json':continue
        try:r=decoded_row(json.load(open(f)),a.source_dir,a.package_dir)
        except Exception as e:r={'case':f.stem,'status':'FAIL','error':str(e)}
        print(r['case'],r['status'],file=sys.stderr,flush=True);rows.append(r)
    try:t=transactions(a.actual_dir,a.p3_source,a.package_dir)
    except Exception as e:t={'status':'FAIL','error':str(e)}
    result={'status':'PASS' if rows and all(x['status']=='PASS' for x in rows) and t['status']=='PASS' else 'FAIL','decoded':rows,'transactions':t};print(json.dumps(result,ensure_ascii=False,indent=2));sys.exit(result['status']!='PASS')
