"""Deterministic own CC0 analytic QA fixtures and optional real licensed input manifests.
Never validates or packages via production; actual lta CLI/GUI does that separately.
Own synthetic assets carry no real-world SKU/price or measured photometry.
"""
from pathlib import Path
import argparse, json, math, struct, zlib, shutil, hashlib
from oracle import geometry,sha,image_summary,photometry

CC0='https://creativecommons.org/publicdomain/zero/1.0/'

def png(w,h,pixels):
    def chunk(k,b):return struct.pack('>I',len(b))+k+b+struct.pack('>I',zlib.crc32(k+b)&0xffffffff)
    raw=b''.join(b'\0'+bytes(pixels[y*w*3:(y+1)*w*3]) for y in range(h));return b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',w,h,8,2,0,0,0))+chunk(b'IDAT',zlib.compress(raw,9))+chunk(b'IEND',b'')

def color_png(variant):
    c=[(204,78,40),(30,110,188),(244,199,62),(42,145,70)] if variant==1 else [(40,180,170),(210,80,145),(240,235,170),(65,70,145)]
    return png(8,8,[v for y in range(8) for x in range(8) for v in c[(x>=4)+2*(y>=4)]])

def packed_png():return png(8,8,[v for y in range(8) for x in range(8) for v in (255,64+x*20,0)])
def normal_png():return png(8,8,[v for y in range(8) for x in range(8) for v in (128+(x%2)*8,128-(y%2)*8,254)])

def cross(a,b):return (a[1]*b[2]-a[2]*b[1],a[2]*b[0]-a[0]*b[2],a[0]*b[1]-a[1]*b[0])

def box_mesh(bounds,positions,normals,tangents,uv,indices):
    mn,mx=bounds;center=[(a+b)/2 for a,b in zip(mn,mx)];half=[(b-a)/2 for a,b in zip(mn,mx)]
    for axis in range(3):
        for s in (-1,1):
            n=tuple(s if j==axis else 0 for j in range(3));t=tuple(1 if j==(axis+1)%3 else 0 for j in range(3)); bt=cross(n,t);o=[center[j]+half[j]*n[j] for j in range(3)];i=len(positions)
            for u,v in ((0,0),(1,0),(1,1),(0,1)):
                positions.append([o[j]+(2*u-1)*half[(axis+1)%3]*t[j]+(2*v-1)*half[(axis+2)%3]*bt[j] for j in range(3)]);normals.append(n);tangents.append((*t,1));uv.append((u,v))
            indices.extend([i,i+1,i+2,i,i+2,i+3])

def glb(boxes,variant,*,node=None,with_textures=True):
    positions=[];normals=[];tangents=[];uv=[];indices=[]
    for b in boxes:box_mesh(b,positions,normals,tangents,uv,indices)
    bin=bytearray();views=[];access=[]
    def put(data,target=None):
        while len(bin)%4:bin.append(0)
        v={'buffer':0,'byteOffset':len(bin),'byteLength':len(data)}
        if target is not None:v['target']=target
        views.append(v);bin.extend(data);return len(views)-1
    def acc(a,fmt,typ,ctype,target):
        data=b''.join(struct.pack('<'+fmt,*x) for x in a);v=put(data,target);q={'bufferView':v,'componentType':ctype,'count':len(a),'type':typ}
        if typ=='VEC3' and fmt=='fff':q['min']=[min(v[j] for v in a) for j in range(3)];q['max']=[max(v[j] for v in a) for j in range(3)]
        access.append(q);return len(access)-1
    attrs={'POSITION':acc(positions,'fff','VEC3',5126,34962),'NORMAL':acc(normals,'fff','VEC3',5126,34962),'TANGENT':acc(tangents,'ffff','VEC4',5126,34962),'TEXCOORD_0':acc(uv,'ff','VEC2',5126,34962)}
    idx=acc([(i,) for i in indices],'H','SCALAR',5123,34963); material={'name':'QA material','pbrMetallicRoughness':{'baseColorFactor':[1,1,1,1],'metallicFactor':0,'roughnessFactor':1}}
    d={'asset':{'version':'2.0','generator':'P4 independent synthetic QA only'},'scene':0,'scenes':[{'nodes':[0]}],'nodes':[{'mesh':0,'name':'analytic fixture',**(node or {})}],'meshes':[{'primitives':[{'attributes':attrs,'indices':idx,'material':0}]}],'materials':[material]}
    if with_textures:
        img=[color_png(variant),packed_png(),normal_png()];d['images']=[{'bufferView':put(b),'mimeType':'image/png'} for b in img];d['textures']=[{'source':i} for i in range(len(img))];material['pbrMetallicRoughness']['baseColorTexture']={'index':0};material['pbrMetallicRoughness']['metallicRoughnessTexture']={'index':1};material['normalTexture']={'index':2}
    d.update({'accessors':access,'bufferViews':views,'buffers':[{'byteLength':len(bin)}]});return encode_glb(d,bytes(bin))

