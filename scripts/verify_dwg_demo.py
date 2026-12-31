"""Verify true DWG import, units/layers/block mapping, actual derived plan and exact raw export."""
import base64,json,sys
from pathlib import Path
from ui_pixels import decode_png
root=Path(sys.argv[1]);data=json.loads((root/'dwg-demo.json').read_text(encoding='utf-8'));assert data['schema_version']==8
layer=next(x['layer'] for _,x in data['records'] if x['kind']=='source_layer');dwg=layer['native_dwg']
raw=(root/'dwg-demo.source.dwg').read_bytes();assert raw[:6]==b'AC1032' and raw==(root/'dwg-demo.export.dwg').read_bytes()==base64.b64decode(dwg['original_base64'],validate=True)
assert layer['coordinates']['kind']=='cad' and layer['original_geojson']=='' and layer['visible'];assert dwg['header_units_code']==4 and dwg['input_units']=='millimetre' and not dwg['unit_override']
assert any(l['name']=='Граница' for l in dwg['layers']) and any(l['name']=='Скрытый' and l['off'] for l in dwg['layers'])
assert any(p['source_layer']=='0' and p['effective_layer']=='Здания' and p['block_chain']==['Павильон'] for p in dwg['paths'])
assert any(p['effective_layer']=='Скрытый' and p['hidden'] for p in dwg['paths'])
assert dwg['report']['unsupported']['TEXT']>0
source_id=next(i for i,x in data['records'] if x['kind']=='symbol'); plant=next(x['plant'] for _,x in data['records'] if x['kind']=='plant');assert plant['source_concept']==source_id and plant['model_key']=='grove/birch/procedural'
digests=set()
for mode in ['source','concept','detail']:
 pixels,digest=decode_png(root/f'dwg-demo.{mode}.png',(1280,800),stride=2);digests.add(digest)
 roi=[(r,g,b) for x,y,r,g,b in pixels if 40<=x<910 and 115<=y<730]
 assert sum(min(r,g,b)>110 for r,g,b in roi)>40,(mode,'missing actual geometry')
assert len(digests)==3
print('Native binary DWG exact source/export, units, layers, block references, unsupported entities and three rendered plan captures verified.')
