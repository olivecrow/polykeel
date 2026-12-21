"""Distance sampling, placement transactions and real CLI/GLB round trips."""
from bisect import bisect_left
from itertools import accumulate, pairwise
import json
import math
from pathlib import Path
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

SDK = Path(__file__).resolve().parents[1]
ROOT = SDK.parents[1]
sys.path.insert(0, str(SDK))
sys.path.insert(0, str(ROOT / "examples/path-fence"))
from polykeel import PathPlacement, PolykeelError, PolykeelSession, Scene
from fence import fence, post_positions


PATH = [(0, 0, 0), (1, 0, 0), (1, 0, 4)]
SQUARE = [(0, 0, 0), (1, 0, 0), (1, 0, 1), (0, 0, 1)]
BEZIER = dict(kind="cubic_bezier", points=[(0, 0, 0), (0, 0, 5), (5, 0, 5), (5, 0, 0)])


def rotate(q, v):
    x, y, z, w = q
    a, b, c = v
    i, j, k = 2*(y*c - z*b), 2*(z*a - x*c), 2*(x*b - y*a)
    return a + w*i + y*k - z*j, b + w*j + z*i - x*k, c + w*k + x*j - y*i


def reference(path, steps):
    """Uniform refinement in Bernstein or cubic Hermite form, independent of Rust."""
    points = path["points"]
    if path["kind"] == "cubic_bezier":
        def at(t):
            s = 1 - t
            return tuple(s**3*a + 3*s*s*t*b + 3*s*t*t*c + t**3*d for a, b, c, d in zip(*points))
        samples = [at(i / steps) for i in range(steps+1)]
    else:
        closed, tension = path.get("closed", False), path.get("tension", 0)
        slopes = []
        for i, p in enumerate(points):
            prev = points[i-1] if i or closed else p
            after = points[(i+1) % len(points)] if i+1 < len(points) or closed else p
            weight = (1-tension) * (.5 if closed or 0 < i < len(points)-1 else 1)
            slopes.append(tuple(weight*(b-a) for a, b in zip(prev, after)))
        samples = [points[0]]
        for i in range(len(points) if closed else len(points)-1):
            j = (i+1) % len(points)
            for k in range(1, steps+1):
                t = k / steps
                h = t*t*(3-2*t)
                samples.append(tuple((1-h)*a + h*b + t*(1-t)**2*u + t*t*(t-1)*v
                                     for a, b, u, v in zip(points[i], points[j], slopes[i], slopes[j])))
    return samples, list(accumulate((math.dist(a, b) for a, b in pairwise(samples)), initial=0.))


def point_at(samples, lengths, distance):
    i = min(len(samples)-1, max(1, bisect_left(lengths, distance)))
    f = (distance-lengths[i-1]) / (lengths[i]-lengths[i-1])
    return tuple(a + (b-a)*f for a, b in zip(samples[i-1], samples[i]))


def projected_distance(samples, lengths, position, target):
    """Project onto the refined chords around the target, including either side of a knot."""
    start = max(1, bisect_left(lengths, target - .01))
    end = min(len(samples), bisect_left(lengths, target + .01) + 1)
    best = (math.inf, None)
    for i in range(start, end):
        a, b = samples[i-1], samples[i]
        size = lengths[i] - lengths[i-1]
        d = sum((x-y)*(z-y) for x, y, z in zip(position, a, b)) / size
        along = min(size, max(0., d))
        nearest = tuple(x + (y-x)*along/size for x, y in zip(a, b))
        best = min(best, (math.dist(nearest, position), lengths[i-1]+along))
    return best[1]


