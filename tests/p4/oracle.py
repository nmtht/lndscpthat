"""Independent P4 QA oracle: read real GLB/GLTF/LTA/LTP bytes, no project code.
This is an audit of bounded trusted test files, not a substitute security parser.
Production validators receive negative cases separately. numpy/Pillow external QA deps.
"""
from pathlib import Path
import hashlib, io, json, struct, math
import numpy as np
from PIL import Image

sha=lambda x: hashlib.sha256(x).hexdigest()

def document(path):
    path=Path(path); raw=path.read_bytes()
    if raw[:4]==b'glTF':
        magic,version,total=struct.unpack_from('<4sII',raw); assert version==2 and total==len(raw)
        n,tag=struct.unpack_from('<I4s',raw,12); assert tag==b'JSON'
        d=json.loads(raw[20:20+n]); at=20+n; m,t=struct.unpack_from('<I4s',raw,at); assert t==b'BIN\0' and at+8+m==len(raw)
        bs=[raw[at+8:at+8+m]]
    else:
        d=json.loads(raw); bs=[(path.parent/b['uri']).read_bytes() for b in d['buffers']]
    for b,r in zip(bs,d['buffers']): assert r['byteLength']<=len(b)
    return d,bs,raw,path.parent

def accessor(d,bs,i):
    a=d['accessors'][i]; assert 'sparse' not in a; v=d['bufferViews'][a['bufferView']]; c={'SCALAR':1,'VEC2':2,'VEC3':3,'VEC4':4}[a['type']]
    dt=np.dtype({5120:'i1',5121:'u1',5122:'<i2',5123:'<u2',5125:'<u4',5126:'<f4'}[a['componentType']]); n=a['count']; off=v.get('byteOffset',0)+a.get('byteOffset',0); stride=v.get('byteStride',c*dt.itemsize); assert off+(n-1)*stride+c*dt.itemsize<=v.get('byteOffset',0)+v['byteLength']
    arr=np.ndarray((n,c),dtype=dt,buffer=bs[v['buffer']],offset=off,strides=(stride,dt.itemsize)).copy()
    return arr

def mat(node):
    if 'matrix' in node: return np.array(node['matrix']).reshape((4,4),order='F')
    x,y,z,w=node.get('rotation',[0.,0.,0.,1.]); assert abs(x*x+y*y+z*z+w*w-1)<1e-4
    R=np.array([[1-2*y*y-2*z*z,2*x*y-2*z*w,2*x*z+2*y*w],[2*x*y+2*z*w,1-2*x*x-2*z*z,2*y*z-2*x*w],[2*x*z-2*y*w,2*y*z+2*x*w,1-2*x*x-2*y*y]])
    M=np.eye(4); M[:3,:3]=R@np.diag(node.get('scale',[1.,1.,1.])); M[:3,3]=node.get('translation',[0.,0.,0.]); return M

