"""Validate the four actual headless render files without image dependencies."""
from pathlib import Path
import hashlib
import struct
import sys

directory = Path(sys.argv[1])
hashes = set()
for season in ("spring", "summer", "autumn", "winter"):
    path = directory / f"grove-{season}.png"
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", f"{path}: not PNG"
    assert data[12:16] == b"IHDR"
    assert struct.unpack_from(">II", data, 16) == (1280, 800), f"{path}: wrong dimensions"
    assert len(data) > 50000, f"{path}: suspiciously small capture"
    hashes.add(hashlib.sha256(data).hexdigest())
assert len(hashes) == 4, "Season captures must be distinct"
print("Grove: four distinct 1280 × 800 PNG captures verified")
