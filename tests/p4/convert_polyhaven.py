"""QA-only external source normalization: Blender 4.3.2 -> core GLB with tangents.
Use only verified CC0 source assets and record source/export hashes separately.
This script is not part of the product parser and does not imply direct glTF support.
"""
import bpy, sys
from pathlib import Path
args=sys.argv[sys.argv.index('--')+1:]
source,out=(Path(x).resolve() for x in args)
assert source.is_file() and not out.exists()
bpy.ops.wm.read_factory_settings(use_empty=True)
bpy.ops.import_scene.gltf(filepath=str(source))
bpy.ops.export_scene.gltf(filepath=str(out),export_format='GLB',export_tangents=True,export_normals=True,export_texcoords=True,export_yup=True,export_apply=False,export_animations=False,export_skins=False,export_morph=False,export_draco_mesh_compression_enable=False,export_image_format='AUTO')
assert out.is_file()
