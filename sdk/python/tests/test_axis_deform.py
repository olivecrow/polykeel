import math
import sys
from glb_fixture import FileCase, ROOT

sys.path.insert(0, str(ROOT / "examples/world-details"))
from details import bar, canopy, column, fin, PIVOT
from polykeel import PolykeelError, Scene, check_glb


class DeformTests(FileCase):
    def test_three_cross_sections_survive_glb(self):
        for recipe, name, expected in [
            (canopy, "elbow", 68),
            (column, "column", 12),
            (fin, "fin", 68),
        ]:
            glb = self.export(recipe())
            rows = list(glb.corners(name))
            self.assertEqual(len(rows), 3 * expected)
            self.assertTrue(check_glb(glb.path, require_uv="uv0")["passed"])
            points = {p for _, p, _, _ in rows}
            for _, _, n, _ in rows:
                self.assertAlmostEqual(math.hypot(*n), 1)
            for sign in [-1, 1]:
                for depth in [-1, 1]:
                    x, z = sign * 0.1, depth * 0.05
                    if name == "elbow":
                        end = (1.25, 1 - x, z)
                    elif name == "column":
                        end = (0.25 + x / 2, 2, z / 2)
                    else:
                        end = (0.25 + z, 2, -x)
                    self.assertLess(min(math.dist(p, end) for p in points), 1e-6)

    def test_identity_and_rejected_edits_are_atomic(self):
        scene = Scene("Identity")
        p = bar(scene, "post")
        original = list(self.export(scene).corners("post"))
        frame = dict(axis="y", interval=(0, 2), pivot=PIVOT)
        p.taper(1, **frame).twist(0, **frame).bend(0, toward="x", **frame)
        self.assertEqual(list(self.export(scene).corners("post")), original)
        before = scene.to_dict()
        for invalid in (
            lambda: p.taper(-1, **frame),
            lambda: p.twist(3, axis="x", interval=(1, 1)),
            lambda: p.bend(5, toward="-y", **frame),
        ):
            with self.assertRaises(ValueError):
                invalid()
            self.assertEqual(scene.to_dict(), before)
        revision = self.pk.revision
        with self.assertRaisesRegex(PolykeelError, "folds"):
            self.pk.edit("Identity", revision, "fold").part("post").bend(
                90, axis="y", toward="x", interval=(0, 0.01), pivot=PIVOT
            ).commit(dry_run=True)
        self.assertEqual(revision, self.pk.revision)
