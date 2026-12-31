"""Repack Poly Haven fern_02 source glTF/1K maps into embedded binary assets.

Supply the directory containing fern.gltf, fern.bin, diff.jpg, nor_gl.jpg,
arm.jpg and alpha.png from https://api.polyhaven.com/files/fern_02.
Requires Pillow; this is an offline asset-authoring script, not a build step.
"""
import json
from pathlib import Path
import struct
import sys

from PIL import Image

source, output = map(Path, sys.argv[1:3])
output.mkdir(parents=True, exist_ok=True)
gltf = json.loads((source / "fern.gltf").read_text())
data = (source / "fern.bin").read_bytes()
mesh_data = bytearray(b"FERN")
mesh_data.extend(struct.pack("<I", len(gltf["meshes"])))

def accessor(index):
    a = gltf["accessors"][index]
    v = gltf["bufferViews"][a["bufferView"]]
    start = v.get("byteOffset", 0) + a.get("byteOffset", 0)
    width = {"VEC3": 3, "VEC2": 2, "SCALAR": 1}[a["type"]]
    code = {5126: "f", 5123: "H", 5125: "I"}[a["componentType"]]
    size = struct.calcsize(code) * width
    stride = v.get("byteStride", size)
    return [
        struct.unpack_from("<" + code * width, data, start + t * stride)
        for t in range(a["count"])
    ]

for mesh in gltf["meshes"]:
    primitive = mesh["primitives"][0]
    attributes = primitive["attributes"]
    pos, nor, uv = (accessor(attributes[key]) for key in ("POSITION", "NORMAL", "TEXCOORD_0"))
    indices = accessor(primitive["indices"])
    mesh_data.extend(struct.pack("<II", len(pos), len(indices)))
    for array in (pos, nor, uv):
        for vector in array:
            mesh_data.extend(struct.pack("<" + "f" * len(vector), *vector))
    for (index,) in indices:
        mesh_data.extend(struct.pack("<I", index))
(output / "fern.meshbin").write_bytes(mesh_data)
for name in ("diff", "nor_gl", "arm"):
    image = Image.open(source / f"{name}.jpg").convert("RGB")
    image = image.resize((512, 512), Image.Resampling.LANCZOS)
    image = image.point(lambda x: round(x / 4) * 4 if x < 254 else 255)
    if name == "diff":
        alpha = Image.open(source / "alpha.png").convert("L")
        image.putalpha(alpha.resize((512, 512), Image.Resampling.LANCZOS))
    image.save(output / f"fern_{name}.png", optimize=True)
