"""File, SDK and patch parity for the small editable mesh recipes."""
import json
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

SDK = Path(__file__).resolve().parents[1]
ROOT = SDK.parents[1]
EXAMPLES = ROOT / "examples/mesh-edits"
sys.path.insert(0, str(SDK))
sys.path.insert(0, str(EXAMPLES))
from polykeel import PolykeelError, PolykeelSession, Scene, Sel
from recipes import RECIPES, bend, bisect, bridge, grow, ribbon, strip


def read(name):
    return json.loads((EXAMPLES / name).read_bytes())


class MeshEdits(unittest.TestCase):
    def setUp(self):
        self.pk = self.enterContext(PolykeelSession())

    def test_recipes_reload_and_negative_patches_preserve_revision(self):
        pk = self.pk
        self.assertTrue({"curve_deform", "project_vertices", "grow_faces", "bridge_loops", "bisect"}
                        <= set(pk.describe()["capabilities"]))
        for recipe, triangles, failure in zip(
                RECIPES, [8, 6, 8, 28, 12],
                ["source interval", "missed vertex 4", "SelectorGuardFailed", "winding", "remove every face"]):
            with self.subTest(recipe=recipe.__name__):
                path = EXAMPLES / f"{recipe.__name__}.json"
                scene = recipe()
                self.assertEqual(scene.to_dict(), read(path.name))
                inline = pk.load_inline(scene)
                self.assertEqual(pk.build()["total_triangles"], triangles)
                expected = pk.query()["parts"]
                saved = path.read_bytes()
                self.assertEqual(pk.load_path(path)["input_hash"], inline["input_hash"])
                self.assertEqual(pk.query()["parts"], expected)
                revision = pk.revision
                invalid = read(f"{recipe.__name__}.fail.patch.json")
                invalid["base_revision"] = revision
                for dry_run in (True, False):
                    with self.assertRaisesRegex(PolykeelError, failure):
                        pk.patch(invalid, dry_run=dry_run)
                    self.assertEqual(pk.revision, revision)
                    self.assertEqual(pk.query()["parts"], expected)
                    self.assertEqual(path.read_bytes(), saved)

    def test_invalid_helpers_leave_builder_unchanged(self):
        scene = Scene("Invalid")
        p = strip(scene)
        before = scene.to_dict()
        line = [(0, 0, 0), (0, 0, 2)]
        invalid = [
            lambda: p.curve_deform(line, axis="z", source=(1, 1)),
            lambda: p.curve_deform(line, axis="right", source=(0, 2)),
            lambda: p.curve_deform([line[0], line[0]], axis="+Z", source=(0, 2)),
            lambda: p.project_vertices(Sel.faces.top(), "ground", direction="-Y", max_distance=1),
            lambda: p.project_vertices(Sel.vertices.tag("v"), p, direction="-Y", max_distance=1),
            lambda: p.project_vertices(Sel.vertices.tag("v"), "ground", direction=(0, 0, 0), max_distance=1),
            lambda: p.project_vertices(Sel.vertices.tag("v"), "ground", direction="-Y", max_distance=0),
            lambda: p.bridge_loops([0, 1, 2], [3, 4, 5, 6]),
            lambda: p.bridge_loops([0, 1, 2], [2, 3, 4]),
            lambda: p.bridge_loops([0, 1, 2], [3, 4, 5], offset=3),
            lambda: p.bisect((0, 0, 0), "x", space="view"),
            lambda: p.bisect((0, 0, 0), "x", space="local", cap_material="unused"),
            lambda: Sel.edges.boundary().grow(),
            lambda: Sel.faces.top().grow(-1),
            lambda: Sel.faces.top().grow(max_angle_deg=181),
            lambda: Sel.faces.top().expect(1).grow(),
            lambda: Sel.faces.top().grow() | Sel.faces.bottom(),
        ]
        for call in invalid:
            with self.assertRaises(ValueError):
                call()
            self.assertEqual(scene.to_dict(), before)

    def test_selector_growth_works_in_queries_and_patches(self):
        pk = self.pk
        pk.load_inline(grow())
        seed = Sel.faces.tag("start")
        for steps, n in [(0, 1), (1, 2), (None, 4)]:
            self.assertEqual(pk.select("strip", seed.grow(steps).expect(n))["count"], n)
        self.assertEqual(pk.select("strip", seed.grow(stop_at_material=True))["count"], 2)
        self.assertEqual(pk.select("strip", Sel.faces.material("accent"))["count"], 2)
        edit = pk.edit(pk.scene_id, pk.revision, "smooth_region").part("strip")
        edit.smooth_shading(35, selector=(seed & Sel.faces.top()).grow(1).expect(2))
        self.assertTrue(edit.commit(dry_run=True)["would_apply"])
        self.assertTrue(edit.commit()["applied"])

    def test_world_bounds_preserves_bounds_and_guards_empty_selections(self):
        scene = Scene("Panel_01")
        scene.plane("panel", [2, 2]).at(0, 3, 0)
        self.pk.load_inline(scene)
        lo, hi = [-2, 2, -2], [2, 4, 2]
        for domain in (Sel.vertices, Sel.edges, Sel.faces):
            self.assertEqual(domain.world_bounds(lo, hi).to_dict(),
                             domain.bounds(min=lo, max=hi).to_dict())
        selected = Sel.vertices.world_bounds(lo, hi).space("local").expect(4)
        self.assertEqual(self.pk.select("panel", selected)["count"], 4)
        empty = Sel.vertices.bounds([-2, -1, -2], [2, 1, 2])
        self.assertEqual(self.pk.select("panel", empty)["count"], 0)
        with self.assertRaisesRegex(PolykeelError, "SelectorGuardFailed"):
            self.pk.select("panel", empty.expect(4))

    def test_projection_summary_on_cold_warm_and_mixed_patch(self):
        pk = self.pk
        doc = ribbon().to_dict()
        modifier = doc["parts"]["band"].pop("modifiers")[0]
        pk.load_inline(doc)
        before = pk.query()["parts"]
        edit = pk.edit(pk.scene_id, pk.revision, "drape").part("band")
        edit.project_vertices(modifier["selector"], ["band", "ramp"], direction="-Y",
                              max_distance=3, normal_offset=.02, keep_on_miss=True)
        edit.smooth_shading()
        counts = {"projected": 4, "kept_on_miss": 1}
        preview = edit.commit(dry_run=True)
        self.assertEqual(preview["extensions"]["projection"], counts)
        self.assertEqual(pk.query()["parts"], before)
        result = edit.commit()
        self.assertEqual(result["extensions"]["projection"], counts)
        for _ in range(2):
            self.assertEqual(pk.build()["projection"], counts)
        self.assertEqual(pk.query("stats")["stats"]["projection"], counts)
        # The same source mesh is used for every instance. Count a single edit.
        doc = ribbon().to_dict()
        doc["instances"] = {"copy": {"part": "band", "transform": {"translation": [8, 0, 0]}}}
        pk.load_inline(doc)
        self.assertEqual(pk.build()["projection"], counts)

    def test_bend_and_bridge_stack_edits_match_saved_scenes(self):
        pk = self.pk
        for recipe, part in [(bend, "strip"), (bridge, "shell")]:
            doc = recipe().to_dict()
            pk.load_inline(doc)
            expected = pk.query()["parts"]
            fields = doc["parts"][part]["modifiers"].pop()
            kind = fields.pop("kind")
            pk.load_inline(doc)
            before = pk.query()["parts"]
            edit = pk.edit(pk.scene_id, pk.revision, "add_" + kind).part(part)
            getattr(edit, kind)(**fields)
            self.assertTrue(edit.commit(dry_run=True)["would_apply"])
            self.assertEqual(pk.query()["parts"], before)
            self.assertTrue(edit.commit()["applied"])
            self.assertEqual(pk.query()["parts"], expected)
        self.assertEqual(pk.select("shell", Sel.edges.boundary())["count"], 0)
        self.assertEqual(pk.select("shell", Sel.faces.tag("join") & Sel.faces.material("side"))["count"], 8)

    def test_cap_selection_preview_and_external_binding(self):
        pk = self.pk
        pk.load_inline(bisect())
        before = pk.query()["parts"]
        self.assertEqual(pk.select("block", Sel.faces.tag("sawn") & Sel.faces.material("cut"))["count"], 1)
        self.assertEqual(pk.select("block", Sel.edges.cut_boundary("sawn"))["count"], 4)
        edit = pk.edit(pk.scene_id, pk.revision, "open").part("block")
        edit.bisect([0, .5, 0], "+Y", space="world", keep="negative")
        self.assertTrue(edit.commit(dry_run=True)["would_apply"])
        self.assertEqual(pk.query()["parts"], before)
        self.assertEqual(pk.select("block", Sel.edges.boundary())["count"], 0)
        self.assertTrue(edit.commit()["applied"])
        self.assertEqual(pk.select("block", Sel.edges.boundary())["count"], 4)
        pk.load_path(ROOT / "examples/door/bound.json")
        before = pk.query()["parts"]
        cut = pk.edit(pk.scene_id, pk.revision, "stale").part("door")
        cut.bisect([0, 0, 0], "x", space="local", cap=True)
        for dry in (True, False):
            with self.assertRaises(PolykeelError) as err:
                cut.commit(dry_run=dry)
            self.assertEqual(err.exception.data["code"], "UV_REBIND_REQUIRED")
            self.assertEqual(pk.query()["parts"], before)

    def test_keel_file_preview_commit_reload_and_miss_counts(self):
        exe = self.pk.exe_path
        folder = Path(self.enterContext(TemporaryDirectory(dir=SDK / "tests")))

        def run(op, job, code):
            p = subprocess.run([exe, op, "--request", "-", "--json"], text=True, capture_output=True,
                               input=json.dumps(job), cwd=EXAMPLES)
            self.assertEqual(p.returncode, code, p.stdout + p.stderr)
            self.assertEqual(len(p.stdout.splitlines()), 1)
            return json.loads(p.stdout)

        original = (EXAMPLES / "bisect.json").read_bytes()
        preview = read("preview.json")
        result = run("patch", preview, 0)["result"]
        self.assertTrue(result["would_apply"])
        self.assertFalse(result["applied"])
        self.assertEqual(list(folder.iterdir()), [])
        output = folder / "quarter"
        preview.update(dry_run=False, output_dir=str(output))
        preview["params"]["scene_sha256"] = result["scene_sha256"]
        self.assertTrue(run("patch", preview, 0)["result"]["applied"])
        self.pk.load_path(output / "scene.json")
        part = self.pk.query()["parts"][0]
        self.assertEqual(part["bounds"], {"min": [.5, 0, 0], "max": [1, .5, 1]})
        self.assertEqual((EXAMPLES / "bisect.json").read_bytes(), original)

        job = dict(interface_version=1, request_id="ribbon", inputs={"scene": "ribbon.json"}, params={})
        counts = {"projected": 4, "kept_on_miss": 1}
        self.assertEqual(run("build", job, 0)["result"]["projection"], counts)
        patch = read("ribbon.fail.patch.json")
        patch["ops"][0].update(path="normal_offset", value=.03)
        path = folder / "raise.patch.json"
        path.write_text(json.dumps(patch), encoding="utf-8")
        job["inputs"]["patch"] = str(path)
        job["dry_run"] = True
        self.assertEqual(run("patch", job, 0)["result"]["projection"], counts)
        job["inputs"]["patch"] = "ribbon.fail.patch.json"
        job.update(dry_run=False, output_dir=str(folder / "rejected"))
        self.assertEqual(run("patch", job, 2)["error"]["code"], "ATTACHMENT_UNRESOLVED")
        self.assertFalse((folder / "rejected").exists())


if __name__ == "__main__":
    unittest.main()