def encode_glb(d,b):
    j=json.dumps(d,ensure_ascii=False,separators=(',',':'),allow_nan=False).encode();j+=b' '*(-len(j)%4);b+=b'\0'*(-len(b)%4);return struct.pack('<4sII',b'glTF',2,12+8+len(j)+8+len(b))+struct.pack('<I4s',len(j),b'JSON')+j+struct.pack('<I4s',len(b),b'BIN\x00')+b

def bench(w,d,h,lod):
    x=w/2;z=d/2;foot=0.10;seat_y=.42
    B=[((-x,seat_y,-z),(x,seat_y+.08,z)),((-x+.03,0,-z+.03),(-x+.03+foot,seat_y,z-.03)),((x-foot-.03,0,-z+.03),(x-.03,seat_y,z-.03)),((-x,h-.16,-z),(x,h,-z+.08))]
    if lod==0:
        B.extend([((-x+.03,.03,-z+.04),(-x+foot+.03,seat_y,z-.04)),((x-foot-.03,.03,-z+.04),(x-.03,seat_y,z-.04)),((-x+.04,seat_y+.08,-z+.04),(-x+.12,h-.16,-z+.12)),((x-.12,seat_y+.08,-z+.04),(x-.04,h-.16,-z+.12)),((-x+.02,.64,-z+.04),(-x+.18,.70,z-.06))])
    else:B.extend([((-x+.05,seat_y+.08,-z),(-x+.12,h-.16,-z+.08)),((x-.12,seat_y+.08,-z),(x-.05,h-.16,-z+.08))])
    return B

def lamp():return [((-.23,0,-.19),(.23,.10,.19)),((-.045,.10,-.045),(.045,2.6,.045)),((-.11,2.5,-.10),(.40,2.64,.10)),((.25,2.40,-.17),(.45,2.60,.17)),((.22,2.61,-.19),(.48,2.72,.19))]

def ies(feet=False):
    dims='0.4 0.6 0.2' if feet else '0.12 0.18 0.05'; return (f'IESNA:LM-63-2002\n[TEST] P4 OWN ANALYTIC; NOT MEASURED\n[MANUFAC] None (synthetic fixture)\nTILT=NONE\n1 1000 2 5 5 1 {1 if feet else 2} {dims}\n1 1 12\n0 30 60 90 180\n0 90 180 270 360\n100 80 20 0 0\n100 45 15 0 0\n100 15 10 0 0\n100 60 18 0 0\n100 80 20 0 0\n').encode('ascii')

def material():return {'base_color':[1.,1.,1.,1.],'metallic':0.,'roughness':1.,'emissive':[0.,0.,0.],'alpha_mode':'opaque','alpha_cutoff':.5,'double_sided':False,'base_color_texture':None,'metallic_roughness_texture':None,'normal_texture':None,'occlusion_texture':None,'emissive_texture':None}
def lic(author='Independent synthetic QA',attrib='Own mathematical fixture, CC0-1.0; no real manufacturer or product.',redistrib=True):return {'name':'CC0-1.0','author':author,'url':CC0,'attribution':attrib,'redistribution_permitted':redistrib}

