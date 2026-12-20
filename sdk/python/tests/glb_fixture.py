"""Independent readback of the indexed, flat TRS nodes emitted by PolyKeel."""

from pathlib import Path
import json
import math
import struct
import sys
from tempfile import TemporaryDirectory
import unittest

SDK = Path(__file__).resolve().parents[1]
ROOT = SDK.parents[1]
sys.path.insert(0, str(SDK))
from polykeel import PolykeelSession


def rotate(q, v):
    x, y, z, w = q
    a, b, c = v
    i, j, k = 2 * (y * c - z * b), 2 * (z * a - x * c), 2 * (x * b - y * a)
    return a + w * i + y * k - z * j, b + w * j + z * i - x * k, c + w * k + x * j - y * i


class Glb:
    def __init__(self, path):
        self.path = Path(path)
        self.data = self.path.read_bytes()
        magic, version, size, length, kind = struct.unpack_from("<4sIII4s", self.data)
        assert (magic, version, size, kind) == (b"glTF", 2, len(self.data), b"JSON")
        self.doc = json.loads(self.data[20 : 20 + length])
        self.start = 28 + length
        self.nodes = {n["extras"]["part_id"]: n for n in self.doc["nodes"]}

    def write_variant(self, path, doc):
        """Repackage modified JSON with the original BIN chunk for negative tests."""
        raw = json.dumps(doc, separators=(",", ":")).encode()
        raw += b" " * (-len(raw) % 4)
        tail = self.data[self.start - 8 :]
        header = struct.pack("<4sIII4s", b"glTF", 2, 20 + len(raw) + len(tail), len(raw), b"JSON")
        path.write_bytes(header + raw + tail)
        return path

    def offset(self, index):
        a = self.doc["accessors"][index]
        view = self.doc["bufferViews"][a["bufferView"]]
        return self.start + view.get("byteOffset", 0) + a.get("byteOffset", 0)

    def read(self, index):
        a = self.doc["accessors"][index]
        fmt = {"SCALAR": "<I", "VEC3": "<3f", "VEC2": "<2f"}[a["type"]]
        offset = self.offset(index)
        stride = self.doc["bufferViews"][a["bufferView"]].get("byteStride", struct.calcsize(fmt))
        return [struct.unpack_from(fmt, self.data, offset + i * stride) for i in range(a["count"])]

    def primitives(self, name):
        return self.doc["meshes"][self.nodes[name]["mesh"]]["primitives"]

    def corners(self, name, world=True):
        node = self.nodes[name]
        for p in self.primitives(name):
            slot = p["extras"]["material_slot"]
            assert slot == self.doc["materials"][p["material"]]["name"]
            a = p["attributes"]
            pos, normals = self.read(a["POSITION"]), self.read(a["NORMAL"])
            streams = {
                channel: self.read(a[f"TEXCOORD_{i}"])
                for i, channel in enumerate(p["extras"]["uv_channels"])
            }
            indices = self.read(p["indices"])
            assert len(indices) % 3 == 0
            for (i,) in indices:
                point, normal = pos[i], normals[i]
                if world:
                    point = rotate(node["rotation"], [v * s for v, s in zip(point, node["scale"])])
                    point = tuple(v + t for v, t in zip(point, node["translation"]))
                    normal = rotate(
                        node["rotation"], [v / s for v, s in zip(normal, node["scale"])]
                    )
                    normal = tuple(v / math.hypot(*normal) for v in normal)
                yield slot, point, normal, {k: uv[i] for k, uv in streams.items()}


class FileCase(unittest.TestCase):
    def setUp(self):
        self.out = Path(self.enterContext(TemporaryDirectory(dir=SDK / "tests")))
        self.pk = self.enterContext(PolykeelSession())
        self.serial = 0

    def export(self, scene):
        self.serial += 1
        path = scene.save(self.out / f"scene{self.serial}.json")
        self.pk.load_path(path)
        self.pk.build()
        return Glb(self.pk.compile(self.out)["geometry_path"])

    def legacy_glb(self, document):
        """Exercise the compatibility reader with saved input, never the new authoring SDK."""
        self.serial += 1
        path = self.out / f"legacy{self.serial}.json"
        path.write_text(json.dumps(document), encoding="utf-8")
        original = path.read_bytes()
        self.pk.load_legacy_path(path)
        result = Glb(self.pk.compile(self.out)["geometry_path"])
        self.assertEqual(original, path.read_bytes())
        return result

    def legacy_box(self, scene, name):
        doc = scene.to_dict()
        doc["parts"][name].setdefault("modifiers", []).append(
            dict(kind="uv_project", id="tile", enabled=True, channel="uv0", method="box", output="authored"))
        return self.legacy_glb(doc)

    def assertVec(self, a, b, eps=1e-6):
        self.assertLessEqual(math.dist(a, b), eps, (a, b))
