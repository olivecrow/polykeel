"""Read positions, split normals, named UVs, material slots and indices back from GLB."""

import math
import struct
import sys
import zlib

from glb_fixture import FileCase, ROOT, rotate

sys.path.insert(0, str(ROOT / "examples/tiled-wall"))
from wall import wall
from polykeel import Geo, PolykeelError, Scene, Sel, TileMapping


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


class TileTests(FileCase):
    def test_named_normal_on_a_tiled_scatter_panel(self):
        scene = Scene("Wall")
        panel = scene.plane("panel", (2, 1), normal="+Z")
        TileMapping(axis="+Z").apply(panel)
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
            self.assertVec(uv["uv0"], p[:2])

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
        glb = self.export(wall(albedo="tile.png"))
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

    def test_translation_and_rotation_on_both_modules(self):
        for space in ["local", "world"]:
            original = self.export(wall(space))
            moved = self.export(wall(space, shift=0.25))
            rotated = self.export(wall(space, rotate_deg=90))
            for name in original.nodes:
                for a, b, c in zip(
                    original.corners(name), moved.corners(name), rotated.corners(name)
                ):
                    if a[0] == "brick":
                        u, v = a[3]["uv0"]
                        self.assertVec(b[3]["uv0"], (u + (0.25 if space == "world" else 0), v))
                        self.assertVec(c[3]["uv0"], (0.5 - (v - 0.25), 0.25 + (u - 0.5)))

    def test_planar_frame_and_instance_guard(self):
        scene = Scene("Sign")
        sign = scene.box("sign", 1)
        tile = TileMapping(tile_size=(2, 1), axis="+Z", rotate_deg=90)
        self.assertIs(tile.apply(sign), sign)
        sign.instance_at((2, 1, 0.25), id="whole")
        good = self.export(scene)
        self.assertEqual(len(good.doc["meshes"]), 1)
        self.assertIn(
            (0, 0.5),
            [tuple(round(x, 6) for x in uv["uv0"]) for _, _, _, uv in good.corners("sign")],
        )
        for pos, rot, scale in [
            ((1, 0, 0), None, None),
            ((0, 0, 0), (0, 90, 0), None),
            ((0, 0, 0), None, 2),
        ]:
            test = Scene("Sign")
            tile.apply(test.box("sign", 1)).instance_at(pos, rot, scale, id="bad")
            before = test.to_dict()
            with self.assertRaisesRegex(PolykeelError, "sign.*bad.*uv0"):
                self.pk.load_inline(test)
                self.pk.build()
            self.assertEqual(test.to_dict(), before)
        split = Scene("Split")
        geo = Geo.box(1)
        for name, x in [("a", 0), ("b", 1)]:
            tile.apply(split.part(name, geo).at(x, 0, 0))
        self.assertEqual(len(self.export(split).doc["meshes"]), 2)

    def test_instance_phase_uses_final_channel_and_later_uv_transform(self):
        def box(step=1):
            scene = Scene("Run")
            part = TileMapping().apply(scene.box("panel", 1))
            part.instance_at((step, 0, 0), id="copy")
            return scene, part

        scaled, part = box()
        part.uv_transform(scale=(0.5, 0.5))
        rotated, part = box()
        part.uv_transform(rotate_deg=45)
        for scene in [scaled, rotated]:
            with self.assertRaisesRegex(PolykeelError, "copy.*uv0"):
                self.pk.load_inline(scene)
                self.pk.build()

        scaled, part = box(0.5)
        part.uv_transform(scale=(2, 2))
        self.assertEqual(len(self.export(scaled).doc["meshes"]), 1)
        replaced, part = box(0.25)
        part.uv_project("uv0", method="box", space="local")
        self.assertEqual(len(self.export(replaced).doc["meshes"]), 1)

    def test_preview_does_not_author_and_import_preserves_other_channel(self):
        scene = Scene("Preview")
        part = scene.box("box", 1).uv_project(output="preview", method="world_tiled")
        self.assertTrue(all(not uv for *_, uv in self.export(scene).corners("box")))
        part.uv_project("light", method="box", tile_size=2)
        source = self.export(scene)
        dest = Scene("Receiver")
        dest.resource("saved", source.path, kind="mesh")
        TileMapping().apply(dest.part("copy", Geo.import_mesh("saved")))
        output = self.export(dest)
        for a, b in zip(source.corners("box"), output.corners("copy"), strict=True):
            self.assertVec(a[1], b[1])
            self.assertVec(a[3]["light"], b[3]["light"])
            self.assertIn("uv0", b[3])

    def test_pose_solved_by_relation_drives_world_coordinates_and_copy_phase(self):
        # The declared pose is at zero. The path sets the evaluated pose to x = .25.
        scene = Scene("Positioned")
        sign = scene.box("sign", 1)
        scene.relation(
            "move",
            "along_path",
            part="sign",
            path=dict(kind="polyline", points=[[0, 0, 0], [1, 0, 0]]),
            t=0.25,
        )
        TileMapping(axis="+Z").apply(sign)
        sign.instance_at((1.25, 0, 0), id="whole")
        glb = self.export(scene)
        self.assertEqual(glb.nodes["sign"]["translation"], [0.25, 0, 0])
        for _, p, _, uv in glb.corners("sign"):
            self.assertVec(uv["uv0"], p[:2])
        self.assertEqual(len(glb.doc["meshes"]), 1)
        sign.instance_at((2, 0, 0), id="bad")
        with self.assertRaises(PolykeelError) as caught:
            self.pk.load_inline(scene)
            self.pk.build()
        self.assertEqual(caught.exception.native_code, "UV_MAPPING_AMBIGUOUS")

    def test_active_variant_keeps_external_uv_while_authoring_new_channel(self):
        scene = Scene("Door")
        scene.resource("door_uv", ROOT / "examples/door/door.uv.json", kind="uv_attachment")
        door = scene.box(
            "door",
            [0.88, 2, 0.05],
            min=(-0.44, 0, -0.025),
            variant="low",
            variants=dict(
                low=dict(geometry="door.geometry", uv_attachments={"bake_uv": "door_uv"})
            ),
        )
        initial = scene.to_dict()
        for call in [
            lambda: TileMapping(channel="bake_uv").apply(door, "wood"),
            lambda: door.transfer_surface("other", max_distance=0.1, uv_channels="bake_uv"),
        ]:
            with self.assertRaisesRegex(ValueError, "external attachment"):
                call()
            self.assertEqual(scene.to_dict(), initial)
        source = self.export(scene)
        TileMapping().apply(door)
        dest = self.export(scene)
        for a, b in zip(source.corners("door"), dest.corners("door"), strict=True):
            self.assertEqual(a[1], b[1])
            self.assertEqual(a[3]["bake_uv"], b[3]["bake_uv"])
            self.assertEqual(set(b[3]), {"uv0", "bake_uv"})

    def test_albedo_uses_selected_tile_channel_when_uv0_already_exists(self):
        (self.out / "tile.png").write_bytes(tile_png())
        scene = Scene("Existing")
        scene.material("brick", albedo={"uri": "tile.png", "uv_channel": "brickUV"})
        part = scene.box("block", 1).uv_project("uv0", tile_size=5)
        original = self.export(scene)
        TileMapping(channel="brickUV").apply(part, "brick")
        glb = self.export(scene)
        (prim,) = glb.primitives("block")
        pbr = glb.doc["materials"][prim["material"]]["pbrMetallicRoughness"]
        self.assertEqual(pbr["baseColorTexture"]["texCoord"], 1)
        self.assertEqual(prim["extras"]["uv_channels"], ["uv0", "brickUV"])
        for a, b in zip(original.corners("block"), glb.corners("block"), strict=True):
            self.assertEqual(a[1:3], b[1:3])
            self.assertEqual(a[3]["uv0"], b[3]["uv0"])
            self.assertVec(b[3]["brickUV"], [v * 5 for v in b[3]["uv0"]])

    def test_variant_that_replaces_the_base_edit_is_reported_before_mutation(self):
        for field, replacement in [
            ("modifiers", []),
            ("material", "stone"),
            ("material_overrides", []),
        ]:
            scene = Scene("Existing").material("stone").material("brick").material("cap")
            p = scene.box("panel", 1, variant="low", variants={"low": {field: replacement}})
            before = scene.to_dict()
            with self.assertRaisesRegex(ValueError, f"variants.low.{field}"):
                TileMapping().apply(p, "brick", overrides=[(Sel.faces.top(), "cap")])
            self.assertEqual(before, scene.to_dict())
            if field == "modifiers":
                with self.assertRaisesRegex(ValueError, "variants.low.modifiers"):
                    p.taper(0.5, axis="y", interval=(0, 1))
                self.assertEqual(before, scene.to_dict())
            else:
                TileMapping().apply(p)
                self.assertTrue(all("uv0" in uv for *_, uv in self.export(scene).corners("panel")))

    def test_selective_finish_and_invalid_input(self):
        scene = Scene("Curb")
        part = scene.box("curb", [2, 0.25, 0.25])
        before = scene.to_dict()
        for call in (
            lambda: TileMapping(tile_size=0),
            lambda: TileMapping(axis="side"),
            lambda: TileMapping(offset=(math.nan, 0)),
            lambda: TileMapping().apply(part, "stone", overrides=[(Sel.edges.hard(), "a")]),
        ):
            with self.assertRaises(ValueError):
                call()
            self.assertEqual(before, scene.to_dict())
        TileMapping().apply(part, bevel=0.01, edges=Sel.edges.length(min=1).expect(4))
        self.assertGreater(len(list(self.export(scene).corners("curb"))), 36)
