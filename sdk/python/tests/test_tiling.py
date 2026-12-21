"""Read positions, split normals, named UVs, material slots and indices back from GLB."""

import math
import struct
import sys
import zlib

from glb_fixture import FileCase, ROOT, rotate

sys.path.insert(0, str(ROOT / "examples/tiled-wall"))
from wall import wall
from polykeel import Geo, PolykeelError, Scene, Sel


def tile_png():
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    header = struct.pack(">2I5B", 512, 512, 8, 2, 0, 0, 0)
    pixels = b"".join(b"\0" + (b"\xff\x88\x44" * 256 + b"\xff\xaa\x55" * 256) for _ in range(512))
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(pixels))
        + chunk(b"IEND", b"")
    )


def saved_wall():
    import json
    from pathlib import Path
    return json.loads((Path(__file__).parent/"legacy-wall.json").read_bytes())


class TileTests(FileCase):
    def test_named_normal_on_a_tiled_scatter_panel(self):
        scene = Scene("Wall")
        panel = scene.plane("panel", (2, 1), normal="+Z")
        self.pk.load_inline(scene)
        points = self.pk.scatter_surface("panel", count=3, seed=15)
        self.assertEqual((points.area_m2, len(points)), (2, 3))
        for point in points:
            self.assertAlmostEqual(point.position[2], 0)
            self.assertVec(rotate(point.rotation_xyzw, (0, 1, 0)), (0, 0, 1))
        corners = list(self.export(scene).corners("panel"))
        self.assertEqual(len(corners), 6)
        for _, p, n, uv in corners:
            self.assertVec(n, (0, 0, 1))
            self.assertEqual(uv, {})

    def test_shape_axes_preserve_defaults_vectors_and_invalid_input(self):
        for name, args, field, default in [
            ("plane", ((2, 1),), "normal", None),
            ("grid", ((2, 1), 2, 1), "normal", None),
            ("disk", (0.5,), "normal", [0, 1, 0]),
            ("cylinder", (0.5, 1), "axis", [0, 1, 0]),
        ]:
            with self.subTest(shape=name):
                scene = Scene("Axes")
                build = getattr(scene, name)
                build("base", *args)
                before = scene.to_dict()
                node = before["nodes"]["base.geometry"]
                if default is None:
                    self.assertNotIn(field, node)
                else:
                    self.assertEqual(node[field], default)
                with self.assertRaises(ValueError):
                    build("panel", *args, **{field: "sideways"})
                self.assertEqual(scene.to_dict(), before)
                build("panel", *args, **{field: "-x"})
                build("vector", *args, **{field: [-1, 0, 0]})
                scene.part("ref", getattr(Geo, name)(*args, **{field: "-x"}))
                nodes = scene.to_dict()["nodes"]
                self.assertEqual(nodes["panel.geometry"], nodes["vector.geometry"])
                self.assertEqual(nodes["panel.geometry"][field], nodes["ref.geometry"][field])
                self.pk.load_inline(scene)
                self.pk.build()

    def test_shared_seam_pitch_hard_edge_and_embedded_albedo(self):
        (self.out / "tile.png").write_bytes(tile_png())
        glb = self.legacy_glb(saved_wall())
        front = {}
        for name, length, x0 in [("short", 3, 0), ("long", 6, 3)]:
            rows = list(glb.corners(name))
            self.assertEqual(len(rows), 12)
            self.assertEqual({slot for slot, *_ in rows}, {"brick", "coping"})
            for slot, p, n, channels in rows:
                self.assertVec(n, (0, 0, 1) if slot == "brick" else (0, 1, 0))
                if slot == "brick":
                    self.assertVec(channels["uv0"], (p[0] - 0.125 + 0.5, p[1] - 0.375 + 0.25))
            self.assertEqual(len({n for _, p, n, _ in rows if p == (x0, 2, 0)}), 2)
            uv = {p: u["uv0"] for slot, p, _, u in rows if slot == "brick"}
            front[name] = uv
            du = uv[(x0 + length, 0, 0)][0] - uv[(x0, 0, 0)][0]
            self.assertEqual(du, length)
            self.assertEqual(self.pk.select(name, Sel.edges.hard())["count"], 1)
            material = next(m for m in glb.doc["materials"] if m["name"] == "brick")
            texture = material["pbrMetallicRoughness"]["baseColorTexture"]
            self.assertEqual(texture["texCoord"], 0)
            image = glb.doc["images"][glb.doc["textures"][texture["index"]]["source"]]
            view = glb.doc["bufferViews"][image["bufferView"]]
            w, h = struct.unpack_from(">2I", glb.data, glb.start + view["byteOffset"] + 16)
            self.assertEqual((w * du / length, h), (512, 512))
        for p in [(3, 0, 0), (3, 2, 0)]:
            for a, b in zip(front["short"][p], front["long"][p]):
                self.assertLessEqual(abs(a - b - round(a - b)), 1e-4)

    def test_modeling_has_no_uv_or_material_factor_authoring(self):
        import polykeel
        scene = Scene("Plain")
        part = scene.box("box", 1)
        for handle in (part, polykeel.Edit(self.pk, "Plain", 1, "edit")):
            self.assertFalse(hasattr(handle, "uv_project"))
            self.assertFalse(hasattr(handle, "uv_transform"))
        self.assertFalse(hasattr(polykeel, "TileMapping"))
        for key in ("metallic", "roughness", "emissive"):
            with self.assertRaises(TypeError):
                scene.material("mat", **{key: 0.5})
        self.assertTrue(all(not uv for _,_,_,uv in self.export(scene).corners("box")))

    def test_legacy_projection_phase_and_transfer_are_read_only(self):
        from polykeel import PolykeelError
        doc = saved_wall()
        (self.out/"tile.png").write_bytes(tile_png())
        for part in doc["parts"].values():
            for m in part["modifiers"]:
                if m["kind"] == "uv_project":
                    m["space"] = "local"
                    m["check_instance_phase"] = False
        original = self.legacy_glb(doc)
        self.assertTrue(any(uv for _,_,_,uv in original.corners("short")))
        with self.assertRaisesRegex(PolykeelError, "read-only"):
            self.pk.edit_mesh("short").move_vertex(0, [0,0,.1]).commit()
        with self.assertRaisesRegex(PolykeelError, "legacy_snapshot"):
            self.pk.load_inline(doc)

    def test_legacy_glb_reimport_keeps_existing_factors_slots_normals_and_uvs(self):
        scene = Scene("Archive")
        scene.material("bronze", [.31, .25, .13, 1])
        scene.box("block", 1).material("bronze")
        doc = scene.to_dict()
        doc["materials"]["bronze"].update(metallic=.85, roughness=.27, emissive=[.11, .13, .15])
        with self.assertRaisesRegex(PolykeelError, "legacy_snapshot"):
            self.pk.load_inline(doc)
        doc["parts"]["block"]["modifiers"] = [
            dict(kind="uv_project", id="saved", enabled=True, channel="light", method="box", output="authored")]
        original = self.legacy_glb(doc)
        saved = self.out / "archive.glb"
        saved.write_bytes(original.data)
        receiver = Scene("Reimport")
        receiver.resource("saved", saved, kind="mesh")
        receiver.part("copy", Geo.import_mesh("saved"))
        result = self.export(receiver)
        self.assertEqual(saved.read_bytes(), original.data)
        for a, b in zip(original.corners("block"), result.corners("copy"), strict=True):
            self.assertEqual((a[0], b[0]), ("bronze", "bronze"))
            self.assertVec(a[1], b[1])
            self.assertVec(a[2], b[2])
            self.assertEqual(set(b[3]), {"light"})
            self.assertVec(a[3]["light"], b[3]["light"])
        slot = next(m for m in result.doc["materials"] if m["name"] == "bronze")
        self.assertVec(slot["emissiveFactor"], [.11, .13, .15])
        self.assertVec(slot["pbrMetallicRoughness"]["baseColorFactor"], [.31, .25, .13, 1])
        self.assertAlmostEqual(slot["pbrMetallicRoughness"]["metallicFactor"], .85)
        self.assertAlmostEqual(slot["pbrMetallicRoughness"]["roughnessFactor"], .27)

    def test_external_uv_channel_is_preserved(self):
        self.pk.load_path(ROOT / "examples/door/bound.json")
        glb = self.pk.compile(self.out)["geometry_path"]
        from glb_fixture import Glb
        mesh = Glb(glb)
        self.assertTrue(any("TEXCOORD_0" in p["attributes"]
                            for m in mesh.doc["meshes"] for p in m["primitives"]))
