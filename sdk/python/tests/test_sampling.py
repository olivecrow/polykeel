"""Adaptive sampling feeds the existing polygon, sweep and loft kernels."""
import math
from glb_fixture import FileCase
from polykeel import Geo, Profile, Scene, Section, adaptive_curve, pixel_tolerance


class Sampling(FileCase):
    def check_export(self, scene, count=1):
        glb = self.export(scene)
        self.pk.load_asset(glb.path)
        q = self.pk.check_asset()
        self.assertTrue(q["passed"], q["counts"])
        self.assertEqual(q["components"], count)
        self.assertEqual(q["closed_components"], count)
        return q["cost"]

    def test_unequal_sections_and_endpoint(self):
        sections = [(Profile.circle(.05, 7), 0), (Profile.circle(.08, 24), .055),
                    (Profile.circle(.072, 12), .08)]
        for preserve, count in [(False, 140), (True, 82)]:
            scene = Scene("Rings")
            scene.loft("band", sections, preserve_samples=preserve)
            cost = self.check_export(scene)
            self.assertEqual(cost["triangles"], count)
            self.assertEqual(cost["topology_positions"], 43 if preserve else 72)
        scene = Scene("Tip")
        scene.loft("tip", [Section(Profile.circle(.04, 7)), Section.pole(0, 0, .1)],
                   preserve_samples=True)
        self.assertEqual(self.check_export(scene)["triangles"], 12)

    def test_quarter_samples_pixel_scale_and_budget(self):
        self.assertAlmostEqual(pixel_tolerance(1, 90, 1000), .001)
        def wave(t):
            return (.2*t, .008*math.sin(4*math.pi*t), .03)
        coarse = adaptive_curve(wave, segments=2, tolerance=.001)
        fine = adaptive_curve(wave, segments=2, tolerance=.00025)
        self.assertGreater(len(fine), len(coarse))
        self.assertGreater(len(coarse), 3)
        self.assertEqual([fine[0], fine[-1]], [wave(0), wave(1)])
        circle = adaptive_curve(lambda t: (math.cos(t*math.tau), math.sin(t*math.tau)),
                                closed=True, tolerance=.01)
        self.assertNotEqual(circle[0], circle[-1])
        self.assertLessEqual(max(1-math.hypot((x+u)/2, (y+v)/2)
                                 for (x,y),(u,v) in zip(circle, circle[1:]+circle[:1])), .01)
        with self.assertRaises(ValueError):
            adaptive_curve(wave, closed=True)
        with self.assertRaisesRegex(ValueError, "max_segments"):
            adaptive_curve(wave, max_segments=4, tolerance=1e-6)
        with self.assertRaises(ValueError):
            pixel_tolerance(0, 90, 100)
        scene = Scene("Mixed")
        scene.sweep("arc", Profile.rect(.003, .008), fine)
        scene.lathe("cap", [(.017, 0), (.022, .01), (.012, .023)], segments=24).at(.02, .1, 0)
        scene.box("repeat", .01).radial_instances(6, center=[-.12, .12, 0], radius=.045, axis="z")
        scene.poly_build("manual", [[0,0,0],[.01,0,0],[0,.01,0],[0,0,.01]],
                         [[0,2,1],[0,1,3],[1,2,3],[2,0,3]]).at(0, -.1, 0)
        self.check_export(scene, count=9)

    def test_adaptive_patch_stitches_across_levels_and_solidifies(self):
        def hill(x, y):
            return .004 * math.exp(-((x-.018)**2+y*y)/.0001)
        def relief(**options):
            return Geo.relief((.12, .08), hill, tolerance=.0001, subdivisions=(6, 4), **options)
        field = relief()
        pts, faces = field.params["vertices"], field.params["faces"]
        self.assertEqual(len(pts), len(set(pts)))
        self.assertTrue(48 < len(faces) < 48*4**4)
        self.assertLess(sum(x < -.02 for x, _, _ in pts), sum(x > .02 for x, _, _ in pts))
        scene = Scene("Patch")
        scene.part("raised", field.solidify(.0007, offset=-1)).smooth()
        self.assertEqual(self.check_export(scene)["topology_positions"], len(pts)*2)
        with self.assertRaisesRegex(ValueError, "max_triangles"):
            relief(max_triangles=48)
        with self.assertRaisesRegex(ValueError, "max_depth"):
            relief(max_depth=0)
        flat = Geo.relief((1, 1), lambda x, y: x, subdivisions=(2, 3))
        self.assertEqual(len(flat.params["faces"]), 12)
