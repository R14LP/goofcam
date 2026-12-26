"""Packs MediaPipe's canonical face model (Apache 2.0) into assets/face_mesh.bin.

usage: make_face_mesh.py canonical_face_model.obj out.bin
Layout, little endian: 468 x (u, v) f32, then 898 x 3 u16 landmark indices.
"""
import struct
import sys

vt, faces, uv = [], [], [None] * 468
for line in open(sys.argv[1]):
    k, *rest = line.split()
    if k == "vt":
        vt.append((float(rest[0]), 1 - float(rest[1])))
    elif k == "f":
        tri = [tuple(int(n) - 1 for n in c.split("/")[:2]) for c in rest]
        faces.append([v for v, _ in tri])
        for v, t in tri:
            assert uv[v] in (None, vt[t]), "one uv per landmark expected"
            uv[v] = vt[t]
assert len(faces) == 898 and all(uv)
with open(sys.argv[2], "wb") as f:
    for p in uv:
        f.write(struct.pack("<2f", *p))
    for t in faces:
        f.write(struct.pack("<3H", *t))
