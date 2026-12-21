"""GPU regressions use only geometric fixtures and one-texel constants."""
import json
from math import radians, tan
from pathlib import Path
import struct
import zlib

from glb_fixture import FileCase
import polykeel as pk


def constant_map(path, rgba):
    def chunk(name, data=b""):
        return (struct.pack(">I", len(data)) + name + data
                + struct.pack(">I", zlib.crc32(name + data)))
    path.write_bytes(b"\x89PNG\r\n\x1a\n"
                     + chunk(b"IHDR", struct.pack(">2I5B", 1, 1, 8, 6, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(bytes([0, *rgba]))) + chunk(b"IEND"))
    return str(path)


def dimensions(path):
    return struct.unpack(">II", Path(path).read_bytes()[16:24])


class AssetPreview(FileCase):
    def cube(self):
        scene = pk.Scene("Subject")
        scene.box("block", 1)
        path = self.legacy_box(scene,"block").path
        self.pk.load_asset(path)
        return path

    def test_combined_load_and_capture_is_atomic(self):
        config = dict(views=["front", "back"], size=[112, 96])
        data = {"positions": [[0,0,0], [1,0,0], [0,1,0]], "triangles": [[0,1,2]]}
        self.assertIn("load_preview", self.pk.describe()["capabilities"])
        before = self.pk._seq
        first = self.pk.inspect_asset(self.out/"first", source=data, **config)
        self.assertEqual(self.pk._seq, before + 1)
        self.assertEqual(self.pk.revision, 1)
        self.assertEqual(self.pk.scene_id, "asset")
        self.assertEqual(first["reused_images"], 0)
        self.assertEqual(len(first["paths"]), 2)
        face = self.pk.asset_faces(0)
        for options in (dict(source="missing-asset.obj"), dict(source=data, views=[])):
            with self.assertRaises(pk.PolykeelError):
                self.pk.inspect_asset(self.out/"bad", **options)
            self.assertFalse((self.out/"bad").exists())
            self.assertEqual(self.pk.revision, 1)
            self.assertEqual(self.pk.asset_faces(0), face)
        for fields in (dict(asset=data, preview=config), dict(asset=data, out_dir=self.out/"bad"),
                       dict(asset=data, preview=config, out_dir=self.out/"bad",
                            replace=True, base_revision=0)):
            with self.assertRaises(pk.PolykeelError):
                self.pk._rpc("load", **fields)
        self.assertFalse((self.out/"bad").exists())
        repeat = self.pk.inspect_asset(self.out/"again", **config)
        self.assertEqual(repeat["reused_images"], 2)
        self.assertEqual([Path(p).read_bytes() for p in first["paths"]],
                         [Path(p).read_bytes() for p in repeat["paths"]])
        replacement = self.pk.inspect_asset(self.out/"next", source=data, **config)
        self.assertEqual(self.pk.revision, 2)
        self.assertEqual(replacement["reused_images"], 0)
        self.assertEqual(self.pk.asset_faces(0), face)
        self.pk.close_scene()
        self.assertFalse(self.pk.describe()["gpu_initialized"])
        with self.assertRaises(pk.PolykeelError):
            self.pk.inspect_asset(self.out/"bad", source=data, views=[])
        self.assertFalse(self.pk.describe()["gpu_initialized"])
        self.assertFalse((self.out/"bad").exists())

    def test_preview_evicts_the_oldest_image_and_rewrites_files(self):
        self.cube()
        lights = [[i + 1., 1., .5] for i in range(33)]
        def capture(name, directions):
            return self.pk.inspect_asset(self.out/name, views=["front"], size=[96, 80],
                                         modes=["clay"], lights=directions)
        batch = capture("many", lights)
        self.assertEqual(len(batch["paths"]), 33)
        self.assertEqual(batch["reused_images"], 0)
        # First and last share the same camera lock as in the 33-image request.
        endpoints = capture("ends", [lights[0], lights[-1]])
        self.assertEqual(endpoints["reused_images"], 1)
        for i in (0, -1):
            self.assertEqual(Path(batch["paths"][i]).read_bytes(),
                             Path(endpoints["paths"][i]).read_bytes())
        self.assertEqual(capture("again", lights[:1])["reused_images"], 1)

    def test_preview_reuse_is_scoped_to_input_camera_and_lighting(self):
        path = self.cube()
        def capture(label, expected, **changes):
            params = dict(views=["front", "back"], size=[96, 80],
                          modes=["clay", "wireframe"], lights=[[1., 1., 1.]])
            params.update(changes)
            out = self.pk.inspect_asset(self.out/label, **params)
            self.assertEqual(out["reused_images"], expected)
            return Path(out["manifest"]).read_bytes(), [Path(p).read_bytes() for p in out["paths"]]

        original = capture("fresh", 0)
        self.assertEqual(capture("repeat", 4), original)
        self.assertNotEqual(capture("light", 0, lights=[[-1, 0, .1]])[1][0], original[1][0])
        self.assertNotEqual(capture("turn", 2, views=["front", "left"])[0], original[0])
        capture("resized", 0, size=[100, 76])
        capture("fov", 0, fov_deg=37)
        capture("material", 0, modes=["material"])
        capture("material2", 0, modes=["material"])
        capture("compare", 0, compare=[path])
        self.assertEqual(capture("again", 4), original)
        self.pk.load_asset(path)
        self.assertEqual(capture("reload", 0), original)
        self.pk.load_asset({"positions": [[0,0,0], [1,0,0], [0,1,0]],
                            "triangles": [[0,1,2]]})
        self.assertNotEqual(capture("new", 0)[1], original[1])

    def test_cameras_lights_modes_and_comparisons(self):
        subject = self.cube()
        config = dict(views=[dict(direction="front", focus=dict(part="block"),
                                  distance=2.5, fov_deg=41)],
                      modes=["clay", "wireframe", "normal", "face_normal", "material"],
                      size=[128, 96], lights=[[1, 0, 1], [-1, 1, .1]], compare=[subject])
        frames = self.pk.inspect_asset(self.out/"session", **config)
        self.assertEqual(frames["warnings"], [])
        self.assertEqual(len(frames["paths"]), 30)
        doc = json.loads(Path(frames["manifest"]).read_bytes())
        self.assertEqual(len(doc["cameras"]), 1)
        camera = doc["cameras"][0]["views"][0]
        self.assertVec(camera["target"], (.5, .5, .5))
        self.assertVec(camera["eye"], (.5, .5, 3.0))
        self.assertAlmostEqual(camera["projection_matrix"][5], 1 / tan(radians(41/2)))
        captures = doc["captures"]
        self.assertEqual(len(captures), 20)
        images = [Path(frames["manifest"]).parent/row["path"] for row in captures]
        self.assertEqual([dimensions(p) for p in images], [(128, 96)]*20)
        data = [p.read_bytes() for p in images]
        self.assertEqual(data[:10], data[10:])
        self.assertNotEqual(data[0], data[1])
        self.assertNotEqual(data[0], data[2])
        self.assertNotEqual(data[0], data[4])
        self.assertTrue(all("diff" in row for row in captures[10:]))
        self.assertTrue(self.pk.check_asset()["passed"])
        with self.assertRaises(pk.PolykeelError):
            self.pk.inspect_asset(self.out/"session")
        self.assertEqual(images[0].read_bytes(), data[0])

    def test_camera_ray_and_surface_distance_reuse_qa(self):
        path = self.cube()
        view = {"direction": "front", "ray_origin":[.25, .37, 5], "distance":.55}
        cfg = dict(views=[view], measure_distance=True, size=[128, 96])
        frame = self.pk.inspect_asset(self.out/"ray", **cfg)
        doc = json.loads(Path(frame["manifest"]).read_bytes())
        row, = doc["measurements"]
        self.assertVec(row["nearest"], (.25, .37, 1))
        self.assertVec(row["hit"]["position"], row["nearest"])
        self.assertAlmostEqual(row["distance_m"], .55)
        self.assertEqual(self.pk.asset_faces(row["hit"]["face"])[0]["part"], "block")
        q = self.pk.check_asset(details=True)
        self.pk.load_asset(path)
        self.assertEqual(q, self.pk.check_asset(details=True))
        frame2 = self.pk.inspect_asset(self.out/"ray2", **cfg)
        self.assertEqual(doc, json.loads(Path(frame2["manifest"]).read_bytes()))
        for bad in [dict(view, target=[0,0,0]), dict(view, ray_origin=[2,2,2])]:
            with self.assertRaises(pk.PolykeelError):
                self.pk.inspect_asset(self.out/"miss", views=[bad])

    def test_channel_maps_and_packed_equivalence(self):
        self.cube()
        mask = constant_map(self.out/"packed.png", [255, 0, 0, 255])
        color = constant_map(self.out/"base.png", [220, 16, 44, 255])
        normal = constant_map(self.out/"normal.png", [128, 200, 212, 255])
        def channel(c):
            return {"path": mask, "channel": c}
        packed = dict(base_color=color, metallic=channel("r"), smoothness=channel("a"),
                      ao=channel("g"))
        alts = [
            dict(base_color=color, metallic=channel("a"), roughness=channel("g"), ao=channel("g")),
            dict(base_color=color, metallic=channel("a"), smoothness=channel("r"), ao=channel("g")),
            dict(packed, ao=channel("a")),
            dict(packed, metallic=channel("b")),
            dict(packed, smoothness=channel("g")),
            dict(packed, base_color=[.2, .7, .1]),
            dict(packed, normal=normal),
            dict(packed, normal=normal, invert_normal_y=True),
        ]
        result = self.pk.inspect_asset(self.out/"maps", views=["iso_fr"], modes=["material"],
                                       size=[144, 128], materials={"#0": packed},
                                       compare=[{"materials": {"*": m}} for m in alts])
        data = [Path(p).read_bytes() for p in result["paths"] if not p.endswith("-diff.png")]
        self.assertEqual(result["warnings"], [])
        self.assertEqual(data[0], data[1])
        self.assertEqual(data[0], data[2])
        self.assertEqual(len(set(data[2:])), len(data)-2)

    def test_cli_reference_and_partial_failure(self):
        path = self.cube()
        first = self.pk.inspect_asset(self.out/"ref", size=[80, 96], views=["back"])
        photo = first["paths"][0]
        views = [dict(direction="back", reference=photo),
                 dict(direction="left", reference=dict(path=photo, blend="outline")),
                 dict(direction="right", focus=dict(face=0)), "iso_fl"]
        job = pk.inspect_asset(path, self.out/"cli", views=views, size=[80, 96])
        self.assertEqual(len(job["paths"]), 6)
        self.assertEqual(dimensions(job["paths"][1]), (160, 96))
        self.assertEqual(Path(job["paths"][0]).read_bytes(), Path(photo).read_bytes())
        self.assertEqual(len(json.loads(Path(job["manifest"]).read_bytes())["cameras"]), 4)
        for error in [dict(views=[dict(focus=dict(group="absent"))]),
                      dict(lights=[[0, 0, 0]]), dict(views=[]),
                      dict(materials={"*": {"metallic": .5}}),
                      dict(materials={"*": {"smoothness": photo, "roughness": photo}}),
                      dict(compare=[{"asset": "missing.glb"}]),
                      dict(views=["back", dict(reference="missing-image.png")])]:
            with self.assertRaises(pk.PolykeelError):
                self.pk.inspect_asset(self.out/"bad", size=[48, 48], **error)
            self.assertFalse((self.out/"bad").exists())
            self.assertFalse(list(self.out.glob(".preview-*")))

    def test_untextured_diagnostics_work_without_uv(self):
        (self.out/"mat.mtl").write_text("newmtl A\nmap_Kd not-present.png\n")
        path = self.out/"patch.obj"
        path.write_text("mtllib mat.mtl\nusemtl A\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")
        load = self.pk.load_asset(path)
        self.assertIn("not-present.png", load["warnings"][0])
        self.assertIn("MISSING_MATERIAL_FILE", pk.check_asset(path)["counts"])
        clay = self.pk.inspect_asset(self.out/"clay", size=[64, 64], views=["front"])
        self.assertEqual(load["warnings"], clay["warnings"])
        constant_map(self.out/"not-present.png", [90, 200, 10, 255])
        self.pk.load_asset(path)
        self.pk.inspect_asset(self.out/"untextured", size=[64, 64], views=["front"])
        with self.assertRaisesRegex(pk.PolykeelError, "require complete authored UVs"):
            self.pk.inspect_asset(self.out/"mat", modes=["material"], size=[64, 64])

        with path.open("a") as f:
            f.write("usemtl Other\nvt 0 0\nvt 1 0\nvt 1 1\nf 2/1 3/2 1/3\n")
        self.pk.load_asset(path)
        self.pk.inspect_asset(self.out/"mixed", size=[64, 64], modes=["material"],
                              materials={"A": {"base_color": [.5]*3},
                                         "Other": {"base_color": self.out/"not-present.png"}})
        path.write_text("mtllib ../outside.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")
        with self.assertRaisesRegex(pk.PolykeelError, "invalid companion path"):
            self.pk.load_asset(path)
