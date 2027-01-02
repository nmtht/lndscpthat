"""Run the actual already-built lta CLI; independent package byte check + bounded negatives."""
from pathlib import Path
import copy, hashlib, json, os, shutil, struct, subprocess, tempfile, time, sys
from oracle import lta_bytes,sha
from make_fixtures import encode_glb,png


def run_cli(exe,args,timeout=40):
    t=time.monotonic(); p=subprocess.run([str(exe),*map(str,args)],capture_output=True,timeout=timeout);return {'exit':p.returncode,'stdout':p.stdout.decode(errors='replace'),'stderr':p.stderr.decode(errors='replace'),'wall_s':time.monotonic()-t}

def snapshot(root):return {str(p.relative_to(root)):sha(p.read_bytes()) for p in root.rglob('*') if p.is_file() and not p.is_symlink()}

def check(exe,source,positive,out):
    exe=exe.resolve();source=source.resolve();positive=positive.resolve();out=out.resolve();out.mkdir();tests=[]
    def record(x):tests.append(x);print(x['case'],x['status'],flush=True); (out/'progress.json').write_text(json.dumps(tests,ensure_ascii=False,indent=2)+'\n')
    for p in sorted(positive.glob('*.lta')):
        d=source/p.stem;b=p.read_bytes();m,r=lta_bytes(b);orig=json.loads((d/'manifest.json').read_text());assert m==orig and all(v==(d/n).read_bytes() for n,v in r.items());v=run_cli(exe,['validate',p]);h,_,j=v['stdout'].partition('\n');assert v['exit']==0 and sha(b)==h and json.loads(j)==m
        # Deterministic second actual pack; duplicate bytes deleted after hash
        # comparison, original evidence untouched. Existing destination no-clobber.
        with tempfile.TemporaryDirectory(dir=out) as tmp:
            dest=Path(tmp)/'repeat.lta';p2=run_cli(exe,['pack',d/'manifest.json',d,dest]);assert p2['exit']==0 and dest.read_bytes()==b;original=dest.read_bytes();r2=run_cli(exe,['pack',d/'manifest.json',d,dest]);assert r2['exit']!=0 and dest.read_bytes()==original
        record({'case':p.stem,'category':'positive','status':'PASS','sha256':sha(b),'bytes':len(b),'resources':len(r),'assertions':['independent exact manifest/payload','actual validate digest','repeated pack byte-identical','existing destination unchanged/no-clobber']})
    sandbox=out/'isolated';sandbox.mkdir();sentinel=out/'sentinel.bin';sentinel.write_bytes(b'P4 independent sentinel, outside import root; no access intended\n');sentinel_sha=sha(sentinel.read_bytes())
    # Each negative uses its own fresh disposable copy of a small synthetic
    # package root; exact source never mutated. Assertion CLI exits with normal
    # error (not signal), no output, no mutation to source or sentinel.
    def negative(name,base='bench-v1',manifest=None,mutate=None):
        d=sandbox/name;shutil.copytree(source/base,d);m=json.loads((d/'manifest.json').read_text())
        if manifest:manifest(m)
        if mutate:mutate(d,m)
        (d/'manifest.json').write_text(json.dumps(m,ensure_ascii=False,allow_nan=True));before=snapshot(d);dest=d/'should-not-exist.lta';v=run_cli(exe,['pack',d/'manifest.json',d,dest]);good=v['exit']>0 and not dest.exists() and before==snapshot(d) and sha(sentinel.read_bytes())==sentinel_sha
        record({'case':name,'category':'negative pack','status':'PASS' if good else 'FAIL','exit':v['exit'],'stderr':v['stderr'],'wall_s':v['wall_s'],'no_output':not dest.exists(),'unchanged':before==snapshot(d)})
    def rename(m,n):old=m['resources'][0]['name'];m['resources'][0]['name']=n;m['model']['lods'][0]['resource']=n
    for label,n in [('traversal','../sentinel.bin'),('encoded-traversal','%2e%2e/sentinel.bin'),('backslash-traversal','..\\sentinel.bin'),('posix-root','/sentinel.glb'),('windows-drive','c:/sentinel.glb'),('unc-root','//server/asset.glb'),('reserved-win','con.glb'),('case','Models/bench-high.glb'),('unicode-name','модель.glb'),('nul-name','bad\0.glb'),('trailing-dot','models/bench-high.glb.')]:negative('resource-'+label,manifest=lambda m,n=n:rename(m,n))
    negative('duplicate-resource',manifest=lambda m:m['resources'].append(copy.deepcopy(m['resources'][0])))
    negative('wrong-role',manifest=lambda m:m['resources'][0].update(role='texture'))
    negative('unknown-schema',manifest=lambda m:m.update(schema=99))
    negative('invalid-id',manifest=lambda m:m.update(asset_id='../outside'))
    negative('bad-date',manifest=lambda m:m.update(price={'amount':1.0,'currency':'RUB','as_of':'2027-02-30','unit':'piece','source':None}))
    negative('bad-price',manifest=lambda m:m.update(price={'amount':-1.0,'currency':'RUB','as_of':'2027-01-02','unit':'piece','source':None}))
    negative('bad-source-url',manifest=lambda m:m.update(source_url='file:///outside'))
    negative('wrong-dimension',manifest=lambda m:m['model']['dimensions_m'].__setitem__(0,10.0))
    negative('wrong-pivot',manifest=lambda m:m['model']['pivot_m'].__setitem__(1,20.0))
    negative('bad-lod-threshold',manifest=lambda m:m['model']['lods'][1].update(min_screen_fraction=.2))
    negative('missing-resource',mutate=lambda d,m:(d/m['resources'][0]['name']).unlink())
    def symlink_res(d,m):f=d/m['resources'][0]['name'];f.unlink();f.symlink_to(sentinel)
    if hasattr(os,'symlink'):
        try:negative('symlink-resource',mutate=symlink_res)
        except OSError as e:record({'case':'symlink-resource','category':'negative pack','status':'SKIP','reason':str(e)})
    def sparse(d,m):f=d/m['resources'][0]['name'];withheld=32*1024*1024+1;f.unlink();f.touch();os.truncate(f,withheld)
    # Do not hash/read giant sparse input; special bounded refusal path.
    d=sandbox/'oversize-resource';shutil.copytree(source/'bench-v1',d);m=json.loads((d/'manifest.json').read_text());sparse(d,m);v=run_cli(exe,['pack',d/'manifest.json',d,d/'should-not-exist.lta']);record({'case':'oversize-resource','category':'negative pack','status':'PASS' if v['exit']>0 and not (d/'should-not-exist.lta').exists() else 'FAIL','exit':v['exit'],'stderr':v['stderr'],'size':(d/m['resources'][0]['name']).stat().st_size});(d/m['resources'][0]['name']).unlink()
    def glb_change(d,m,fn):
        f=d/m['resources'][0]['name'];b=f.read_bytes();n=struct.unpack_from('<I',b,12)[0];j=json.loads(b[20:20+n]);at=20+n;size=struct.unpack_from('<I',b,at)[0];binary=bytearray(b[at+8:at+8+size]);fn(j,binary);f.write_bytes(encode_glb(j,bytes(binary)))
    def first_pos(j,b):return j['accessors'][j['meshes'][0]['primitives'][0]['attributes']['POSITION']]
    def bad_index(j,b):a=j['accessors'][j['meshes'][0]['primitives'][0]['indices']];v=j['bufferViews'][a['bufferView']];struct.pack_into('<H',b,v.get('byteOffset',0)+a.get('byteOffset',0),65535)
    def nan_position(j,b):a=first_pos(j,b);v=j['bufferViews'][a['bufferView']];struct.pack_into('<I',b,v.get('byteOffset',0)+a.get('byteOffset',0),0x7fc00000)
    changes=[('glb-index-oob',bad_index),('glb-nan-pos',nan_position),('glb-missing-normal',lambda j,b:j['meshes'][0]['primitives'][0]['attributes'].pop('NORMAL')),('glb-missing-tangent',lambda j,b:j['meshes'][0]['primitives'][0]['attributes'].pop('TANGENT')),('glb-no-uv0',lambda j,b:j['meshes'][0]['primitives'][0]['attributes'].pop('TEXCOORD_0')),('glb-oversize-accessor',lambda j,b:first_pos(j,b).update(count=2**31)),('glb-view-oob',lambda j,b:j['bufferViews'][0].update(byteOffset=2**31)),('glb-cycle',lambda j,b:j['nodes'][0].update(children=[0])),('glb-required-extension',lambda j,b:j.update(extensionsUsed=['QA_unknown'],extensionsRequired=['QA_unknown'])),('glb-external-buffer',lambda j,b:j['buffers'][0].update(uri='../sentinel.bin')),('glb-external-image',lambda j,b:(j['images'][0].pop('bufferView'),j['images'][0].update(uri='../sentinel.bin'))),('glb-nontriangles',lambda j,b:j['meshes'][0]['primitives'][0].update(mode=1)),('glb-invalid-scale',lambda j,b:j['nodes'][0].update(scale=[1,0,1])),('glb-deep-node',lambda j,b:(j['nodes'][0].update(children=[1]),j['nodes'].extend([{'children':[i+1]} for i in range(1,35)]+[{}])))]
    for name,f in changes:negative(name,mutate=lambda d,m,f=f:glb_change(d,m,f))
    negative('glb-truncated',mutate=lambda d,m:(d/m['resources'][0]['name']).write_bytes(b'glTF\x02'))
    def bad_ies(d,m,what):
        f=d/m['photometry']['resource'];b=f.read_bytes();f.write_bytes(what(b))
    for n,f in [('ies-tilt-external',lambda b:b.replace(b'TILT=NONE',b'TILT=../sentinel.bin')),('ies-type-b',lambda b:b.replace(b'1 1000 2 5 5 1 2',b'1 1000 2 5 5 2 2')),('ies-huge-count',lambda b:b.replace(b'1 1000 2 5 5 1 2',b'1 1000 2 999999 5 1 2')),('ies-nan',lambda b:b.replace(b'100 80 20',b'NaN 80 20')),('ies-nonmonotonic',lambda b:b.replace(b'0 30 60 90 180',b'0 60 30 90 180')),('ies-mismatched-seam',lambda b:b[:-len(b'100 80 20 0 0\n')]+b'100 81 20 0 0\n'),('ies-truncated',lambda b:b[:-4]),('ies-extra-data',lambda b:b+b'1\n')]:negative(n,base='qa-lamp',mutate=lambda d,m,f=f:bad_ies(d,m,f))
    def image_modify(d,m,fn):f=d/m['material']['base_color_texture'];f.write_bytes(fn(f.read_bytes()))
    def huge_png(b):
        # Small valid IHDR declaring 4097x8 then tiny IDAT deliberately
        # incorrect: parser must bound header before decoding/allocating.
        import zlib
        body=bytearray(b);body[16:20]=struct.pack('>I',4097);body[29:33]=struct.pack('>I',zlib.crc32(body[12:29])&0xffffffff);return body
    for n,f in [('png-oversize-header',huge_png),('png-truncated',lambda b:b[:20]),('png-mime-mismatch',lambda b:b'\xff\xd8\xff\xd9'),('png-trailing-data',lambda b:b+b'JUNK')]:negative(n,base='qa-material',mutate=lambda d,m,f=f:image_modify(d,m,f))
    # Package-file tamper positives use actual CLI's prior output. Independent
    # frame mutation (no arbitrary source package synthesis for positives).
    b=(positive/'bench-v1.lta').read_bytes();
    def valneg(name,data):
        f=out/(name+'.lta');f.write_bytes(data);v=run_cli(exe,['validate',f]);record({'case':name,'category':'negative validate','status':'PASS' if v['exit']>0 and f.read_bytes()==data else 'FAIL','exit':v['exit'],'stderr':v['stderr'],'wall_s':v['wall_s']})
    valneg('lta-wrong-magic',b'ZIP1'+b[4:]);valneg('lta-truncated-header',b[:6]);valneg('lta-manifest-length-overflow',b[:4]+struct.pack('<I',0xffffffff)+b[8:]);valneg('lta-truncated-payload',b[:-1]);valneg('lta-trailing-byte',b+b'X');valneg('lta-tampered-payload',b[:-1]+bytes([b[-1]^1]));n=struct.unpack_from('<I',b,4)[0];j=b[8:8+n];valneg('lta-noncanonical-json',b[:4]+struct.pack('<I',n+1)+j+b' '+b[8+n:]);valneg('lta-duplicate-key',b[:4]+struct.pack('<I',n+11)+b'{"schema":1,'+j[1:]+b[8+n:]);
    # Exact source and sentinel intact; negatives cannot publish output.
    assert sha(sentinel.read_bytes())==sentinel_sha;summary={'actual_cli_sha256':sha(exe.read_bytes()),'tests':tests,'counts':{s:sum(t['status']==s for t in tests) for s in sorted({t['status'] for t in tests})},'note':'Actual lta CLI, negative outcomes must fail cleanly (positive exit, no destination/source mutation); only own isolated sentinel used. Timing includes concurrent compile, not hardware/UI claim.'};(out/'report.json').write_text(json.dumps(summary,ensure_ascii=False,indent=2)+'\n');return summary

if __name__=='__main__':
    import argparse
    p=argparse.ArgumentParser();p.add_argument('exe',type=Path);p.add_argument('source',type=Path);p.add_argument('positive',type=Path);p.add_argument('out',type=Path);a=p.parse_args();d=check(a.exe,a.source,a.positive,a.out);print(d['counts']);sys.exit(bool(d['counts'].get('FAIL')))
