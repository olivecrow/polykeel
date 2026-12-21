"""Read-only visibility across settings, poses, and source revisions."""
import os
import unittest

from glb_fixture import FileCase
from test_asset_review import fixture, tetra
import polykeel as pk


class FaceVisibility(FileCase):
    def check_shell(self, backend):
        # The small four faces are behind the outer shell from every exterior view.
        model = fixture((.1, .1, .1), .1)
        self.pk.load_asset(model)
        settings = dict(backend=backend, preset="fast", resolution=129)
        self.assertIn("face_visibility", self.pk.describe()["capabilities"])
        self.pk.check_asset()  # component IDs appear once topology has been measured.
        before = self.pk.asset_faces(0, 7)
        def check(**overrides):
            return self.pk.check_asset(details=True, visibility={**settings, **overrides})
        exterior = check()
        self.assertEqual(exterior["candidate_faces"], [4, 5, 6, 7])
        self.assertEqual(exterior["visibility"]["face_flags"], [1]*4+[0]*4)
        self.assertEqual(exterior["visibility"]["backend"], backend)
        self.assertEqual(exterior["visibility"]["exterior_views"], 26)
        contained = check(containment=True)
        self.assertEqual(contained["candidate_faces"], [4, 5, 6, 7])
        self.assertEqual(contained["visibility"]["contained_unseen"], 4)
        self.assertEqual(contained["visibility"]["face_flags"], [1]*4+[8]*4)
        points = [[.25,.12,.12], [.08,.08,.08]]
        probes = check(points=points, exterior=False)
        self.assertEqual(probes["visibility"]["point_views"], 12)
        self.assertEqual(probes["visibility"]["exterior_seen"], 0)
        self.assertEqual(probes["candidate_faces"], [0,1,2,3])
        both = check(points=points)
        self.assertEqual(both["visibility"]["face_flags"], [1]*4+[2]*4)
        self.assertEqual(both["candidate_faces"], [])
        self.assertEqual(both["hidden_candidates"], 0)
        self.assertEqual(check(points=points, containment=True)["visibility"]["contained_unseen"], 0)
        mixed = self.pk.check_asset(details=True, visibility=dict(settings, points=points), hidden_candidates=True)
        self.assertEqual(mixed["visibility"]["face_flags"][4:], [6]*4)
        self.assertEqual(mixed["candidate_faces"], [])
        rays = self.pk.check_asset(details=True, hidden_candidates=True)
        self.assertNotIn("visibility", rays)
        self.assertTrue(set(range(4, 8)).issubset(rays["candidate_faces"]))
        shadow = self.pk.check_asset(details=True, visibility=settings, hidden_candidates=True)
        self.assertEqual(shadow["candidate_faces"], [4, 5, 6, 7])
        self.assertEqual(check(), exterior)
        self.assertNotIn("face_flags", self.pk.check_asset(visibility=settings)["visibility"])
        self.assertNotIn("candidate_faces", self.pk.check_asset(details=True))
        self.assertEqual(before, self.pk.asset_faces(0, 7))
        self.pk.load_asset(tetra())
        self.assertEqual(check()["visibility"]["face_flags"], [1]*4)

    def test_software(self):
        self.check_shell("cpu")
        self.assertFalse(self.pk.describe()["gpu_initialized"])

    @unittest.skipUnless(os.getenv("POLYKEEL_TEST_GPU"), "explicit GPU check")
    def test_gpu(self):
        self.check_shell("gpu")

    def test_partial_and_touching_faces_are_not_contained(self):
        for model in [fixture((.1, .1, .1), .85), fixture((.0005,.1,.1), .1)]:
            self.pk.load_asset(model)
            info = self.pk.check_asset(details=True, visibility=dict(backend="cpu", resolution=32,
                    exterior=False, points=[[2,2,2]], containment=True))
            self.assertFalse(info["visibility"]["face_flags"][4] & 8)

    def test_invalid_and_recovery(self):
        self.pk.load_asset(tetra())
        for invalid in [dict(exterior=False), dict(grid=5), dict(grid=0), dict(points=[[1,2]]),
                        dict(exterior=False,points=[[1,2,3]],grid=1),dict(resolution=31),
                        dict(resolution=2049),dict(points=[[0,0,0]]*129),dict(unknown=True),
                        dict(backend="invalid"), dict(preset="invalid")]:
            with self.assertRaises(pk.PolykeelError, msg=str(invalid)):
                self.pk.check_asset(visibility=invalid)
        for preset, views in [("fast",26), ("standard",98), ("precise",386)]:
            v = self.pk.check_asset(visibility=dict(preset=preset, resolution=32, backend="cpu"))
            self.assertEqual(v["visibility"]["exterior_views"], views)
            self.assertEqual(v["hidden_candidates"], 0)
