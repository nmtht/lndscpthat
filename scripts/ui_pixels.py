"""Standard-library PNG decode for actual native-render regression screenshots."""
import hashlib
import struct
import zlib

def decode_png(path, expected, stride=4):
    """Decode the Bevy RGB/RGBA8 PNG without extra dependencies; reject blank captures."""
    name = str(path)
    data = path.read_bytes()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", name
    w, h, depth, kind, _, _, interlace = struct.unpack(">IIBBBBB", data[16:29])
    assert (w, h) == expected and depth == 8 and kind in (2, 6) and interlace == 0, name
    bpp = 4 if kind == 6 else 3
    i, chunks = 8, []
    while i < len(data):
        n = struct.unpack(">I", data[i:i+4])[0]
        if data[i+4:i+8] == b"IDAT":
            chunks.append(data[i+8:i+8+n])
        i += n + 12
    raw = zlib.decompress(b"".join(chunks))
    width = w * bpp
    assert len(raw) == h * (width + 1), name
    previous = bytearray(width)
    pixels = []
    for y in range(h):
        start = y * (width+1)
        mode = raw[start]
        row = bytearray(raw[start+1:start+1+width])
        assert 0 <= mode <= 4, name
        if mode:
            for i in range(width):
                a = row[i-bpp] if i >= bpp else 0
                b = previous[i]
                c = previous[i-bpp] if i >= bpp else 0
                if mode == 1:
                    predict = a
                elif mode == 2:
                    predict = b
                elif mode == 3:
                    predict = (a+b)//2
                else:
                    p = a+b-c
                    pa, pb, pc = abs(p-a), abs(p-b), abs(p-c)
                    predict = a if pa <= pb and pa <= pc else b if pb <= pc else c
                row[i] = (row[i]+predict) & 255
        if y % stride == 0:
            pixels.extend((x, y, *row[x*bpp:x*bpp+3]) for x in range(0,w,stride))
        previous = row
    return pixels, hashlib.sha256(data).hexdigest()

