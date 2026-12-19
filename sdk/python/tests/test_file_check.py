"""Verify Keel v1 verdicts and byte counts independently of the compile manifest."""

from copy import deepcopy
import json
import struct
import subprocess
import sys

from glb_fixture import FileCase, ROOT

sys.path.insert(0, str(ROOT / "examples/file-check"))
sys.path.insert(0, str(ROOT / "examples/tiled-wall"))
from posts import posts
from wall import wall
from polykeel import PolykeelError, Scene, check_glb


class AuditTests(FileCase):
    def job(self, glb, status, params=None, **options):
        job = dict(
            interface_version=1,
            request_id="budget",
            inputs=dict(glb=glb),
            params=params or {},
            **options,
        )
        call = subprocess.run(
            [self.pk.exe_path, "check", "--request", "-", "--json"],
            input=json.dumps(job, default=str),
            capture_output=True,
            encoding="utf-8",
        )
        self.assertEqual(call.returncode, status, (call.stdout, call.stderr))
        self.assertEqual(len(call.stdout.splitlines()), 1)
        result = json.loads(call.stdout)
        self.assertEqual(result["request_id"], "budget")
        self.assertEqual(result["ok"], status in (0, 3))
        self.assertIs(result["passed"], {0: True, 3: False}.get(status))
        return result

    def test_stored_shared_placed_and_optional_report_on_failure(self):
        scene = posts()
        glb = self.export(scene)
        path = scene.save(self.out / "paired.json")
        before = path.read_bytes(), glb.path.read_bytes()
        good = check_glb(glb.path, scene=path, require_uv="uv0", budgets={"placed_triangles": 48})
        self.assertTrue(good["passed"], good)
        cost = good["result"]["cost"]
        self.assertEqual(
            cost,
            dict(
                placements=4,
                unique_meshes=1,
                stored_meshes=1,
                scene_vertices=32,
                placed_triangles=48,
                stored_triangles=12,
                unique_triangles=12,
                placed_vertices=96,
                stored_vertices=24,
                geometry_bytes=912,
                file_bytes=len(glb.data),
            ),
        )
        self.assertEqual(sum(v["byteLength"] for v in glb.doc["bufferViews"]), 912)
        self.assertEqual({p["id"] for p in good["result"]["largest_parts"]}, glb.nodes.keys())
        self.assertEqual(good["result"]["largest_meshes"][0]["placed_triangles"], 48)
        self.assertEqual(good["result"]["skipped_checks"]["floor_gap"], "no selected scene check")
        output = self.out / "details"
        bad = self.job(glb.path, 3, {"budgets": {"placed_triangles": 47}}, output_dir=output)
        (failure,) = bad["diagnostics"]
        self.assertEqual(
            (failure["code"], failure["actual"], failure["limit"]), ("BUDGET_EXCEEDED", 48, 47)
        )
        self.assertIn("post", failure["parts"])
        self.assertEqual(bad["artifacts"][0], {"kind": "audit", "path": "audit.json"})
        report = json.loads((output / "audit.json").read_bytes())
        self.assertFalse(report["passed"])
        self.assertEqual(len(report["parts"]), 4)
        manifest = (output / "keel_result.json").read_bytes()
        self.assertFalse(json.loads(manifest)["passed"])
        self.assertEqual(self.job(glb.path, 2, output_dir=output)["error"]["code"], "OUTPUT_EXISTS")
        self.assertEqual(manifest, (output / "keel_result.json").read_bytes())
        self.assertEqual(before, (path.read_bytes(), glb.path.read_bytes()))

    def test_open_intent_is_per_part_and_preview_does_not_count(self):
        scene = Scene("Strip")
        scene.plane("ribbon", [1, 2]).uv_project(output="preview")
        scene.plane("hole", [1, 2]).at(3, 0, 0)
        glb = self.export(scene)
        bad = check_glb(glb.path, allow_open="ribbon", require_uv="uv0")
        by_code = {d["code"]: d for d in bad["diagnostics"]}
        self.assertEqual(by_code["OPEN_BOUNDARY"]["parts"], ["hole"])
        self.assertEqual(by_code["OPEN_BOUNDARY"]["count"], 4)
        self.assertEqual(by_code["MISSING_UV"]["parts"], ["hole", "ribbon"])
        self.assertEqual(by_code["MISSING_UV"]["field"], "uv0")
        self.assertTrue(check_glb(glb.path, allow_open=["hole", "ribbon"])["passed"])
        with self.assertRaises(PolykeelError) as e:
            check_glb(glb.path, allow_open="typo")
        self.assertEqual(e.exception.code, "UNKNOWN_PART")

    def test_split_streams_and_material_groups_count_once(self):
        glb = self.export(wall())
        result = check_glb(glb.path, require_uv=["uv0"], allow_open=["short", "long"])
        self.assertTrue(result["passed"], result)
        cost = result["result"]["cost"]
        self.assertEqual((cost["stored_vertices"], cost["stored_triangles"]), (16, 8))
        self.assertEqual(cost["geometry_bytes"], 16 * 32 + 8 * 12)
        self.assertEqual(
            self.job(glb.path, 3, {"budgets": {"part_triangles": 3}})["diagnostics"][0]["count"], 2
        )

    def test_missing_companion_input_is_actionable(self):
        glb = self.export(posts())
        scene = posts().save(self.out / "posts.json")
        for key in ["checks", "scope", "reject_on"]:
            p = dict(checks=["solid"], scope="all", reject_on=["warning"])
            error = self.job(glb.path, 2, {key: p[key]})["error"]
            self.assertEqual((error["code"], error["field"]), ("MISSING_FIELD", "inputs.scene"))
        with self.assertRaises(PolykeelError) as missing:
            check_glb(glb.path, checks=["solid"])
        self.assertEqual(missing.exception.field, "inputs.scene")
        self.assertFalse(missing.exception.retryable)
        for detail in [dict(params=dict(budgets={})), dict(output_dir="report")]:
            job = dict(
                interface_version=1, request_id="bad", inputs=dict(scene=str(scene)), params={}
            )
            job.update(detail)
            reply = subprocess.run(
                [self.pk.exe_path, "check", "--request", "-", "--json"],
                input=json.dumps(job),
                capture_output=True,
                encoding="utf-8",
            )
            self.assertEqual(reply.returncode, 2)
            self.assertEqual(json.loads(reply.stdout)["error"]["field"], "inputs.glb")

    def test_reject_bad_streams_and_references_in_the_actual_file(self):
        glb = self.export(posts())
        (p,) = glb.primitives("post")
        a = p["attributes"]
        path = self.out / "broken.glb"
        for key, fmt, value, code in [
            ("POSITION", "<f", float("inf"), "INVALID_POSITION"),
            ("NORMAL", "<f", float("nan"), "INVALID_NORMAL"),
            ("TEXCOORD_0", "<f", float("nan"), "INVALID_UV"),
            ("indices", "<I", 100000, "INVALID_INDEX"),
            ("indices", "<I", glb.read(p["indices"])[1][0], "DEGENERATE_FACE"),
        ]:
            with self.subTest(key=key, code=code):
                data = bytearray(glb.data)
                struct.pack_into(fmt, data, glb.offset(a[key] if key in a else p[key]), value)
                path.write_bytes(data)
                result = self.job(path, 3)
                self.assertIn(code, {d["code"] for d in result["diagnostics"]})
                self.assertEqual(path.read_bytes(), data)
        data = glb.data.replace(b'"material":0', b'"material":9', 1)
        self.assertNotEqual(data, glb.data)
        path.write_bytes(data)
        self.assertEqual(self.job(path, 3)["diagnostics"][0]["code"], "INVALID_MATERIAL")
        path.write_bytes(data[:45])
        self.assertEqual(self.job(path, 1)["error"]["code"], "CHECK_INCOMPLETE")
        self.assertEqual(
            self.job(glb.path, 2, {"budgets": {"place_triangles": 47}})["error"]["field"],
            "params.budgets.place_triangles",
        )

    def test_unsupported_streams_cannot_pass_a_partial_geometry_budget(self):
        glb = self.export(posts())
        for kind in ["attribute", "targets"]:
            doc = deepcopy(glb.doc)
            p = doc["meshes"][0]["primitives"][0]
            if kind == "attribute":
                p["attributes"]["_EXTRA"] = p["attributes"]["NORMAL"]
            else:
                p["targets"] = [{"POSITION": p["attributes"]["POSITION"]}]
            path = glb.write_variant(self.out / f"{kind}.glb", doc)
            response = self.job(path, 1, dict(budgets={"geometry_bytes": 912}))
            self.assertEqual(response["error"]["code"], "CHECK_INCOMPLETE")
            self.assertEqual(response["error"]["field"], "inputs.glb")
            self.assertIn(kind, response["error"]["message"])
            self.assertFalse(response["result"])
        self.assertEqual(glb.path.read_bytes(), glb.data)

    def test_scene_checks_only_when_selected_and_verify_placement_ids(self):
        scene = posts()
        glb = self.export(scene)
        obj = scene.to_dict()
        obj["checks"] = dict(solid=dict(kind="topology", parts=["post"]))
        path = self.out / "verify.json"
        path.write_text(json.dumps(obj))
        good = check_glb(glb.path, scene=path, checks=["solid"])
        self.assertTrue(good["passed"], good)
        self.assertEqual(good["result"]["checks_run"], ["solid"])
        obj["instances"].pop(next(iter(obj["instances"])))
        path.write_text(json.dumps(obj))
        stale = check_glb(glb.path, scene=path)
        self.assertEqual(stale["diagnostics"][0]["code"], "SCENE_PART_MISMATCH")

    def test_unintended_hole_in_a_solid_and_all_cost_limits(self):
        scene = Scene("Drain")
        verts = [
            (0, 0, 0),
            (1, 0, 0),
            (1, 0, 1),
            (0, 0, 1),
            (0, 1, 0),
            (1, 1, 0),
            (1, 1, 1),
            (0, 1, 1),
        ]
        # Missing lid. A separate ribbon is open by design.
        scene.poly_build(
            "pipe", verts, [[0, 1, 2, 3], [0, 4, 5, 1], [1, 5, 6, 2], [2, 6, 7, 3], [3, 7, 4, 0]]
        )
        scene.plane("stripe", [1, 2]).at(4, 0, 0)
        glb = self.export(scene)
        result = check_glb(glb.path, allow_open="stripe")
        (issue,) = result["diagnostics"]
        self.assertEqual(
            (issue["code"], issue["parts"], issue["count"]), ("OPEN_BOUNDARY", ["pipe"], 4)
        )
        self.assertEqual(result["result"]["largest_parts"][0]["id"], "pipe")
        self.assertEqual(result["result"]["largest_meshes"][0]["example_part"], "pipe")
        solid = self.export(posts())
        limits = dict(
            part_triangles=12,
            unique_triangles=12,
            placed_triangles=48,
            stored_triangles=12,
            stored_vertices=24,
            placed_vertices=96,
            geometry_bytes=912,
            file_bytes=len(solid.data),
        )
        self.assertTrue(check_glb(solid.path, budgets=limits)["passed"])
        for key, value in limits.items():
            bad = check_glb(solid.path, budgets={key: value - 1})
            (finding,) = bad["diagnostics"]
            self.assertEqual(
                (finding["field"], finding["actual"], finding["limit"]), (key, value, value - 1)
            )
            self.assertEqual(finding["count"], 4 if key == "part_triangles" else 1)

    def test_geometry_bytes_follow_shared_storage_even_with_distinct_mesh_indices(self):
        glb = self.export(posts())
        doc = deepcopy(glb.doc)
        # Reuse bytes through a second view and accessor, but reference two glTF meshes.
        mesh = deepcopy(doc["meshes"][0])
        a = mesh["primitives"][0]["attributes"]
        entry = deepcopy(doc["accessors"][a["POSITION"]])
        doc["bufferViews"].append(deepcopy(doc["bufferViews"][entry["bufferView"]]))
        entry["bufferView"] = len(doc["bufferViews"]) - 1
        doc["accessors"].append(entry)
        a["POSITION"] = len(doc["accessors"]) - 1
        doc["meshes"].append(mesh)
        doc["nodes"][0]["mesh"] = 1
        path = glb.write_variant(self.out / "shared.glb", doc)
        result = check_glb(path, require_uv="uv0")
        self.assertTrue(result["passed"], result)
        cost = result["result"]["cost"]
        self.assertEqual(
            (
                cost["unique_triangles"],
                cost["placed_triangles"],
                cost["stored_triangles"],
                cost["stored_vertices"],
                cost["geometry_bytes"],
            ),
            (24, 48, 12, 24, 912),
        )

    def test_material_texture_chain_and_uv_binding(self):
        from test_tiling import tile_png

        (self.out / "tile.png").write_bytes(tile_png())
        glb = self.export(wall(albedo="tile.png"))
        opts = dict(require_uv="uv0", allow_open=["short", "long"])
        self.assertTrue(check_glb(glb.path, **opts)["passed"])
        for key, code in (
            ("index", "INVALID_TEXTURE"),
            ("texCoord", "INVALID_MATERIAL_UV"),
            ("source", "INVALID_TEXTURE"),
            ("bufferView", "INVALID_TEXTURE"),
        ):
            doc = deepcopy(glb.doc)
            mat = next(m for m in doc["materials"] if m["name"] == "brick")
            texture = mat["pbrMetallicRoughness"]["baseColorTexture"]
            owner = {"source": doc["textures"][0], "bufferView": doc["images"][0]}.get(key, texture)
            owner[key] = 1000
            path = glb.write_variant(self.out / "texture.glb", doc)
            result = check_glb(path, **opts)
            self.assertIn(code, {issue["code"] for issue in result["diagnostics"]}, key)
        self.assertEqual(glb.path.read_bytes(), glb.data)

    def test_selected_clearance_gap_and_coplanar_keep_all_ids_in_report(self):
        scene = Scene("Plaza")
        scene.box("floor", [13, 0.1, 2], min=[0, -0.1, 0])
        names = [f"tile{i}" for i in range(10)]
        for i, name in enumerate(names):
            scene.box(name, [0.8, 0.4, 0.8]).at(i, 0.2, 0)
        scene.box("tileB", [0.8, 0.4, 0.8]).at(0.3, 0.2, 0)
        glb = self.export(scene)
        doc = scene.to_dict()
        doc["checks"] = dict(
            gap=dict(kind="floor_gap", parts=names, floor="floor", max_gap=0.01),
            clear=dict(kind="clearance", part=names[0], obstacles=[names[1]], clearance=0.3),
            flat=dict(kind="exposed_coplanar", parts=[names[0], "tileB"]),
        )
        path = self.out / "scene.json"
        path.write_text(json.dumps(doc))
        output = self.out / "details"
        reply = check_glb(glb.path, scene=path, output_dir=output)
        self.assertFalse(reply["passed"])
        self.assertTrue(reply["truncated"])
        self.assertEqual(reply["diagnostics_total"], 3)
        self.assertEqual(set(reply["result"]["skipped_checks"]), {"budgets", "require_uv"})
        full = json.loads((output / "audit.json").read_bytes())
        self.assertEqual(set(full["checks_run"]), {"clear", "gap", "flat"})
        findings = {v["code"]: v for v in full["scene_diagnostics"]}
        self.assertEqual(set(findings), {"CLEARANCE_BLOCKED", "FLOOR_GAP", "EXPOSED_COPLANAR"})
        self.assertEqual(findings["FLOOR_GAP"]["parts"], names)
        selected = check_glb(glb.path, scene=path, checks=["gap"])
        self.assertEqual(selected["diagnostics"][0]["parts_total"], 10)
        self.assertEqual(
            set(selected["result"]["skipped_checks"]),
            {"budgets", "require_uv", "clearance", "exposed_coplanar"},
        )

    def test_costs_and_diagnostics_are_bounded_and_full_ids_are_available(self):
        scene = Scene("Repeated")
        scene.box("anchor", 1)
        for i in range(999):
            scene.instance(f"copy{i}", "anchor", (i + 1, 0, 0))
        glb = self.export(scene)
        dest = self.out / "many"
        bad = check_glb(glb.path, require_uv="uv0", output_dir=dest)
        self.assertLess(len(json.dumps(bad)), 2300)
        self.assertEqual(len(bad["result"]["largest_parts"]), 5)
        self.assertTrue(bad["truncated"])
        self.assertEqual(bad["diagnostics"][0]["parts_total"], 1000)
        info = json.loads((dest / "audit.json").read_bytes())
        self.assertEqual(len(info["findings"][0]["parts"]), 1000)
        self.assertEqual(info["cost"]["placed_triangles"], 12000)
        self.assertEqual(info["cost"]["stored_triangles"], 12)
