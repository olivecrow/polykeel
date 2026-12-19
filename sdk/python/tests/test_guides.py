"""Exercise the checked-in English examples with a fresh working directory."""

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys

from glb_fixture import FileCase, Glb, ROOT, SDK


def blocks(path, lang):
    return re.findall(
        r"^```" + lang + r"\n(.*?)\n```",
        (ROOT / path).read_text(encoding="utf-8"),
        flags=re.MULTILINE | re.DOTALL,
    )


class Guides(FileCase):
    def run_local(self, args, code=0):
        env = dict(
            os.environ,
            PYTHONPATH=str(SDK),
            PYTHONDONTWRITEBYTECODE="1",
            PATH=str(Path(self.pk.exe_path).parent) + os.pathsep + os.environ["PATH"],
        )
        p = subprocess.run(args, cwd=self.out, env=env, capture_output=True, encoding="utf-8")
        self.assertEqual(p.returncode, code, (args, p.stdout, p.stderr))
        return p.stdout

    def test_markdown_python_and_glb_examples(self):
        shutil.copytree(
            ROOT / "examples",
            self.out / "examples",
            ignore=shutil.ignore_patterns("__pycache__", ".polykeel"),
        )
        for recipe, folder in [
            ("tiled-wall/wall", "wall"),
            ("file-check/posts", "posts"),
            ("world-details/details", "details"),
        ]:
            script = [sys.executable, "-B", f"examples/{recipe}.py"]
            self.assertIn("output", self.run_local([*script, "--help"]))
            self.run_local(script, code=2)
            self.run_local([*script, f"out/{folder}"])
            self.run_local([*script, f"out/{folder}"], code=2)
        wall = [sys.executable, "-B", "examples/tiled-wall/wall.py", "out/textured", "tile.png"]
        self.run_local(wall, code=2)
        self.assertFalse((self.out / "out/textured").exists())
        from test_tiling import tile_png

        (self.out / "tile.png").write_bytes(tile_png())
        self.run_local(wall)
        (exported,) = (self.out / "out/textured").glob("*/*.glb")
        self.assertTrue(Glb(exported).doc["images"])
        reply = json.loads(
            self.run_local(
                [self.pk.exe_path, "check", "--request", "out/posts/budget.json", "--json"], code=3
            )
        )
        self.assertEqual(reply["diagnostics"][0]["code"], "BUDGET_EXCEEDED")
        self.assertEqual(reply["result"]["cost"]["placed_triangles"], 48)
        for guide in [
            "docs/agent-use.md",
            "docs/operations.md",
            "examples/path-fence/README.md",
            "examples/door/README.md",
            "examples/tiled-wall/README.md",
            "examples/file-check/README.md",
            "examples/world-details/README.md",
        ]:
            samples = blocks(guide, "python")
            self.assertTrue(samples, guide)
            for sample in samples:
                with self.subTest(guide=guide):
                    output = self.run_local([sys.executable, "-B", "-c", sample])
                    if guide == "docs/agent-use.md":
                        self.assertEqual(output.strip(), "18308 True")
                    if guide == "examples/door/README.md":
                        self.assertEqual(output.count(" attached"), 2)
                        self.assertEqual(output.count(" none"), 2)

    def test_discovery_and_quick_start(self):
        description = json.loads(self.run_local([self.pk.exe_path, "describe", "--json"]))
        self.assertEqual(
            description["operations"], ["build", "check", "patch", "inspect", "compile"]
        )
        modifiers = {
            "bend",
            "twist",
            "taper",
            "loop_cut",
            "cleanup",
            "transfer_surface",
            "curve_deform",
            "project_vertices",
            "bridge_loops",
            "bisect",
        }
        methods = {"scatter_surface", "sample_path"}
        self.assertTrue(methods <= set(description["session"]["only"]))
        self.assertTrue(
            modifiers | {"check_instance_phase", "check_glb", "grow_faces"}
            <= set(description["features"])
        )
        self.assertTrue(methods | modifiers <= set(self.pk.describe()["capabilities"]))
        index = (ROOT / "docs/operations.md").read_text(encoding="utf-8")
        for name in methods | modifiers | {"TileMapping", "place_instances", "check_glb", "grow"}:
            self.assertIn(name + "(", index)
        for feature, call in [("grow_faces", ".grow("), ("check_instance_phase", "TileMapping(")]:
            self.assertTrue(
                any(feature in line and call in line for line in index.splitlines()), feature
            )
        shutil.copytree(ROOT / "examples/desk-lamp", self.out / "examples/desk-lamp")
        (job,) = blocks("AGENT.md", "json")
        (self.out / "lamp.json").write_text(job, encoding="utf-8")
        reply = json.loads(
            self.run_local([self.pk.exe_path, "check", "--request", "lamp.json", "--json"])
        )
        self.assertTrue(reply["passed"])

    def test_inline_index_calls_and_invalid_stack_options(self):
        from polykeel import Geo, PartHandle, Profile, Scene, Sel

        scene = Scene("Examples")
        profile = Profile.rect(0.1, 0.2)
        path = [(0, 0, 0), (0, 0, 2)]
        handle = scene.sweep("rail", profile, path)
        self.assertIsInstance(handle, PartHandle)
        scene.part("expr", Geo.sweep(profile, path)).at(1, 0, 0)
        scene.part("array", Geo.box(1).linear(3, [2, 0, 0])).at(0, 0, 4)
        self.assertIs(scene.instance("copy", "rail", translation=[2, 0, 0]), scene)
        glb = self.export(scene)
        self.assertEqual(
            list(glb.corners("rail", world=False)), list(glb.corners("expr", world=False))
        )
        self.assertEqual(len(list(glb.corners("array"))), 36 * 3)
        pk = self.pk
        preview = (
            pk.edit(pk.scene_id, pk.revision, "metadata")
            .part(handle)
            .twist(10, axis="z", interval=(0, 2), id="spin", enabled=False)
            .commit(dry_run=True)
        )
        self.assertTrue(preview["would_apply"])
        before = scene.to_dict()
        for bad in [
            dict(kind="smooth_shading"),
            dict(selector=Sel.faces.top()),
            dict(max_dist=0.05),
            dict(id="bad id"),
            dict(enabled=0),
        ]:
            with self.assertRaises(ValueError):
                handle.transfer_surface("expr", max_distance=0.1, **bad)
            self.assertEqual(before, scene.to_dict())
        pk.load_path(ROOT / "examples/mesh-edits/bisect.json")
        edit = pk.edit(pk.scene_id, pk.revision, "change").part("block")
        edit.bisect([0, 0.5, 0], "y", space="local", keep="negative", cap=True)
        self.assertTrue(edit.commit(dry_run=True)["would_apply"])
        self.assertTrue(edit.commit()["applied"])

    def test_file_patch_matches_sdk_and_bounds_stack_metrics(self):
        sys.path.insert(0, str(ROOT / "examples/world-details"))
        sys.path.insert(0, str(ROOT / "examples/tiled-wall"))
        from details import canopy, cladding, column, fin, pilaster, trim
        from polykeel import PartHandle
        from wall import wall

        def job(op, inputs, **options):
            options.setdefault("params", {})
            request = dict(interface_version=1, request_id="recipe", inputs=inputs, **options)
            (self.out / "job.json").write_text(json.dumps(request), encoding="utf-8")
            reply = json.loads(
                self.run_local([self.pk.exe_path, op, "--request", "job.json", "--json"])
            )
            self.assertTrue(reply["ok"])
            if op == "patch":
                self.assertTrue(reply["passed"])
            return reply["result"]

        for recipe, part, suffix in [
            (wall, "long", 2),
            (canopy, "elbow", 1),
            (column, "column", 1),
            (fin, "fin", 1),
            (pilaster, "shaft", 1),
            (trim, "trim", 10),
            (cladding, "patch", 1),
        ]:
            with self.subTest(recipe=recipe.__name__):
                scene = recipe()
                if recipe is trim:
                    for _ in range(9):
                        PartHandle(scene, part).cleanup()
                expected = self.export(scene)
                edits = self.pk.build().get("edits", [])
                doc = scene.to_dict()
                stack = doc["parts"][part]["modifiers"]
                patch = dict(
                    schema_version=1,
                    scene_id=doc["scene_id"],
                    base_revision=1,
                    operation_id="restore",
                    ops=[
                        dict(op="insert_modifier", part=part, modifier=m) for m in stack[-suffix:]
                    ],
                )
                del stack[-suffix:]
                files = dict(scene="original.json", patch="patch.json")
                original = json.dumps(doc).encode()
                (self.out / files["scene"]).write_bytes(original)
                (self.out / files["patch"]).write_text(json.dumps(patch), encoding="utf-8")
                preview = job("patch", files, dry_run=True)
                self.assertTrue(preview["would_apply"])
                self.assertFalse(preview["applied"])
                self.assertEqual(preview["scene_sha256"], hashlib.sha256(original).hexdigest())
                applied = job(
                    "patch",
                    files,
                    params=dict(scene_sha256=preview["scene_sha256"]),
                    output_dir=recipe.__name__,
                )
                self.assertTrue(applied["applied"])
                self.assertEqual((self.out / files["scene"]).read_bytes(), original)
                saved = f"{recipe.__name__}/scene.json"
                built = job("build", dict(scene=saved))
                for result in [preview, applied, built]:
                    self.assertEqual(result.get("edits", []), edits[:8])
                    self.assertEqual(result.get("edits_total"), 10 if recipe is trim else None)
                self.pk.load_path(self.out / saved)
                actual = Glb(self.pk.compile(self.out)["geometry_path"])
                self.assertEqual(list(actual.corners(part)), list(expected.corners(part)))

    def test_relative_links_in_modeling_guides(self):
        guides = [
            ROOT / "README.md",
            ROOT / "AGENT.md",
            *(ROOT / "docs").glob("*.md"),
            *(ROOT / "examples").glob("*/README.md"),
        ]
        for guide in guides:
            for target in re.findall(r"\]\(([^)]+)\)", guide.read_text(encoding="utf-8")):
                if "://" in target:
                    continue
                name, _, anchor = target.partition("#")
                path = (guide.parent / name).resolve() if name else guide
                with self.subTest(guide=guide.name, target=target):
                    self.assertTrue(path.is_relative_to(ROOT) and path.exists(), str(path))
                    if anchor:
                        headings = re.findall(
                            r"^#+\s+(.+)$", path.read_text(encoding="utf-8"), re.M
                        )
                        slugs = [
                            re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-") for h in headings
                        ]
                        self.assertIn(anchor, slugs)
