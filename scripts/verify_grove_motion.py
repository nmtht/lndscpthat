"""Verify actual motion/rain captures and simulation advancing in their logs."""
from pathlib import Path
import hashlib
import re
import struct
import sys

directory = Path(sys.argv[1])
files = [directory / f"grove-clouds-{i}.png" for i in range(3)]
files.append(directory / "grove-rain.png")
hashes = set()
for file in files:
    b = file.read_bytes()
    assert b[:8] == b"\x89PNG\r\n\x1a\n", f"{file}: not PNG"
    w, h = struct.unpack_from(">II", b, 16)
    assert w >= 320 and h >= 320 and len(b) > 5000
    hashes.add(hashlib.sha256(b).hexdigest())
assert len(hashes) == 4, "Weather frames must be distinct"
cloud_log = (directory / "clouds.log").read_text()
captures = re.findall(r"cloud offset ([\d.\-]+),([\d.\-]+) wetness", cloud_log)
assert len(captures) == 3 and len(set(captures)) == 3, "Cloud offset must actually advance"
rain_log = (directory / "rain.log").read_text()
wet = re.findall(r"wetness ([\d.]+) graphics", rain_log)
assert wet and float(wet[-1]) >= 0.6, "Rain must produce actual wetness"
print("Grove: three different rendered cloud frames, advancing cloud offset and wet weather verified")
