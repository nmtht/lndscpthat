"""Audit actual native Bevy mesh UV and installed exact material roles; no renderer code import."""
import argparse,hashlib,importlib.util,json,math
from pathlib import Path
import numpy as np
from PIL import Image
import io

def main():
    parser=argparse.ArgumentParser();parser.add_argument('witness',type=Path);parser.add_argument('packages',type=Path);args=parser.parse_args()
    spec=importlib.util.spec_from_file_location('p4_independent_oracle',Path(__file__).parent.parent/'p4/oracle.py');m=importlib.util.module_from_spec(spec);spec.loader.exec_module(m)
    packages={}
    for f in args.packages.glob('*.lta'):
        raw=f.read_bytes();manifest,payloads=m.lta_bytes(raw);packages[hashlib.sha256(raw).hexdigest()]=(manifest,payloads)
    witnesses=0;samples=0;err=0.;roles_count=0.;seen=set();size_proofs=[]
    for line in args.witness.read_text().splitlines():
        if not line.strip():continue
        row=json.loads(line);witnesses+=1
        for draw in row['draws']:
            identity=draw['identity'];digest=identity['package_sha256'];manifest,payloads=packages[digest];assert manifest['kind']=='material';seen.add(digest)
            expected={}
            for role in ('base_color','metallic_roughness','normal','occlusion','emissive'):
                name=manifest['material'].get(role+'_texture');
                if name:
                    b=payloads[name];size=Image.open(io.BytesIO(b)).size;expected[role]=(hashlib.sha256(b).hexdigest(),size,role in ('base_color','emissive'))
            actual={r['role']:(r['source_sha256'],(r['width'],r['height']),r['srgb']) for r in draw['texture_roles']};assert actual==expected,(actual,expected);roles_count+=len(actual)
            q=draw['mapping'];repeat=np.asarray(q['repeat_m']);anchor=np.array([q['origin_xy']['x'],q['origin_xy']['y']]);ang=math.radians(q['rotation_deg']);c=math.cos(ang);s=math.sin(ang);R=np.array([[c,s],[-s,c]])
            actual_samples=draw['samples'];assert actual_samples and draw['triangles']>0
            for v in actual_samples:
                world=np.array(v['world_xy']);local=v['local_xyz'];frame=row['anchor'];assert max(abs(world[0]-(frame['x']+local[0])),abs(world[1]-(frame['y']-local[2])))<1e-8
                expected_uv=(R@(world-anchor))/repeat;uv=np.asarray(v['uv0']);delta=expected_uv-uv;integer=np.rint(delta);e=float(np.max(abs(delta-integer)));err=max(err,e);assert e<=0.0005,('metric UV repeat error',e,v,q)
                assert np.max(abs(delta-np.asarray(v['integer_repeat_offset'])))<=1e-6;samples+=1
            size_proofs.append({'owner':draw['owner_id'],'near':draw['near'],'triangles':draw['triangles'],'repeat_m':q['repeat_m']})
    assert witnesses and samples and '536e4881719a2ec4c569c5a9da1469ef81c87d903d268f31989b315b6f1f0de2' in seen,'missing real P4 material native witness'
    print(json.dumps({'status':'PASS actual native UV','rows':witnesses,'samples':samples,'max_uv_period_error':err,'role_checks':int(roles_count),'packages':sorted(seen),'draws':size_proofs},indent=2))
if __name__=='__main__':main()
