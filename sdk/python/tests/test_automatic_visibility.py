"""Automatic placement is bounded, deterministic and strictly read-only."""
import json
import os
import unittest

from glb_fixture import FileCase
from test_asset_review import fixture, tetra
import polykeel as pk


def rooms(count=1):
    # Each room has a separate exterior and inward-facing inner surface.
    verts, faces = [], []
    for i in range(count):
        for inside in (False, True):
            offset = len(verts)
            for k in range(8):
                v = [(-1, 1)[k >> axis & 1] * (.8 if inside else 1) for axis in range(3)]
                v[0] += i * 2.3
                verts.append(v)
            for a, b, c, d in [(0, 2, 3, 1), (4, 5, 7, 6), (0, 1, 5, 4),
                               (2, 6, 7, 3), (0, 4, 6, 2), (1, 3, 7, 5)]:
                for face in [[a, b, c], [a, c, d]]:
                    faces.append([offset + x for x in (face[::-1] if inside else face)])
    return dict(positions=verts, triangles=faces)


class AutomaticVisibility(FileCase):
    def test_one_call_and_source_order(self):
        self.assertIn("automatic_visibility", self.pk.describe()["capabilities"])
        path = self.out / "two rooms.json"
        path.write_text(json.dumps(rooms(2)), encoding="utf-8")
        original = path.read_bytes()
        data = pk.review_hidden_faces(path, "fast")
        self.assertEqual(path.read_bytes(), original)
        self.assertEqual(data["candidate_faces"], [])
        v = data["visibility"]
        self.assertEqual(v["face_flags"], ([1] * 12 + [2] * 12) * 2)
        a = v["sampling"]["auto_points"]
        self.assertEqual(a["spaces"], 2)
        self.assertLessEqual(len(a["points"]), 8)
        self.assertEqual({p[0] < 1 for p in a["points"][:2]}, {False, True})
        for x, y, z in a["points"]:
            self.assertLess(max(min(abs(x), abs(x - 2.3)), abs(y), abs(z)), .8)
        self.assertEqual(v["point_views"], 6 * len(a["points"]))

    def test_more_rooms_than_fast_budget(self):
        mesh = rooms(9)
        for k, v in enumerate(mesh["positions"]):
            room = k // 16
            v[0] -= 2.3 * (room - room % 3)
            v[2] += 2.3 * (room // 3)
        self.pk.load_asset(mesh)
        data = self.pk.review_hidden_faces("fast")
        auto = data["visibility"]["sampling"]["auto_points"]
        self.assertEqual(auto["spaces"], 9)
        self.assertTrue(auto["capped"])
        self.assertFalse(auto["search_limited"])
        self.assertEqual(len(auto["points"]), 8)
        visited = {(round(x / 2.3), round(z / 2.3)) for x, _, z in auto["points"]}
        self.assertEqual(len(visited), 8)
        unseen = [i for i in range(9) if (i % 3, i // 3) not in visited]
        self.assertEqual(data["candidate_faces"], list(range(24 * unseen[0] + 12, 24 * unseen[0] + 24)))

    def test_solid_and_flat_fall_back_to_exterior(self):
        box = rooms()
        box["triangles"] = box["triangles"][:12]
        box["positions"] = box["positions"][:8]
        for mesh in [tetra(), box, fixture((.1, .1, .1), .1),
                     dict(positions=[[0, 0, 0], [1, 0, 0], [0, 1, 0]], triangles=[[0, 1, 2]])]:
            self.pk.load_asset(mesh)
            d = self.pk.review_hidden_faces("fast")
            self.assertEqual(d["visibility"]["sampling"]["auto_points"]["points"], [])
            self.assertEqual(d["visibility"]["point_views"], 0)
            self.assertEqual(d["visibility"]["exterior_views"], 26)
            if len(mesh["triangles"]) == 8:
                self.assertEqual(d["candidate_faces"], [4, 5, 6, 7])
                self.assertEqual(d["visibility"]["contained_unseen"], 4)

    def test_exclusive_settings_and_recovery(self):
        self.pk.load_asset(tetra())
        for precision in ["", "medium", 42, True, None]:
            with self.assertRaises(ValueError):
                self.pk.review_hidden_faces(precision)
        for bad in [dict(precision=None), dict(precision="bad"), dict(precision=3),
                    dict(precision="fast", preset="fast"), dict(precision="fast", points=[]),
                    dict(precision="standard", grid=2), dict(precision="fast", exterior=False)]:
            with self.assertRaises(pk.PolykeelError, msg=bad):
                self.pk.check_asset(visibility=bad)
        ok = self.pk.check_asset(details=True, visibility=dict(precision="fast"), hidden_candidates=True)
        self.assertEqual(ok["visibility"]["selection"], "intersection")
        self.assertEqual(ok["candidate_faces"], [])
        self.assertNotIn("sampling", self.pk.check_asset(visibility={})["visibility"])

    @unittest.skipUnless(os.getenv("POLYKEEL_TEST_GPU"), "high resolution integration")
    def test_prefix_and_interleaved_manual_settings(self):
        self.pk.load_asset(rooms())
        self.pk.check_asset()  # Populate component IDs before comparing the query records.
        before = self.pk.asset_faces(0, 23)
        prior = []
        for level, limit in [("fast", 8), ("standard", 28), ("precise", 48)]:
            result = self.pk.review_hidden_faces(level)
            s = result["visibility"]["sampling"]
            self.assertEqual(s["precision"], level)
            points = s["auto_points"]["points"]
            self.assertGreater(len(points), 0)
            self.assertLessEqual(len(points), limit)
            self.assertEqual(points[:len(prior)], prior)
            self.assertEqual(result["candidate_faces"], [])
            prior = points
            manual = self.pk.check_asset(details=True, visibility=dict(preset="fast"))
            self.assertEqual(manual["candidate_faces"], list(range(12, 24)))
            self.assertNotIn("sampling", manual["visibility"])
            self.assertEqual(result, self.pk.review_hidden_faces(level))
        self.assertEqual(self.pk.review_hidden_faces()["visibility"]["sampling"]["precision"], "standard")
        self.assertEqual(self.pk.asset_faces(0, 23), before)