def image_summary(raw):
    with Image.open(io.BytesIO(raw)) as im:
        rgba=np.array(im.convert('RGBA')); h,w=rgba.shape[:2]; ix=[(0,0),(w//2,h//2),(w-1,h-1)]
        return {'sha256':sha(raw),'format':im.format,'dimensions':[w,h],'mode':im.mode,'selected_rgba':{f'{x},{y}':rgba[y,x].tolist() for x,y in ix},'rgba_sha256':sha(rgba.tobytes())}

def geometry(path,include_arrays=False):
    d,bs,raw,parent=document(path); all_pos=[]; primitives=[]
    def visit(i,M,stack):
        assert i not in stack; node=d['nodes'][i]; M=M@mat(node)
        if 'mesh' in node:
            for p in d['meshes'][node['mesh']]['primitives']:
                assert p.get('mode',4)==4; a=p['attributes']; pos=accessor(d,bs,a['POSITION']).astype(np.float64); wpos=(M@np.c_[pos,np.ones(len(pos))].T).T[:,:3]; idx=accessor(d,bs,p['indices']).ravel().astype(np.int64); assert idx.min()>=0 and idx.max()<len(pos) and len(idx)%3==0 and np.isfinite(wpos).all();
                if np.linalg.det(M[:3,:3])<0: idx=idx.reshape(-1,3)[:,[0,2,1]].ravel()
                normals=accessor(d,bs,a['NORMAL']).astype(np.float64); normals=(np.linalg.inv(M[:3,:3]).T@normals.T).T; normals/=np.linalg.norm(normals,axis=1)[:,None]; uv=accessor(d,bs,a['TEXCOORD_0']).astype(np.float64) if 'TEXCOORD_0' in a else None
                # Independent physical primitive surface area, index/winding comparison and selected samples.
                tri=wpos[idx].reshape(-1,3,3); area=np.linalg.norm(np.cross(tri[:,1]-tri[:,0],tri[:,2]-tri[:,0]),axis=1)*0.5; all_pos.append(wpos)
                samples=sorted({0,len(pos)//2,len(pos)-1}); ps={'vertices':len(pos),'triangles':len(idx)//3,'material':p.get('material'),'min':wpos.min(axis=0).tolist(),'max':wpos.max(axis=0).tolist(),'surface_area':float(area.sum()),'degenerate_triangles':int((area<1e-12).sum()),'index_u32_sha256':sha(idx.astype('<u4').tobytes()),'positions_f32_sha256':sha(wpos.astype('<f4').tobytes()),'samples':[{'i':j,'pos':wpos[j].tolist(),'normal':normals[j].tolist(),'uv':None if uv is None else uv[j].tolist()} for j in samples]}
                if uv is not None: ps['uv_bounds']=[uv.min(axis=0).tolist(),uv.max(axis=0).tolist()]
                if 'TANGENT' in a: ps['tangent_count']=len(accessor(d,bs,a['TANGENT']))
                if include_arrays:
                    ps.update(positions=wpos,normals=normals,uv=uv,indices=idx)
                    if 'TANGENT' in a:
                        q=accessor(d,bs,a['TANGENT']).astype(np.float64); tangent=(M[:3,:3]@q[:,:3].T).T; tangent-=normals*(tangent*normals).sum(axis=1)[:,None]; tangent/=np.linalg.norm(tangent,axis=1)[:,None]; h=q[:,3]*(-1 if np.linalg.det(M[:3,:3])<0 else 1);ps['tangents']=np.c_[tangent,h]
                    else:ps['tangents']=None
                primitives.append(ps)
        for ch in node.get('children',[]):visit(ch,M,stack+[i])
    for i in d['scenes'][d.get('scene',0)]['nodes']:visit(i,np.eye(4),[])
    a=np.vstack(all_pos); mn=a.min(axis=0);mx=a.max(axis=0); images=[]
    for i in d.get('images',[]):
        if 'uri' in i: b=(parent/i['uri']).read_bytes()
        else: v=d['bufferViews'][i['bufferView']];offset=v.get('byteOffset',0);b=bs[v['buffer']][offset:offset+v['byteLength']]
        images.append(image_summary(b))
    # Actual bindings by original GLTF texture source, explicitly semantic color space.
    def bind(t,srgb):
        if t is None:return None
        return {'image':images[d['textures'][t['index']]['source']]['sha256'],'srgb':srgb,'uv':t.get('texCoord',0)}
    mats=[]
    for m in d.get('materials',[]):
        p=m.get('pbrMetallicRoughness',{});mats.append({'base_color':p.get('baseColorFactor',[1,1,1,1]),'metallic':p.get('metallicFactor',1),'roughness':p.get('roughnessFactor',1),'emissive':m.get('emissiveFactor',[0,0,0]),'alpha_mode':m.get('alphaMode','OPAQUE').lower(),'double_sided':m.get('doubleSided',False),'base_color_texture':bind(p.get('baseColorTexture'),True),'metallic_roughness_texture':bind(p.get('metallicRoughnessTexture'),False),'normal_texture':bind(m.get('normalTexture'),False),'occlusion_texture':bind(m.get('occlusionTexture'),False),'emissive_texture':bind(m.get('emissiveTexture'),True)})
    return {'source_file':str(path),'sha256':sha(raw),'bytes':len(raw),'min':mn.tolist(),'max':mx.tolist(),'dimensions_m':(mx-mn)[[0,2,1]].tolist(),'pivot_m':[(mn[0]+mx[0])/2,mn[1],(mn[2]+mx[2])/2],'triangles':sum(p['triangles'] for p in primitives),'vertices':sum(p['vertices'] for p in primitives),'primitives':primitives,'images':images,'materials':mats,'extensions_used':d.get('extensionsUsed',[]),'extensions_required':d.get('extensionsRequired',[])}

def lta_bytes(b):
    assert b[:4]==b'LTA1'; n=struct.unpack_from('<I',b,4)[0];assert 0<n<=256*1024
    m=json.loads(b[8:8+n]); offset=8+n; sizes={}; payloads={}
    for r in m['resources']:
        h=r['sha256']; size=r['bytes']; assert h not in sizes or sizes[h]==size; sizes[h]=size
    for h,size in sorted(sizes.items()):
        payload=b[offset:offset+size];assert len(payload)==size and sha(payload)==h;payloads[h]=payload;offset+=size
    assert offset==len(b); return m,{r['name']:payloads[r['sha256']] for r in m['resources']}

def ltp_bytes(b):
    assert b[:4]==b'LTP1';n=struct.unpack_from('<Q',b,4)[0];h=b[12:76].decode('ascii');j=b[76:76+n];assert sha(j)==h;at=76+n;count=struct.unpack_from('<I',b,at)[0];at+=4;pkgs={}
    for _ in range(count):
        h=b[at:at+64].decode('ascii');n=struct.unpack_from('<Q',b,at+64)[0];p=b[at+72:at+72+n];assert h not in pkgs and sha(p)==h and len(p)==n;lta_bytes(p);pkgs[h]=p;at+=72+n
    assert at==len(b) and list(pkgs)==sorted(pkgs);return j,pkgs

def photometry(raw):
    lines=raw.decode('ascii').splitlines();i=lines.index('TILT=NONE'); tokens=[float(x) for l in lines[i+1:] for x in l.replace(',',' ').split()]; a=tokens[:13];nv,nh=int(a[3]),int(a[4]);v=tokens[13:13+nv];h=tokens[13+nv:13+nv+nh];c=np.array(tokens[13+nv+nh:]).reshape(nh,nv); assert len(v)==nv and len(h)==nh and np.all(np.diff(v)>0) and (nh==1 or np.all(np.diff(h)>0)) and np.isfinite(c).all() and c.min()>=0
    return {'header':lines[0],'vertical_angles':v,'horizontal_angles':h,'candela_multiplier':a[2],'photometric_type':int(a[5]),'units':int(a[6]),'dimensions':a[7:10],'candela_raw':c.tolist(),'candela_scaled':(c*a[2]).tolist(),'raw_sha256':sha(raw),'lamp_count':int(a[0]),'lumens_per_lamp':a[1],'input_watts':a[12]}

if __name__=='__main__':
    import argparse
    p=argparse.ArgumentParser();p.add_argument('paths',nargs='+',type=Path);args=p.parse_args();print(json.dumps([geometry(a) for a in args.paths],ensure_ascii=False,indent=2))