def create(root,key,kind,name,resources,*,id=None,version=1,source=None,license=None,model_names=None,material_spec=None,photometry_name=None,description='Synthetic QA asset; not a real product.',unknown_license=False,supplier=None,supplier_url=None,price=None):
    p=root/key;p.mkdir(); refs=[]
    for n,(r,b) in sorted(resources.items()):
        t=p/n;t.parent.mkdir(parents=True,exist_ok=True);t.write_bytes(b);refs.append({'name':n,'role':r,'sha256':sha(b),'bytes':len(b)})
    model=None; expected={}
    if model_names:
        models=[geometry(p/n) for n in model_names];a=models[0];model={'dimensions_m':a['dimensions_m'],'pivot_m':a['pivot_m'],'lods':[{'resource':n,'min_screen_fraction':.15 if i==0 and len(model_names)>1 else 0.} for i,n in enumerate(model_names)],'material_overrides':{}};expected['models']=models
    if photometry_name:expected['photometry']=photometry((p/photometry_name).read_bytes())
    if material_spec:expected['texture_sources']={n:image_summary(b) for n,(r,b) in resources.items() if r=='texture'}
    m={'schema':1,'asset_id':id or key,'variant_id':'default','version':{'major':version,'minor':0,'patch':0},'kind':kind,'name':name,'description':description,'manufacturer':None,'sku':None,'supplier':supplier,'supplier_url':supplier_url,'source_url':source,'license':None if unknown_license else (license if license is not None else lic()),'price':price,'model':model,'material':material_spec,'photometry':{'resource':photometry_name} if photometry_name else None,'plant':None,'resources':refs};(p/'manifest.json').write_text(json.dumps(m,ensure_ascii=False,indent=2)+'\n');(p/'expected.json').write_text(json.dumps(expected,ensure_ascii=False,indent=2)+'\n');return m

