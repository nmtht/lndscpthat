"""Verify actual default-Studio site pipeline, not the legacy integrated scene."""
import base64,csv,hashlib,json,math,sys
from pathlib import Path
root=Path(sys.argv[1]);stem=root/'site-demo';doc=json.loads(stem.with_suffix('.json').read_text())
assert doc['schema_version']==9
records=dict(doc['records']);reference_note=doc['vision']['source_notes']['1'];assert records[reference_note]['kind']=='note' and any(r['kind']=='sheet' and r['note']==reference_note for r in records.values());source=records[1]['layer'];dwg=source['native_dwg'];original=base64.b64decode(dwg['original_base64'])
assert original[:6]==b'AC1032'
assert original==stem.with_suffix('.source.dwg').read_bytes()==stem.with_suffix('.export.dwg').read_bytes()
site=doc['site'];survey=site['survey'];assert survey['source']==1 and survey['original']==site['terrain']
assert len(survey['sample_sources'])==len(survey['original']['samples'])==7
assert len(survey['breakline_sources'])==1 and survey['boundary_source']['handle']>0
boundary=doc['entities'][str(site['boundary'])]['shape']['vertices']
def area(vertices):
    o=vertices[0]
    points=[(q['x']-o['x'],q['y']-o['y']) for q in vertices]
    return abs(sum(a[0]*b[1]-a[1]*b[0] for a,b in zip(points,points[1:]+points[:1]))/2)
assert abs(area(boundary)-900)<1e-5
assert len(site['paths'])==1 and site['paths'][0]['width']==3
axis=doc['entities'][str(site['paths'][0]['entity'])]['shape']['vertices']
assert abs(math.hypot(axis[1]['x']-axis[0]['x'],axis[1]['y']-axis[0]['y'])*3-90)<0.001
plants={i:r['plant'] for i,r in records.items() if r['kind']=='plant'}
assert {'grove/birch/procedural','grove/spruce/procedural','grove/shrub/procedural','grove/fern/scanned'} <= {p['model_key'] for p in plants.values()}
assert all(records[p['source_concept']]['kind']=='symbol' for p in plants.values())
generated=[r['symbol']['generation'] for r in records.values() if r['kind']=='symbol' and r['symbol'].get('generation')]
assert generated and len({(p['mask'],p['seed'],p['cell']['cell_x'],p['cell']['cell_y']) for p in generated})==len(generated)
assert all(records[p['mask']]['kind']=='surface' for p in generated)
rows=list(csv.DictReader(stem.with_suffix('.schedule.csv').open()))
assert {int(r['id']) for r in rows if r['объект']=='Растение'}==set(plants)
assert abs(sum(float(r['количество']) for r in rows if r['объект']=='Дорожка эскизная')-90)<0.001
paving=[r for r in rows if r['объект']=='Слой покрытия']
assert len(paving)==3 and all(abs(float(r['количество'])-16)<0.001 for r in paving)
assert abs(sum(float(r['объём_м3']) for r in paving)-3.84)<0.001
captures=[stem.with_suffix('.'+x+'.png') for x in ['source','concept','detail','detail3d','detail-return']]
assert all(p.stat().st_size>10000 for p in captures)
hashes=[hashlib.sha256(p.read_bytes()).digest() for p in captures]
assert len(set(hashes[:4]))==4 and hashes[2]==hashes[4], 'plan must remain intact after 3D'
print(f'Actual site: 900 m² from binary DWG, 90 m² draped path, {len(plants)} real plants, {len(generated)} generated origins, exact source export and CSV quantities, five captures.')
