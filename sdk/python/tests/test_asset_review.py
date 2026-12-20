"""Static QA solids. Check seams and contacts. No production maps or assets."""
from copy import deepcopy
import json
import struct
import subprocess
from unittest.mock import patch

from glb_fixture import FileCase, ROOT
import polykeel as pk


def tetra(origin=(0, 0, 0), size=1):
    xyz = [origin] + [tuple(n + size * (a == k) for k, n in enumerate(origin))
                      for a in range(3)]
    return dict(positions=xyz, triangles=[[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]])


def fixture(offset=(.2, .2, .2), size=1, distinct=False):
    a, b = tetra(), tetra(offset, size)
    a["positions"] += b["positions"]
    a["triangles"] += [[i + 4 for i in t] for t in b["triangles"]]
    a["surfaces"] = [dict(first=0, triangles=4, part="base", group="socket", material_index=7),
                     dict(first=4, triangles=4, part="pin" if distinct else "base",
                          group="pin end", pivot=offset, material_index=15)]
    return a


class AssetReview(FileCase):
    def review(self, model, **options):
        self.pk.load_asset(model)
        return self.pk.check_asset(details=True, **options)

    def test_capabilities_and_old_same_version_diagnostic(self):
        cli = pk.describe(require="check_asset")
        stdio = self.pk.describe()
        self.assertEqual(cli["version"], pk.__version__)
        self.assertEqual(cli["sdk_revision"], pk.SDK_REVISION)
        self.assertEqual(stdio["sdk_revision"], cli["sdk_revision"])
        self.assertIn("check_asset", stdio["capabilities"])
        self.assertFalse(stdio["gpu_initialized"])
        with self.assertRaisesRegex(pk.CompatibilityError, "missing unknown_feature"):
            pk.describe(require="unknown_feature")
        for mock in ("no-json", json.dumps(dict(cli, sdk_revision=0))):
            with patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, mock)):
                with self.assertRaisesRegex(pk.CompatibilityError, r"old.exe.*refresh"):
                    pk.describe("old.exe")
                with self.assertRaisesRegex(pk.CompatibilityError, r"old.exe.*refresh"):
                    pk.check_asset("test.obj", exe_path="old.exe")
        with patch.object(pk.PolykeelSession, "describe", return_value=dict(stdio, sdk_revision=None)):
            with self.assertRaisesRegex(pk.CompatibilityError, r"sdk_revision None"):
                with pk.PolykeelSession():
                    self.fail("incompatible session opened")

        with patch.object(pk.PolykeelSession, "describe", return_value=dict(stdio, capabilities=[])):
            with self.assertRaisesRegex(pk.CompatibilityError, r"missing check_asset"):
                with pk.PolykeelSession():
                    self.fail("incomplete session opened")

    def test_packaged_pair_and_published_guide_contract(self):
        info = pk.describe()
        guide = (ROOT/"AGENT.md").read_text(encoding="utf8")
        for name in (pk.__version__, "check_asset", "inspect_asset", "sdk_revision",
                     f"SDK revision {chr(96)}{pk.SDK_REVISION}{chr(96)}"):
            self.assertIn(name, guide)
        self.assertTrue((ROOT/info["asset"]["guide"]).is_file())
        source = ROOT/"examples"/"asset-review"
        req = json.loads((source/"check.json").read_bytes())
        reply = json.loads(subprocess.check_output(
            [self.pk.exe_path, "check", "--request", source/"check.json", "--json"]))
        self.assertTrue(reply["passed"])
        self.assertEqual(reply["result"]["contacts"], dict(allowed=3, unexpected=0))
        for op in ("check", "inspect"):
            spec = json.loads(subprocess.check_output(
                [self.pk.exe_path, "describe", op, "--schema", "--json"]))
            self.assertEqual(spec["sdk_revision"], pk.SDK_REVISION)
            self.assertIn("asset", spec["request_schema"]["properties"]["inputs"]["properties"])
            if op == "check":
                options = spec["result_schema"]["oneOf"]
                self.assertTrue(any(reply["result"].keys() <= v["properties"].keys()
                                    for v in options))
        self.assertFalse(pk.check_asset(source/req["inputs"]["asset"])["passed"])
        with patch.object(pk, "__file__", str(self.out/"sdk"/"python"/"polykeel.py")):
            with self.assertRaisesRegex(FileNotFoundError, "exe_path"):
                pk.describe()
            packaged = self.out/self.pk.exe_path.name
            packaged.touch()
            self.assertEqual(pk._executable(), packaged)

    def test_inline_cli_and_stdio_keep_exact_double_precision(self):
        origin = (.7215400323407826, .22876222127045265, .9452706955539223)
        a = dict(tetra(origin), pivot=origin, uvs=[origin[1:]]*4)
        self.assertTrue(pk.check_asset(a, output_dir=self.out/"inline")["passed"])
        cli = json.loads((self.out/"inline/review.json").read_bytes())
        self.assertEqual(cli, self.review(a))
        path = self.out/"decimals.json"
        path.write_text(json.dumps(a))
        self.assertEqual(cli, self.review(path))
        first = self.pk.asset_faces(0)[0]
        self.assertEqual(first["positions"][0], list(origin))
        self.assertEqual(first["pivot"], list(origin))
        self.assertEqual(first["uv"]["uv0"][0], list(origin[1:]))
        for bad in [dict(a, triangles=[[0, 1, 4]]), dict(a, indices=a["triangles"]),
                    dict(a, extra=1), dict(a, positions="no-file")]:
            with self.assertRaises(pk.PolykeelError):
                pk.check_asset(bad)

    def test_closed_disjoint_components_and_unintended_split(self):
        model = fixture((2, 2, 2))
        strict = self.review(model)
        self.assertFalse(strict["passed"])
        self.assertEqual(strict["counts"], {"DISCONNECTED": 1})
        self.assertEqual(strict["closed_components"], 2)
        self.assertTrue(self.pk.check_asset(expected_components=2)["passed"])
        self.assertTrue(self.pk.check_asset(expected_components=[["pin end"], ["socket"]])["passed"])
        wrong = self.pk.check_asset(expected_components=[["pin end", "socket"], []])
        self.assertIn("COMPONENT_MISMATCH", wrong["counts"])
        # An extra fragment remains an error even when assembly mode is used.
        model["positions"] += tetra((-3, 0, 2))["positions"]
        model["triangles"] += [[i+8 for i in t] for t in tetra()["triangles"]]
        model["surfaces"][-1]["triangles"] += 4
        self.assertIn("DISCONNECTED", self.review(model, expected_components=2)["counts"])
        self.assertFalse(self.pk.check_asset(expected_components=[["pin end"], ["socket"]])["passed"])

    def test_joint_is_local_and_cannot_hide_missing_or_unexpected_contacts(self):
        rule = {"groups": ["pin end", "socket"], "required": True,
                "bounds": {"min": [0, 0, 0], "max": [1, 1, 1]}}
        for separate in (False, True):
            opts = {} if separate else dict(expected_components=2)
            bad = self.review(fixture(distinct=separate), **opts)
            self.assertEqual(bad["counts"], {"PENETRATION": 3})
            self.assertEqual(len(bad["contact_pairs"]), 1)
            witness = bad["contact_pairs"][0]["example"]
            self.assertEqual({f["component"] for f in witness["faces"]}, {0, 1})
            self.assertAlmostEqual(sum(witness["position"]), 1)
            ok = self.pk.check_asset(allowed_contacts=[rule], **opts)
            self.assertTrue(ok["passed"], ok)
            self.assertEqual(ok["contacts"], dict(allowed=3, unexpected=0))
            local = dict(rule, bounds=dict(min=[0, 0, 0], max=[.25, .5, .5]))
            # All midpoints would fit this small box along x=.2, but the
            # segment's endpoints escape it along y or z.
            tight = self.pk.check_asset(allowed_contacts=[local], **opts)
            self.assertEqual(tight["contacts"], dict(allowed=0, unexpected=3))
            local["bounds"]["max"] = [.25, .65, .65]
            partial = self.pk.check_asset(allowed_contacts=[local], **opts)
            self.assertEqual(partial["contacts"], dict(allowed=1, unexpected=2))
            self.assertFalse(partial["passed"])
            if separate:
                pair = dict(parts=["base", "pin"], components=[0, 1])
                self.assertTrue(self.pk.check_asset(allowed_contacts=[pair])["passed"])
                other = dict(pair, groups=["pin end", "socket"])
                self.assertFalse(self.pk.check_asset(allowed_contacts=[other])["passed"])
        missing = self.review(fixture((2, 0, 0)), expected_components=2, allowed_contacts=[rule])
        self.assertIn("MISSING_CONTACT", missing["counts"])
        for joint in ({}, {"parts": ["base", "base"]}, {"groups": ["pin end", "typo"]}):
            with self.assertRaises(pk.PolykeelError):
                self.pk.check_asset(allowed_contacts=[joint])

    def test_occlusion_is_evidence_only_and_containment_is_not_a_surface_joint(self):
        a = self.review(fixture((.1, .1, .1), .1), expected_components=2,
                        allowed_contacts=[dict(components=[0, 1])], hidden_candidates=True)
        self.assertIn("INTERIOR_OVERLAP", a["counts"])
        self.assertTrue({4, 5, 6, 7} <= set(a["candidate_faces"]))
        b = self.pk.check_asset(expected_components=2,
                                allowed_contacts=[dict(components=[0, 1], kind="interior")])
        self.assertTrue(b["passed"])
        self.assertEqual(a["cost"], b["cost"])
        self.assertNotIn("hidden_candidates", b)
        self.assertEqual(self.pk.asset_faces(7)[0]["indices"], [6, 4, 7])

    def test_exact_seam_join_is_opt_in_and_preserves_the_source(self):
        t = tetra()
        pos = [t["positions"][v] for tri in t["triangles"] for v in tri]
        model = dict(positions=pos, indices=[list(range(k, k+3)) for k in range(0, 12, 3)],
                     surfaces=[dict(first=0, triangles=2, group="body", material_index=2),
                               dict(first=2, triangles=2, group="body", material_index=3)])
        strict = self.review(model)
        self.assertIn("OPEN_BOUNDARY", strict["counts"])
        original = self.pk.asset_faces(0, 2, 3)
        q = self.review(dict(model, join_seams=True))
        self.assertTrue(q["passed"], q["counts"])
        self.assertEqual(q["cost"]["groups"], 1)
        self.assertEqual(q["cost"]["materials"], 2)
        self.assertEqual(q["part_costs"]["asset"]["topology_positions"], 4)
        self.assertEqual(q["cost"]["positions"], 12)
        self.assertEqual(q["cost"]["split_overhead"], 8)
        for a, b in zip(original, self.pk.asset_faces(0, 2, 3)):
            a.pop("component")
            b.pop("component")
            self.assertEqual(a, b)
        # Tiny gaps still count, and never merge across part boundaries.
        model["surfaces"][0]["part"] = "other"
        self.assertIn("OPEN_BOUNDARY", self.review(dict(model, join_seams=True))["counts"])
        pos[0] = (1e-11, 0, 0)
        self.assertIn("OPEN_BOUNDARY", self.review(dict(model, join_seams=True, surfaces=[]))["counts"])

    def test_axis_aligned_boxes_separate_near_flush_and_inside(self):
        for shift, passed, codes in [
            (1.0005, True, set()),
            (1.00001, True, {"Z_FIGHTING"}),
            (1., False, {"COPLANAR_OVERLAP"}),
            (.999999, False, {"COPLANAR_OVERLAP", "Z_FIGHTING", "INTERIOR_OVERLAP"}),
            (.9, False, {"COPLANAR_OVERLAP", "INTERIOR_OVERLAP"}),
            (0, False, {"DUPLICATE_FACE", "COPLANAR_OVERLAP", "INTERIOR_OVERLAP"}),
        ]:
            with self.subTest(shift=shift):
                scene = pk.Scene("Aligned")
                scene.box("a", (1, 2, 3))
                scene.box("b", (1, 2, 3)).at(shift, 0, 0)
                q = self.review(self.export(scene).path)
                self.assertEqual(q["passed"], passed)
                self.assertEqual(set(q["counts"]), codes)
                if shift == 1.00001:
                    self.assertFalse(self.pk.check_asset(z_fighting_distance=1e-6)["counts"])
                    self.assertEqual(self.pk.check_asset(details=True), q)

    def test_broken_triangles_and_normals(self):
        mutations = [
            ("OPEN_BOUNDARY", lambda m: m["triangles"].pop()),
            ("INCONSISTENT_WINDING", lambda m: m["triangles"][0].reverse()),
            ("INVERTED_SHELL", lambda m: [t.reverse() for t in m["triangles"]]),
            ("DUPLICATE_FACE", lambda m: m["triangles"].append([2, 0, 1])),
            ("NON_MANIFOLD", lambda m: m["triangles"].append([2, 0, 1])),
            ("DEGENERATE_FACE", lambda m: m["triangles"].append([0, 0, 1])),
            ("REVERSED_NORMAL", lambda m: m.update(normals=[[0, 0, 1]]*4)),
            ("INVALID_NORMAL", lambda m: m.update(normals=[[0, 0, 0]]*4)),
        ]
        for code, mutate in mutations:
            with self.subTest(code=code):
                m = tetra()
                mutate(m)
                r = self.review(m)
                self.assertFalse(r["passed"])
                item = next(row for row in r["findings"] if row["code"] == code)
                self.assertGreater(item["count"], 0)
                self.assertIn("face", item["examples"][0]["faces"][0])
                self.assertEqual(len(item["examples"][0]["position"]), 3)
        self.assertTrue(self.review(tetra())["passed"])
        self.assertEqual(self.pk.check_asset(require_uv=True, require_normals=True)["counts"],
                         {"MISSING_UV": 12, "MISSING_NORMAL": 12})

    def test_coplanar_area_not_shared_edges_and_small_gaps(self):
        p = [[0, 0, 0], [1, 0, 0], [0, 1, 0]]
        flat = dict(positions=p + [[1, 1, 0]], triangles=[[0, 1, 2], [2, 1, 3]])
        self.assertEqual(self.review(flat)["counts"], {"OPEN_BOUNDARY": 4})
        for gap, code in ((0, "COPLANAR_OVERLAP"), (1e-5, "Z_FIGHTING"), (.2, None)):
            m = dict(positions=p+[[x+.1, y+.1, gap] for x,y,_ in p],
                     triangles=[[0, 1, 2], [3, 4, 5]])
            d = self.review(m, expected_components=2)
            self.assertEqual(d["counts"].get("COPLANAR_OVERLAP", 0), int(code=="COPLANAR_OVERLAP"))
            self.assertEqual(d["counts"].get("Z_FIGHTING", 0), int(code=="Z_FIGHTING"))
            if gap:
                self.assertNotIn("Z_FIGHTING", self.pk.check_asset(z_fighting_distance=0)["counts"])
        fan = dict(positions=flat["positions"] + [[.5, .5, 0]],
                   triangles=[[0,1,4], [1,3,4], [3,2,4], [2,0,4]])
        self.assertEqual(self.review(fan)["cost"]["redundant_triangles"], 2)

    def test_obj_preserves_labels_indices_and_invalid_attributes(self):
        source = self.out / "raw.obj"
        raw = ("o raw part\nv 1 2 3\nv 2 2 3\nv 1 3 3\nv 1 2 4\nvt .25 .5\nvt 1 1\n"
               "vn 0 0 -1\nvn 0 -1 0\nvn 0 0 0\nusemtl wet gold\ng top rim\n"
               "f 1/1/1 3/2/1 2/2/1\ng side\nusemtl wood\n"
               "f -4/2/2 -3/2/2 -1/2/2\nf 2/1/3 3/1/3 4/2/3\nf 3 1 4\nf 1 1 2\n")
        source.write_bytes(raw.encode())
        d = self.review(source)
        self.assertEqual(d["counts"]["INVALID_NORMAL"], 3)
        self.assertIn("DEGENERATE_FACE", d["counts"])
        a, b = self.pk.asset_faces(0,1)
        self.assertEqual(a["indices"], [0,2,1])
        self.assertEqual(b["indices"], [0,1,3])
        self.assertEqual(a["positions"][0], [1,2,3])
        self.assertEqual(a["uv"]["uv0"][0], [.25,.5])
        self.assertEqual(a["attribute_indices"], [[0,0],[1,0],[1,0]])
        self.assertEqual(b["normals"][0], [0,-1,0])
        self.assertEqual([a["part"], a["group"], a["material"]], ["raw part","top rim","wet gold"])
        self.assertEqual(b["material_index"], 1)
        self.assertEqual(source.read_bytes(), raw.encode())

    def test_buffers_corner_attributes_and_read_only_session(self):
        a = fixture((2, 0, 0))
        a["corner_uvs"] = [[i/24, 0] for i in range(24)]
        r = self.review(a, expected_components=2, require_uv=True)
        self.assertEqual(r["cost"]["split_vertices"], 24)
        self.assertEqual(self.pk.asset_faces(4)[0]["pivot"], [2, 0, 0])
        for key, fmt in [("positions", "<3d"), ("triangles", "<3I")]:
            (self.out/key).write_bytes(b"".join(struct.pack(fmt,*v) for v in a[key]))
            a[key] = key
        manifest = self.out/"indexed.json"
        manifest.write_text(json.dumps(a))
        out = self.out/"report"
        bad = pk.check_asset(manifest, output_dir=out)
        self.assertFalse(bad["passed"])
        full = json.loads((out/"review.json").read_bytes())
        self.assertEqual(full["group_costs"], r["group_costs"])
        self.assertEqual(self.review(manifest, expected_components=2), r)
        for invalid in [dict(tetra(), triangles=[[1,2,40]]),
                        dict(tetra(), surfaces=[dict(first=1,triangles=3)]),
                        dict(tetra(), normals=[[1,0,0]])]:
            with self.assertRaises(pk.PolykeelError):
                self.pk.load_asset(invalid)
        with self.assertRaises(pk.PolykeelError):
            self.pk.load_inline(pk.Scene("nope"), replace=False)
        self.assertTrue(self.pk.check_asset(expected_components=2)["passed"])
        self.pk.load_mesh(tetra()["positions"], tetra()["triangles"])
        with self.assertRaises(pk.PolykeelError):
            self.pk.check_asset()

    def test_glb_seams_pivot_material_and_reflected_world_space(self):
        scene = pk.Scene("G")
        scene.box("item", 1).uv_project().at(2, 3, 4)
        glb = self.export(scene)
        doc = deepcopy(glb.doc)
        node = doc["nodes"][0]
        node["scale"] = [-1, 1, 1]
        del node["extras"]
        node["name"] = "Imported Item"
        for p in doc["meshes"][0]["primitives"]:
            del p["extras"]
        source = glb.write_variant(self.out/"external.glb",doc)
        q = self.review(source, require_uv=True, require_normals=True)
        self.assertTrue(q["passed"], q["counts"])
        self.assertEqual((q["cost"]["edges"],q["cost"]["split_vertices"]),(18,24))
        self.assertEqual(q["surfaces"][0]["part"], "Imported Item")
        self.assertEqual(q["surfaces"][0]["pivot"], node["translation"])
        self.assertEqual(q["surfaces"][0]["material_index"], 0)
        faces = self.pk.asset_faces(*range(12))
        for i, (_,point,n,uv) in enumerate(glb.corners("item")):
            face = faces[i//3]
            self.assertVec(face["positions"][i%3], [4-point[0],*point[1:]])
            self.assertVec(face["normals"][i%3], [-n[0],*n[1:]])
            self.assertVec(face["uv"]["uv0"][i%3], uv["uv0"])
