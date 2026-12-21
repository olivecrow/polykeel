"""Sampling evidence is read-only and never overrides an observed triangle."""
import os
import unittest

from glb_fixture import FileCase
from test_asset_review import fixture, tetra
import polykeel as pk


class VisibilitySampling(FileCase):
    def run_sampling(self, backend):
        self.assertIn("visibility_sampling", self.pk.describe()["capabilities"])
        self.pk.load_asset(fixture((.1, .1, .1), .1))
        self.pk.check_asset()
        before = self.pk.asset_faces(0, 7)

        def run(**params):
            return self.pk.check_asset(details=True, visibility=dict(
                backend=backend, preset="fast", resolution=65, containment=True, **params))

        old = run()
        exterior = run(tiles=dict(divisions=2, refine=3, resolution=96), projection="both", detail_rays=True)
        self.assertEqual(old["candidate_faces"], [4, 5, 6, 7])
        self.assertEqual(exterior["candidate_faces"], old["candidate_faces"])
        v = exterior["visibility"]
        self.assertEqual(v["face_flags"], [1]*4 + [8]*4)
        s = v["sampling"]
        self.assertEqual(s["tiles"]["face_views"], 24)
        self.assertEqual(s["tiles"]["resolution"], 96)
        self.assertEqual(s["tiles"]["edge_corner_views"], 32)
        self.assertEqual(v["exterior_views"], 108 + s["groups"]["refine"]["views"])
        self.assertEqual(s["face_sources"][4:], [0]*4)
        self.assertTrue(all(x & 13 == 13 for x in s["face_sources"][:4]))
        self.assertEqual(v["backend"], backend)
        params = dict(projection="both", tiles={}, auto_points=dict(
            seeds=[[.31, .13, .13], [.311, .131, .131]], divisions=32, limit=8))
        full = run(**params)
        v = full["visibility"]
        gen = v["sampling"]["auto_points"]
        self.assertGreater(gen["reachable"], len(gen["points"]))
        self.assertEqual(len(gen["points"]), 8)
        self.assertFalse(gen["touches_boundary"])
        self.assertTrue(gen["capped"])
        self.assertTrue(all(sum(x) < 1 and min(x) > 0 for x in gen["points"]))
        self.assertEqual(full["candidate_faces"], [])
        self.assertEqual(v["point_views"], 48)
        self.assertTrue(all(x & 32 for x in v["sampling"]["face_sources"][4:]))
        self.assertEqual(v["contained_unseen"], 0)
        self.assertEqual(sum(x["added"] for x in v["sampling"]["groups"].values()), v["seen"])
        self.assertEqual(run(**params), full)
        mixed = self.pk.check_asset(details=True, hidden_candidates=True,
                                    visibility=dict(backend=backend, resolution=65, **params))
        self.assertEqual(mixed["candidate_faces"], [])
        self.assertTrue(all(x & 6 == 6 for x in mixed["visibility"]["face_flags"][4:]))
        probes = run(exterior=False, auto_points=params["auto_points"])
        self.assertEqual(probes["candidate_faces"], [0, 1, 2, 3])
        self.assertEqual(probes["visibility"]["exterior_views"], 0)
        orbit = run(exterior=False, orbits=[dict(target=[.12, .12, .12],
                    distance_m=.09, angles=[[0, 0], [90, 0], [0, 90]])])
        self.assertEqual(orbit["visibility"]["point_views"], 3)
        self.assertEqual(orbit["visibility"]["point_seen"], 1)
        eyes = orbit["visibility"]["sampling"]["orbit_eyes"]
        for actual, expected in zip(eyes, [[.12,.12,.21],[.21,.12,.12],[.12,.21,.12]]):
            for a, e in zip(actual, expected):
                self.assertAlmostEqual(a, e)
        self.assertEqual(run(), old)
        self.assertEqual(before, self.pk.asset_faces(0, 7))

    def test_cpu(self):
        self.run_sampling("cpu")
        self.assertFalse(self.pk.describe()["gpu_initialized"])

    @unittest.skipUnless(os.getenv("POLYKEEL_TEST_GPU"), "explicit GPU check")
    def test_gpu(self):
        self.run_sampling("gpu")

    @unittest.skipUnless(os.getenv("POLYKEEL_TEST_GPU"), "explicit GPU check")
    def test_precise_also_samples_standard_pixel_centers(self):
        self.pk.load_asset(fixture((.1, .1, .1), .1))
        settings = dict(backend="gpu", tiles={}, points=[[.31,.13,.13]],
                        auto_points=dict(seeds=[[.31,.13,.13]],limit=1))
        def run(preset):
            return self.pk.check_asset(details=True, visibility=dict(settings, preset=preset))["visibility"]
        a,b = run("standard"),run("precise")
        self.assertEqual(b["sampling"]["tiles"]["standard_views"], 98 + 12)
        self.assertEqual(b["point_views"], 24)
        self.assertEqual(a["sampling"]["tiles"]["resolution"], 2048)
        for x,y in zip(a["sampling"]["face_sources"],b["sampling"]["face_sources"]):
            self.assertEqual(x & y, x)

    def test_tiny_triangle_positive_witness(self):
        self.pk.load_asset(dict(positions=[
            [0,0,0], [1,0,0], [0,1,0],
            [.117,.339,.05], [.1172,.339,.05], [.117,.3392,.05]],
            triangles=[[0,1,2],[3,4,5]]))
        args = dict(backend="cpu", grid=1, resolution=32)
        plain = self.pk.check_asset(details=True, visibility=args)
        self.assertIn(1, plain["candidate_faces"])
        refined = self.pk.check_asset(details=True, visibility=dict(args, detail_rays=True))
        self.assertEqual(refined["candidate_faces"], [])
        self.assertEqual(refined["visibility"]["sampling"]["face_sources"][1], 128)
        self.assertEqual(refined["visibility"]["face_flags"][1], 1)

    def test_bounds_and_recovery(self):
        self.pk.load_asset(tetra())
        seed = [[.3,.15,.1]]
        orbit = dict(target=[0,0,0], distance_m=1, angles=[[0,0]])
        for params in [dict(projection="wrong"), dict(fov_degrees=121), dict(fov_degrees=14),
                dict(exterior=False, tiles={}), dict(tiles=dict(divisions=13)),
                dict(tiles=dict(refine=49)), dict(tiles=dict(resolution=2049)), dict(tiles=dict(size_m=.001)),
                dict(tiles=dict(size_m=.3, divisions=3)), dict(tiles=dict(offset_m=.001)),
                dict(auto_points=dict(seeds=[])), dict(auto_points=dict(seeds=[[0,0,0]])),
                dict(auto_points=dict(seeds=seed,limit=0)), dict(auto_points=dict(seeds=[[2,2,2]])),
                dict(auto_points=dict(seeds=seed,divisions=129)),
                dict(auto_points=dict(seeds=seed,voxel_m=.00001)),
                dict(auto_points=dict(seeds=seed,spacing_m=0)),
                dict(auto_points=dict(seeds=seed,limit=128),points=seed),
                dict(orbits=[dict(orbit,distance_m=-1)]), dict(orbits=[dict(orbit,angles=[[0,91]])]),
                dict(orbits=[orbit]*129), dict(orbits=[dict(orbit,angles=[])])]:
            with self.assertRaises(pk.PolykeelError, msg=str(params)):
                self.pk.check_asset(visibility=dict(backend="cpu",resolution=32,**params))
        settings=dict(backend="cpu",resolution=32,tiles=dict(size_m=.45,offset_m=.22,edges=False),
                      auto_points=dict(seeds=seed,voxel_m=.02,spacing_m=.3,limit=4))
        report = self.pk.check_asset(visibility=settings)["visibility"]["sampling"]
        self.assertEqual(report["tiles"]["divisions"], [5]*3)
        self.assertEqual(report["tiles"]["edge_corner_views"], 0)
        self.assertNotIn("face_sources", report)
        self.assertEqual(report["auto_points"]["divisions"], [50]*3)