class PathTests(unittest.TestCase):
    def setUp(self):
        self.pk = self.enterContext(PolykeelSession())
        self.out = Path(self.enterContext(TemporaryDirectory(dir=SDK / "tests")))

    def test_fence_save_reload_and_export(self):
        pk = self.pk
        self.assertIn("sample_path", pk.describe()["capabilities"])
        records = post_positions(pk)
        self.assertEqual([p.distance for p in records], [0, 1.5, 3, 4.5])
        expected = [(0, 0, 0), (1, 0, .5), (1, 0, 2), (1, 0, 3.5)]
        self.assertEqual([p.position for p in records], expected)
        scene = fence(records)
        self.assertEqual(scene.to_dict(), fence(post_positions(pk)).to_dict())
        self.assertEqual(list(scene.to_dict()["instances"]), [f"post.i.{i}" for i in range(1, 4)])
        path = scene.save(self.out / "fence.json")
        self.assertEqual(json.loads(path.read_bytes()), scene.to_dict())
        fixture = ROOT / "examples/path-fence/scene.json"
        self.assertEqual(json.loads(fixture.read_bytes()), scene.to_dict())
        inline = pk.load_inline(scene)
        before = pk.query()["parts"]
        self.assertEqual(pk.build()["total_triangles"], 48)
        self.assertEqual(pk.load_path(path)["input_hash"], inline["input_hash"])
        self.assertEqual(pk.build()["total_triangles"], 48)
        self.assertEqual(pk.query()["parts"], before)
        self.assertEqual([p["id"] for p in before], ["post"] + [f"post/post.i.{i}" for i in range(1, 4)])
        export = pk.compile(self.out, base_name="fence")
        data = Path(export["geometry_path"]).read_bytes()
        length, = struct.unpack_from("<I", data, 12)
        glb = json.loads(data[20:20+length])
        self.assertEqual(len(glb["meshes"]), 1)
        self.assertEqual(len(glb["nodes"]), 4)
        nodes = {n["extras"]["part_id"]: n for n in glb["nodes"]}
        for i, position in enumerate(expected):
            node = nodes[f"post.i.{i}.post" if i else "post"]
            self.assertEqual(node["mesh"], 0)
            self.assertEqual(tuple(node["translation"]), position)
            self.assertEqual(node["scale"], [1, 1, 1])
            heading = rotate(node["rotation"], (0, 0, 1))
            self.assertLess(math.dist(heading, (0, 0, 1) if i else (1, 0, 0)), 1e-6)

    def test_count_closed_endpoints_and_local_filter(self):
        sample = self.pk.sample_path
        self.assertEqual([p.distance for p in sample(PATH, count=3)], [0, 2.5, 5])
        self.assertEqual(len(sample(PATH, spacing=1)), 6)
        self.assertEqual(len(sample(PATH, count=1)), 1)
        square = sample(SQUARE, closed=True, count=4)
        self.assertEqual([p.position for p in square], SQUARE)
        self.assertEqual(square, sample(SQUARE + SQUARE[:1], closed=True, spacing=1))
        self.assertEqual(len(sample(SQUARE, closed=True, spacing=1.5)), 3)
        filtered = fence(p for p in square if p.distance % 2 == 0)
        self.pk.load_inline(filtered)
        self.assertEqual(self.pk.build()["total_triangles"], 24)
        closed = dict(kind="cubic_bezier", points=[*BEZIER["points"][:3], (0, 0, 0)])
        ring = sample(closed, closed=True, count=9, orientation="tangent")
        self.assertEqual(len({p.position for p in ring}), 9)

    def test_keep_rotation_scale_and_legacy_along_path(self):
        scene = Scene("Assembly")
        source = scene.box("p", 1).rot_deg(10, 20, 30).scale([.5, 1, 2])
        rotation = scene.to_dict()["parts"]["p"]["transform"]["rotation_xyzw"]
        self.assertIs(source.place_instances(self.pk.sample_path(PATH, count=3)), source)
        scene.box("old", 1).rot_deg(10, 20, 30)
        scene.relation("move", "along_path", part="old", path=dict(kind="polyline", points=PATH), t=.5)
        self.pk.load_inline(scene)
        poses = {p["id"]: p["transform"] for p in self.pk.query()["parts"]}
        self.assertEqual(len(poses), 4)
        self.assertEqual(poses["old"]["translation"], [1, 0, 0])
        self.assertEqual(poses["p/p.i.1"]["translation"], [1, 0, 1.5])
        for key, pose in poses.items():
            self.assertLess(math.dist(rotation, pose["rotation"]), 1e-12)
            if key != "old":
                self.assertEqual(pose["scale"], [.5, 1, 2])

    def test_legacy_closed_catmull_still_uses_sampled_parameter(self):
        path = dict(kind="catmull_rom", points=SQUARE, closed=True, tension=.25)
        scene = Scene("Legacy")
        scene.box("p", 1).rot_deg(0, 15, 0)
        scene.relation("move", "along_path", part="p", path=path, t=1/128)
        self.pk.load_inline(scene)
        p, = self.pk.query()["parts"]
        # The first of 128 steps is halfway along the first of 48 legacy chords.
        points, _ = reference(path, 12)
        expected = [(a+b)/2 for a, b in zip(points[0], points[1])]
        self.assertLess(math.dist(p["transform"]["translation"], expected), 1e-12)
        source = scene.to_dict()["parts"]["p"]["transform"]
        self.assertLess(math.dist(p["transform"]["rotation"], source["rotation_xyzw"]), 1e-12)

    def test_signed_forward_axes_and_slope(self):
        slope = [(0, 0, 0), (0, 3, 4)]
        for name, axis in zip("XYZ", [(1, 0, 0), (0, 1, 0), (0, 0, 1)]):
            for sign in [1, -1]:
                forward = ("+" if sign > 0 else "-") + name
                local = tuple(v*sign for v in axis)
                for mode in ["tangent", "upright"]:
                    if name == "Y" and mode == "upright":
                        continue
                    p, = self.pk.sample_path(slope, count=1, orientation=mode, forward=forward)
                    expected = (0, .6, .8) if mode == "tangent" else (0, 0, 1)
                    self.assertLess(math.dist(rotate(p.rotation_xyzw, local), expected), 1e-10)
        joint = self.pk.sample_path(PATH, spacing=1, orientation="tangent")[1]
        self.assertLess(math.dist(rotate(joint.rotation_xyzw, (0, 0, 1)),
                                  (math.sqrt(.5), 0, math.sqrt(.5))), 1e-12)

    def test_ten_metre_curves(self):
        controls = [(0, 0, 0), (1.5, .7, 2), (4, -.3, 2.2), (5, .5, -.5), (6, 1, 0)]
        for fixture in (BEZIER, dict(kind="catmull_rom", points=PATH),
                        dict(kind="catmull_rom", points=controls, tension=.35),
                        dict(kind="catmull_rom", points=SQUARE, closed=True, tension=.2)):
            factor = 10 / reference(fixture, 4096)[1][-1]
            path = dict(fixture, points=[tuple(x*factor for x in p) for p in fixture["points"]])
            samples, lengths = reference(path, 16384)
            self.assertAlmostEqual(lengths[-1], 10, delta=1e-6)
            for params in [dict(count=41), dict(spacing=.37)]:
                posts = self.pk.sample_path(path, orientation="tangent", **params)
                self.assertEqual(len(posts), 41 if "count" in params else 28)
                step = params.get("spacing", lengths[-1]/(41 if path.get("closed") else 40))
                for i, p in enumerate(posts):
                    target = i*step
                    expected = point_at(samples, lengths, target)
                    self.assertLess(math.dist(p.position, expected), .0005)
                    self.assertAlmostEqual(p.distance, target, delta=.0005)
                    self.assertAlmostEqual(projected_distance(samples, lengths, p.position, target),
                                           target, delta=.0005)

    def test_invalid_sampling_preserves_loaded_scene(self):
        pk = self.pk
        pk.load_inline(fence(post_positions(pk)))
        before = pk.query()
        status = pk.status()
        for params in [dict(), dict(spacing=0), dict(spacing=-2), dict(count=0), dict(count=True),
                       dict(count=2.5), dict(count=1, spacing=.2), dict(count=65537),
                       dict(count=1, orientation="sideways"), dict(count=1, forward="R"),
                       dict(count=1, orientation="upright", forward="Y"),
                       dict(count=2, tolerance=0)]:
            with self.subTest(params=params), self.assertRaises(PolykeelError) as caught:
                pk.sample_path(PATH, **params)
            self.assertEqual(caught.exception.code, -32602)
        for path in [[], [PATH[0], PATH[0]], dict(BEZIER, points=PATH),
                     dict(kind="catmull_rom", points=SQUARE, tension=-.1),
                     dict(kind="catmull_rom", points=SQUARE, closed=False), BEZIER]:
            with self.assertRaises(PolykeelError):
                pk.sample_path(path, count=2, closed=True)
        with self.assertRaises(PolykeelError) as caught:
            pk.sample_path([PATH[0], PATH[1], PATH[0]], count=3, orientation="tangent")
        self.assertEqual(caught.exception.data["code"], "SWEEP_DEGENERATE_TANGENT")
        self.assertIn("segment 1", caught.exception.data["message"])
        with self.assertRaises(PolykeelError) as caught:
            pk.sample_path(BEZIER, count=10, tolerance=1e-10)
        self.assertEqual(caught.exception.data["code"], "RESOURCE_BUDGET_EXCEEDED")
        self.assertIn("tolerance", str(caught.exception))
        with self.assertRaises(ValueError):
            pk.sample_path(PATH, spacing=math.nan)
        self.assertEqual(pk.status(), status)
        self.assertEqual(pk.query(), before)

    def test_consumer_is_atomic_even_on_late_failure(self):
        scene = Scene("Fence")
        post = scene.box("post", 1).at(8, 9, 10).rot_deg(0, 30, 0)
        records = post_positions(self.pk)
        before = scene.to_dict()
        with self.assertRaises(TypeError):
            post.place_instances([*records, None])
        with self.assertRaises(ValueError):
            post.place_instances([])
        with self.assertRaises(ValueError):
            post.place_instances(PathPlacement(i, [i, 0, 0], [0, 0, 0, i]) for i in [1, 2])
        self.assertEqual(before, scene.to_dict())
        scene.box("spare", 1).instance_at([5, 0, 0], id="post.i.3")
        before = scene.to_dict()
        with self.assertRaisesRegex(ValueError, "post.i.3"):
            post.place_instances(records)
        self.assertEqual(before, scene.to_dict())
        post.instance_at([2, 0, 0])
        self.assertIn("post.i.1", scene.to_dict()["instances"])
        before = scene.to_dict()
        with self.assertRaisesRegex(ValueError, "already has instances"):
            post.place_instances(records)
        self.assertEqual(before, scene.to_dict())

    def test_conflicting_export_ids_and_relations_are_rejected_before_editing(self):
        records = post_positions(self.pk)
        for conflict in ("part", "instance", "move", "align"):
            scene = Scene("Fence")
            post = scene.box("post", 1)
            if conflict == "part":
                scene.box("post.i.3.post", 1)
            elif conflict == "instance":
                scene.box("i.3.post", 1).instance_at([2, 0, 0], id="post")
            elif conflict == "move":
                scene.relation("move", "along_path", part="post", t=.5,
                               path=dict(kind="polyline", points=PATH))
            else:
                post.anchor("origin", [0, 0, 0]).aligned_with(scene.box("other", 1), source_anchor="origin")
            before = scene.to_dict()
            with self.subTest(conflict=conflict), self.assertRaises(ValueError):
                post.place_instances(records)
            self.assertEqual(before, scene.to_dict())

    def test_thousand_placements_have_bounded_build_replies(self):
        pk = self.pk
        sizes = []
        for n in [4, 1000]:
            records = pk.sample_path(PATH, count=n, orientation="upright")
            self.assertEqual(len(records), n)
            scene = fence(records)
            path = scene.save(self.out / f"fence-{n}.json")
            pk.load_path(path)
            self.assertEqual(len(pk.query()["parts"]), n)
            job = dict(interface_version=1, request_id="size", inputs=dict(scene=str(path)), params={})
            output = subprocess.check_output([pk.exe_path, "build", "--request", "-", "--json"],
                                             input=json.dumps(job).encode())
            self.assertEqual(len(output.splitlines()), 1)
            reply = json.loads(output)
            self.assertEqual(reply["result"], dict(parts=n, vertices=8*n, triangles=12*n, revision=1))
            self.assertEqual(reply["diagnostics"], [])
            self.assertNotIn(b"post.i.", output)
            native = subprocess.check_output([pk.exe_path, "build", path])
            self.assertEqual(json.loads(native)["total_triangles"], 12*n)
            self.assertNotIn(b"post.i.", native)
            sizes.append((len(output), len(native)))
        for small, large in zip(*sizes):
            self.assertLess(large, 400)
            self.assertLess(abs(large-small), 32)
