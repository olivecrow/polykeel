"""Determinism, face guards and cross-face spacing on the transformed ramp."""

import itertools
import math
import sys

from glb_fixture import FileCase, ROOT, rotate

sys.path.insert(0, str(ROOT / "examples/world-details"))
from details import ramp, studs
from polykeel import PathPlacement, PolykeelError, Scene, Sel


class ScatterTests(FileCase):
    def setUp(self):
        super().setUp()
        self.scene = ramp()
        self.pk.load_inline(self.scene)
        self.params = dict(
            faces=Sel.faces.tag("grip").expect(2),
            density=4,
            seed=42,
            min_distance=0.25,
            scale=(0.8, 1.2),
            rotation_deg=(-30, 30),
        )

    def test_determinism_distance_frames_and_composition(self):
        pk = self.pk
        before = pk.query()["parts"]
        revision = pk.revision
        a = pk.scatter_surface("deck", **self.params)
        b = pk.scatter_surface("deck", **self.params)
        self.assertEqual(a, b)
        self.assertNotEqual(a, pk.scatter_surface("deck", **dict(self.params, seed=43)))
        self.assertEqual(before, pk.query()["parts"])
        self.assertEqual(revision, pk.revision)
        self.assertAlmostEqual(a.area_m2, 4.5)
        self.assertEqual((a.requested, len(a), a.shortfall), (18, 18, 0))
        self.assertEqual({r.face for r in a}, {0, 1})
        self.assertTrue(
            all(math.dist(p.position, q.position) >= 0.25 for p, q in itertools.combinations(a, 2))
        )
        cs, sn = math.cos(math.pi / 12), math.sin(math.pi / 12)
        for r in a:
            x, y, z = r.position
            self.assertAlmostEqual((x - 3) * sn, (y - 1) * cs)
            self.assertLessEqual(abs(x - 3), 1.5 * cs)
            self.assertLessEqual(abs(z), 0.75)
            self.assertVec(rotate(r.rotation_xyzw, (0, 1, 0)), (-sn, cs, 0))
            self.assertTrue(0.8 <= r.scale <= 1.2)
            self.assertGreaterEqual(
                rotate(r.rotation_xyzw, (0, 0, 1))[2], math.cos(math.pi / 6) - 1e-12
            )
        glb = self.export(studs(pk))
        self.assertEqual(len(glb.nodes), 19)
        self.assertEqual(len(glb.doc["meshes"]), 2)
        for i, r in enumerate(a):
            node = glb.nodes["stud" if i == 0 else f"stud.i.{i}.stud"]
            self.assertVec(node["scale"], [r.scale] * 3)
            self.assertVec(node["translation"], r.position)
            self.assertVec(node["rotation"], r.rotation_xyzw)
        combo = Scene("Mixed")
        post = combo.box("post", 1).scale((1, 2, 3))
        self.assertIs(post.place_instances([PathPlacement(0, (0, 0, 0)), a.placements[0]]), post)
        placed = combo.to_dict()["instances"]["post.i.1"]["transform"]
        self.assertVec(placed["scale"], [n * a.placements[0].scale for n in (1, 2, 3)])

    def test_count_and_impossible_spacing_use_one_grid_and_finite_attempts(self):
        params = dict(self.params, count=10, min_distance=10, max_attempts=21)
        params.pop("density")
        result = self.pk.scatter_surface("deck", **params)
        self.assertEqual((result.attempts, len(result), result.shortfall), (21, 1, 9))
        plain = self.pk.scatter_surface("deck", count=4, align_normal=False)
        self.assertEqual(len(plain), 4)
        self.assertTrue(all(p.rotation_xyzw == (0, 0, 0, 1) for p in plain))
        self.assertEqual(len(self.pk.scatter_surface("deck", density=0.01)), 0)

    def test_unsupported_or_ambiguous_requests_leave_scene_intact(self):
        pk = self.pk
        before = pk.query()["parts"]
        with self.assertRaises(PolykeelError) as caught:
            pk.scatter_surface("deck", count=1, faces=Sel.faces.tag("grip").expect(1))
        self.assertEqual(caught.exception.native_code, "SELECTOR_GUARD_FAILED")
        for params in (
            {},
            dict(count=1, density=1),
            dict(count=0),
            dict(count=1, min_distance=-1),
            dict(count=1, faces=Sel.edges.hard()),
            dict(count=1, faces=Sel.faces.tag("none")),
            dict(count=1, max_attempts=0),
            dict(count=65537),
            dict(count=1, seed=-1),
            dict(count=1, scale=[2, 1]),
            dict(count=1, rotation_deg=[2, 1]),
        ):
            with self.subTest(params=params), self.assertRaises(PolykeelError):
                pk.scatter_surface("deck", **params)
        self.assertEqual(pk.query()["parts"], before)
