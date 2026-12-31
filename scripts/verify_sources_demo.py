"""Actual source canvas rendering + exact source file export / separate authored model."""
import json
from pathlib import Path
import sys
from ui_pixels import decode_png
root=Path(sys.argv[1]); p=json.loads((root/'sources-demo.json').read_text()); assert p['schema_version']==7
records=dict(p['records']); layers=[x['layer'] for x in records.values() if x['kind']=='source_layer'];assert len(layers)==3
assert [l['kind'] for l in layers]==['boundary','buildings','utilities']
assert layers[0]['coordinates']['kind']=='wgs84'
assert layers[1]['coordinates']['kind']=='declared' and layers[1]['coordinates']['units']=='metres'
assert layers[2]['coordinates']['units']=='millimetres'
for l in layers:
    assert l['visible'] and l['original_geojson'].encode()==(root/l['name']).read_bytes()
assert (root/'sources-demo.export.geojson').read_bytes()==(root/'sources-demo.utilities.geojson').read_bytes()
assert not p['entities'] and len([r for r in records.values() if r['kind']=='symbol'])==1
hashes=set()
for mode in ('geographic','projected','overlay'):
    pixels,digest=decode_png(root/f'sources-demo.{mode}.png',(1280,800), stride=2);hashes.add(digest)
    header=[(r,g,b) for x,y,r,g,b in pixels if y<80];assert all(max(r,g,b)-min(r,g,b)<4 for r,g,b in header),mode
    assert sum(r>150 and g>150 and b>150 for r,g,b in header)>100,mode
    canvas=[(r,g,b) for x,y,r,g,b in pixels if 25<x<910 and 100<y<750];assert sum(max(r,g,b)>110 for r,g,b in canvas)>150,(mode,'empty source map')
assert len(hashes)==3
print('Source GeoJSON exact export, CRS/units, read-only geometry, schema7 and actual grayscale source canvases verified.')