def main(out,external):
    out.mkdir(); man=[]
    for ver,(w,d,h) in enumerate([(1.8,.5,.9),(2.1,.65,1.0)],1):
        # Authored source transform is deliberate. Independent GLB oracle checks
        # actual transformed dimensions and base pivot, not native importer.
        res={'models/bench-high.glb':('model',glb(bench(w,d,h,0),ver,node={'translation':[3.,.14,-2.]})),'models/bench-low.glb':('model',glb(bench(w,d,h,1),ver,node={'translation':[3.,.14,-2.]}))}
        man.append(create(out,f'bench-v{ver}','maf','Тестовая асимметричная скамейка',res,id='qa-bench',version=ver,model_names=list(res)))
    def bench_resources(ver,w,d,h):return {'models/bench-high.glb':('model',glb(bench(w,d,h,0),ver,node={'translation':[3.,.14,-2.]})),'models/bench-low.glb':('model',glb(bench(w,d,h,1),ver,node={'translation':[3.,.14,-2.]}))}
    res=bench_resources(2,2.1,.65,1.0)
    man.append(create(out,'bench-v3-priced','maf','Тестовая скамейка — паспорт QA',res,id='qa-bench',version=3,model_names=list(res),supplier='Синтетический поставщик QA, не реальный',supplier_url='https://example.invalid/qa-supplier',price={'amount':1234.5,'currency':'RUB','as_of':'2027-01-02','unit':'шт','source':'https://example.invalid/qa-price'},description='Synthetic metadata fixture, declared test price only, not any commercial product.'))
    res=bench_resources(1,1.8,.5,.9)
    man.append(create(out,'bench-v1-collision','maf','Коллизия версии (только тест)',res,id='qa-bench',version=1,model_names=list(res),description='Intentionally same exact logical version but different manifest for collision refusal.'))
    man.append(create(out,'qa-unknown-license','maf','Тестовый ассет: право переноса не указано',res,id='qa-unknown-license',model_names=list(res),unknown_license=True,description='Own test bytes, intentionally unspecified permission metadata for complete bundle refusal.'))
    res={'models/lamp.glb':('model',glb(lamp(),1)),'light/asym.ies':('photometry',ies())};man.append(create(out,'qa-lamp','lamp','Тестовый светильник (синтетический профиль)',res,model_names=['models/lamp.glb'],photometry_name='light/asym.ies'))
    res={'models/lamp.glb':('model',glb(lamp(),1)),'light/asym-feet.ies':('photometry',ies(True))};man.append(create(out,'qa-lamp-feet','lamp','Светильник с IES в футах',res,model_names=['models/lamp.glb'],photometry_name='light/asym-feet.ies'))
    res={'maps/color.png':('texture',color_png(1)),'maps/mr.png':('texture',packed_png()),'maps/normal.png':('texture',normal_png())};m=material();m.update(base_color_texture='maps/color.png',metallic_roughness_texture='maps/mr.png',normal_texture='maps/normal.png');man.append(create(out,'qa-material','material','Тестовое покрытие',res,material_spec=m))
    # Valid metadata-only item, missing model explicitly, no arbitrary URI load.
    man.append(create(out,'qa-metadata','maf','Только паспорт, модели нет',{},description='No model payload deliberately; optional capabilities must show missing.'))
    # Missing IES explicitly valid lamp model capability.
    man.append(create(out,'qa-lamp-no-ies','lamp','Светильник без фотометрии',{'models/lamp.glb':('model',glb(lamp(),1))},model_names=['models/lamp.glb'],description='Own analytic model, IES deliberately absent.'))
    if external:
        p=external/'khronos-lantern';res={'models/lantern.glb':('model',(p/'Lantern.glb').read_bytes()),'light/illustrative-asym.ies':('photometry',ies())};man.append(create(out,'real-lantern','lamp','Khronos Lantern (исходный масштаб)',res,model_names=['models/lantern.glb'],photometry_name='light/illustrative-asym.ies',source='https://github.com/KhronosGroup/glTF-Sample-Assets/tree/6927e3f720516e33929f0361d564a2c075f4b3d2/Models/Lantern',license=lic('Microsoft (2017), sbtron; Khronos sample','Lantern original GLB CC0, exact pinned upstream. IES own illustrative mathematical fixture, not Lantern measurement.'),description='Actual raw glTF metres; large original model ~25.66m high, not a real-sized product. Own illustrative profile only.'))
        p=external/'polyhaven-picnic';res={'models/picnic-table.glb':('model',(p/'picnic-table-normalized.glb').read_bytes())};man.append(create(out,'real-picnic','maf','Wooden Picnic Table — Poly Haven',res,model_names=list(res),source='https://polyhaven.com/a/wooden_picnic_table',license=lic('Ulan Cabanilla / Poly Haven','CC0 source glTF explicitly normalized with Blender 4.3.2 tangents, source dimensions and six original image bytes preserved.'),description='Actual licensed source model, no manufacturer SKU or price. Explicit external glTF→GLB QA conversion.'))
        p=external/'ambientcg-paving149';res={'maps/paving-color.jpg':('texture',(p/'PavingStones149_1K-JPG_Color.jpg').read_bytes()),'maps/paving-normal.jpg':('texture',(p/'PavingStones149_1K-JPG_NormalGL.jpg').read_bytes()),'maps/paving-mr.png':('texture',(p/'paving149-derived-mr.png').read_bytes())};m=material();m.update(base_color_texture='maps/paving-color.jpg',normal_texture='maps/paving-normal.jpg',metallic_roughness_texture='maps/paving-mr.png');man.append(create(out,'real-paving','material','Paving Stones 149 — ambientCG',res,material_spec=m,source='https://ambientcg.com/view?id=PavingStones149',license=lic('ambientCG','CC0 actual 1K JPG Color/NormalGL, packed MR derived G from source Roughness, R255 B0; no metallic variation.'),description='Actual PBR map preview, visual normalized UV only; physical repeat metres out of P4 scope.'))
    print(json.dumps([{'asset_id':m['asset_id'],'version':m['version'],'kind':m['kind'],'model':m['model'] is not None,'material':m['material'] is not None,'photometry':m['photometry'] is not None} for m in man],ensure_ascii=False,indent=2))

if __name__=='__main__':
    p=argparse.ArgumentParser();p.add_argument('out',type=Path);p.add_argument('--external',type=Path);a=p.parse_args();main(a.out,a.external)
