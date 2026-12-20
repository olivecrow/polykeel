"""Regression tests for one-shot jobs and the real stdio session. No graphics required."""
from pathlib import Path
from shutil import copytree
import json
import subprocess
import tempfile
import unittest

from glb_fixture import Glb, ROOT
import polykeel as pk


EAST = "east/post/shaft"
WEST = "west/post/shaft"


class Prefabs(unittest.TestCase):
    def setUp(self):
        self.base = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.root = copytree(ROOT / "examples/nested-prefabs", self.base / "inputs")
        self.scene = self.root / "scene.json"
        self.leaf = self.root / "modules/pillar.json"
        self.p = self.enterContext(pk.PolykeelSession(artifact_dir=self.base))
        self.p.load_path(self.scene)

    def heights(self):
        return {row["id"]: row["bounds"]["max"][1] for row in self.p.query()["parts"]}

    def assert_heights(self, east, west=3, solo=3):
        self.assertEqual(self.heights(), {EAST: east, WEST: west, "solo/shaft": solo})

    def save_reload(self, name="out"):
        result = self.p.save_scene(self.base / name)
        self.p.load_path(result["scene"])
        self.p.build()
        return json.loads(Path(result["scene"]).read_text())

    def resize(self, height):
        leaf = json.loads(self.leaf.read_text())
        leaf["nodes"]["box"]["size"][1] = height
        self.leaf.write_text(json.dumps(leaf))

    def test_override_preview_cache_and_revert(self):
        self.p.build()
        v = self.p.override(EAST, translation=[0, 1, 0], dry_run=True)
        self.assertTrue(v["would_apply"])
        self.assertFalse(v["applied"])
        self.assertEqual(v["recomputed_geometry"], 0)
        self.assert_heights(3)
        edit = self.p.prefab_edit()
        v = edit.override(EAST, translation=[0, 1, 0], tags=["changed"]).commit()
        self.assertTrue(v["applied"])
        self.assert_heights(4)
        self.assertEqual(self.p.build()["recomputed_geometry"], 0)
        rows = self.p.list_overrides("east", limit=1)
        self.assertEqual(rows["total"], 2)
        self.assertTrue(rows["truncated"])
        self.assertEqual(rows["overrides"][0]["inherited"], [0, 0, 0])
        self.assertEqual(self.p.list_overrides(offset=1)["overrides"][0]["field"], "tags")
        self.assertFalse(self.p.list_overrides("west")["overrides"])
        self.save_reload()
        self.assert_heights(4)
        self.p.revert_override(EAST, "translation")
        self.assert_heights(3)
        self.assertEqual(self.p.list_overrides()["total"], 1)
        self.p.revert_override("east")
        self.assertEqual(self.p.list_overrides()["total"], 0)

    def test_node_and_material_are_local_and_atomic(self):
        self.p.build()
        revision = self.p.revision
        edit = self.p.prefab_edit().override(EAST, node=dict(size=[1, 5, 1]))
        with self.assertRaises(pk.PolykeelError):
            edit.override(EAST, material="missing").commit()
        self.assertEqual(self.p.revision, revision)
        self.assert_heights(3)
        v = self.p.override(EAST, node=dict(size=[1, 5, 1]), material="copper")
        self.assertEqual(v["extensions"]["invalidated_parts"], [EAST])
        self.assert_heights(5)
        self.p.revert_override(EAST, "node.size")
        self.assert_heights(3)
        self.assertEqual(self.p.list_overrides()["overrides"][0]["value"], "copper")
        with self.assertRaises(pk.PolykeelError):
            self.p.override(EAST, node=dict(unknown=1))
        with self.assertRaises(pk.PolykeelError):
            self.p.override(EAST, scale=[0, 1, 1])
        self.assertEqual(self.p.list_overrides()["total"], 1)

    def test_apply_at_parent_and_keep_live_leaf(self):
        self.p.override(EAST, translation=[0, 2, 0])
        preview = self.p.apply_override(EAST, to="east", dry_run=True)
        report = preview["extensions"]["prefab"][0]
        self.assertEqual(report["placements"], 2)
        self.assert_heights(5)
        self.p.apply_override(EAST, to="east", source_hash=report["source_hash"])
        self.assert_heights(5, 5)
        self.assertEqual(self.p.list_overrides()["total"], 0)
        self.save_reload()
        self.resize(4)
        self.p.build()
        self.assert_heights(6, 6, 4)

    def test_apply_leaf_updates_all_paths_after_publish(self):
        original = self.leaf.read_bytes()
        self.p.override(EAST, node=dict(size=[1, 5, 1]), tags=["east"])
        report = self.p.apply_override(EAST, "node.size", to="east/post")
        self.assertEqual(report["extensions"]["prefab"][0]["placements"], 3)
        self.assert_heights(5, 5, 5)
        self.assertEqual(self.p.list_overrides()["total"], 1)
        self.save_reload()
        self.assert_heights(5, 5, 5)
        self.assertEqual(self.leaf.read_bytes(), original)
        self.p.load_path(self.scene)
        self.assert_heights(3)

    def test_source_conflicts_revert_and_stale_save(self):
        self.p.override(EAST, node=dict(size=[1, 5, 1]))
        self.resize(4)
        self.assertTrue(self.p.list_overrides()["overrides"][0]["conflict"])
        with self.assertRaisesRegex(pk.PolykeelError, "source value changed"):
            self.p.apply_override(EAST, to="east/post")
        self.p.revert_override(EAST)
        self.assert_heights(4, 4, 4)
        self.p.override(EAST, translation=[0, 1, 0])
        v = self.p.apply_override(EAST, to="east/post", dry_run=True)
        self.resize(6)
        with self.assertRaisesRegex(pk.PolykeelError, "changed since preview"):
            self.p.apply_override(EAST, to="east/post", source_hash=v["extensions"]["prefab"][0]["source_hash"])
        self.p.apply_override(EAST, to="east/post")
        self.resize(7)
        with self.assertRaises(pk.PolykeelError):
            self.p.save_scene(self.base / "stale")
        self.assertFalse((self.base / "stale").exists())

    def test_unpacked_groups_keep_child_links_and_allow_normal_edits(self):
        self.p.override("east/post", translation=[2, 2, 0])
        self.p.unpack("east")
        self.assert_heights(5)
        self.resize(4)
        self.p.build()
        self.assert_heights(6, 4, 4)
        self.p.unpack_all("east")
        self.p.edit_group("east/post", [dict(op="set_transform", part="shaft",
                                              transform=dict(translation=[0, 1, 0]))])
        self.assert_heights(7, 4, 4)
        d = self.save_reload()
        self.assertIn("local", d["references"]["east"])
        self.assertNotIn("resource", d["references"]["east"])
        self.resize(5)
        self.p.build()
        self.assert_heights(7, 5, 5)

    def test_variant_inherits_and_unique_is_independent(self):
        self.p.override("solo/shaft", translation=[0, 1, 0])
        self.p.create_variant("solo", "raised")
        self.p.make_unique("west", "westBay")
        self.save_reload()
        self.resize(4)
        self.p.build()
        self.assertEqual(self.heights(), {EAST: 4, WEST: 4, "solo/base/shaft": 5})
        self.p.make_unique("solo", "localVariant")
        self.p.make_unique("east", "custom")
        self.save_reload("out2")
        self.assertEqual(self.heights()["solo/base/shaft"], 5)

    def test_unique_leaf_and_replay(self):
        self.p.override("solo/shaft", translation=[0, 1, 0])
        edit = self.p.prefab_edit("fork").make_unique("solo", "standalone")
        result = edit.commit()
        self.assertEqual(result, edit.commit())
        self.resize(6)
        self.p.build()
        self.assert_heights(6, 6, 4)
        with self.assertRaises(pk.PolykeelError):
            self.p.make_unique("solo", "single")
        self.save_reload()
        self.assert_heights(6, 6, 4)

    def test_one_shot(self):
        def job(op, path, params, **extra):
            request = dict(interface_version=1, request_id="edit", inputs=dict(scene=str(path)),
                           params=params, **extra)
            proc = subprocess.run([self.p.exe_path, op, "--request", "-", "--json"], cwd=self.base,
                                  input=json.dumps(request), capture_output=True, encoding="utf-8")
            self.assertEqual(proc.returncode, 0, (proc.stdout, proc.stderr))
            return json.loads(proc.stdout)["result"]
        ops = [dict(op="override", target=EAST, field="translation", value=[0, 3, 0])]
        d = job("patch", self.scene, dict(ops=ops), dry_run=True)
        self.assertTrue(d["would_apply"])
        job("patch", self.scene, dict(ops=ops, scene_sha256=d["scene_sha256"]), output_dir="changed")
        self.assertEqual(job("build", "changed/scene.json", dict(list_overrides={}))["total"], 1)
        v = job("patch", "changed/scene.json", dict(ops=[dict(op="apply_override", target=EAST,
                                                               to="east/post")]), output_dir="applied")
        self.assertEqual(v["prefab"][0]["placements"], 3)
        self.p.load_path(self.base / "applied/scene.json")
        self.assert_heights(6, 6, 6)

    def test_failed_batch_discards_staged_sources(self):
        self.p.override(EAST, translation=[0, 1, 0])
        rev = self.p.revision
        edit = self.p.prefab_edit().apply_override(EAST, to="east/post")
        with self.assertRaises(pk.PolykeelError):
            edit.override(EAST, material="invalid").commit()
        self.assertEqual(self.p.revision, rev)
        self.assertEqual(self.p.list_overrides()["total"], 1)
        self.assert_heights(4)
        self.save_reload()
        self.assert_heights(4)
        with self.assertRaises(pk.PolykeelError):
            self.p.apply_override(EAST, to="west")
        with self.assertRaises(pk.PolykeelError):
            self.p.apply_override(EAST, to="east/other")

    def test_revert_orphan_after_source_rename(self):
        self.p.override(EAST, translation=[0, 1, 0])
        saved = self.p.save_scene(self.base / "out")["scene"]
        leaf = json.loads(self.leaf.read_text())
        leaf["parts"]["pier"] = leaf["parts"].pop("shaft")
        self.leaf.write_text(json.dumps(leaf))
        self.p.load_path(saved)
        self.assertTrue(self.p.list_overrides()["overrides"][0]["conflict"])
        with self.assertRaises(pk.PolykeelError):
            self.p.build()
        self.p.revert_override(EAST)
        self.assertIn("east/post/pier", self.heights())

    def test_unpacked_parent_still_has_a_linked_child(self):
        self.p.override(EAST, translation=[0, 1, 0])
        self.p.unpack("east")
        self.assert_heights(4)
        self.assertEqual(self.p.list_overrides()["overrides"][0]["target"], EAST)
        self.p.revert_override(EAST)
        self.assert_heights(3)
        self.p.override(EAST, translation=[0, 2, 0])
        self.assert_heights(5)
        self.p.unpack("east/post")
        self.assertEqual(self.p.list_overrides()["total"], 0)
        self.resize(6)
        self.p.build()
        self.assert_heights(5, 6, 6)

    def test_shared_generator_and_part_instances(self):
        leaf = json.loads(self.leaf.read_text())
        leaf["parts"]["spare"] = dict(geometry="box", transform=dict(translation=[0, 0, 4]))
        leaf["instances"] = dict(extra=dict(part="shaft", transform=dict(translation=[0, 0, 2])))
        self.leaf.write_text(json.dumps(leaf))
        self.p.override(EAST, node=dict(size=[1, 4, 1]))
        self.p.override(EAST+"/extra", translation=[0, 2, 2], material="copper")
        h = self.heights()
        self.assertEqual([h[EAST], h[EAST+"/extra"], h["east/post/spare"], h[WEST]], [4, 6, 3, 3])
        self.p.revert_override(EAST+"/extra")
        self.assertEqual(self.heights()[EAST+"/extra"], 4)
        self.p.revert_override("east")
        self.assertEqual(set(self.heights().values()), {3})

    def test_variant_masks_cannot_silently_absorb_apply(self):
        self.p.override(EAST, translation=[0, 1, 0])
        self.p.create_variant("east", "raised")
        path = "east/base/post/shaft"
        self.p.override(path, translation=[0, 2, 0])
        with self.assertRaisesRegex(pk.PolykeelError, "intermediate override"):
            self.p.apply_override(path, to="east/base/post")
        self.p.apply_override(path, to="east")
        self.assertEqual(self.heights()[path], 5)
        self.assertEqual(self.heights()[WEST], 3)

    def test_duplicate_variant_and_invalid_ids(self):
        with self.assertRaises(pk.PolykeelError):
            self.p.create_variant("east", "../bad")
        with self.assertRaises(pk.PolykeelError):
            self.p.override("east//shaft", material="copper")
        with self.assertRaises(pk.PolykeelError):
            self.p.override(EAST, **{"node.op": "sphere"})
        self.p.create_variant("east", "raised")
        with self.assertRaises(pk.PolykeelError):
            self.p.create_variant("west", "raised")
        v = self.p.prefab_edit()
        v.set_reference("third", "raised", translation=[12, 0, 0])
        v.commit()
        self.assertIn("third/base/post/shaft", self.heights())

    def test_create_and_place_in_one_request(self):
        edit = self.p.prefab_edit().override(EAST, translation=[0, 1, 0])
        result = edit.create_variant("east", "arch").set_reference(
            "third", "arch", translation=[12, 0, 0]).commit()
        self.assertTrue(result["applied"])
        self.save_reload()
        h = self.heights()
        self.assertEqual(h["east/base/post/shaft"], 4)
        self.assertEqual(h["third/base/post/shaft"], 4)
        self.assertEqual(h[WEST], 3)

    def test_sparse_modifier_and_layer_validation(self):
        leaf = json.loads(self.leaf.read_text())
        leaf["parts"]["shaft"]["modifiers"] = [
            dict(kind="smooth_shading", id="edge.normal", enabled=True, angle_deg=50)]
        self.leaf.write_text(json.dumps(leaf))
        self.p.override(EAST, **{"modifier.edge.normal.angle_deg": 80})
        row = self.p.list_overrides()["overrides"][0]
        self.assertEqual((row["inherited"], row["value"]), (50, 80))
        with self.assertRaisesRegex(pk.PolykeelError, "unknown layer"):
            self.p.override("east/post", active_layers=["missing"])
        self.p.revert_override("east")
        self.assert_heights(3)

    def test_impact_from_a_locally_owned_group(self):
        self.p.unpack("east")
        self.p.override(EAST, translation=[0, 2, 0])
        result = self.p.apply_override(EAST, to="east/post")
        self.assertEqual(result["extensions"]["prefab"][0]["placements"], 3)
        self.save_reload()
        self.assert_heights(5, 5, 5)

    def test_glb_identity_across_unpack_and_reload(self):
        self.p.override(EAST, translation=[0, 1, 0], material="copper")

        def glb(label):
            return Glb(self.p.compile(self.base / label)["geometry_path"])

        linked = glb("linked")
        self.assertEqual(linked.nodes["east.post.shaft"]["translation"], [7, 1, 0])
        self.assertEqual(linked.primitives("east.post.shaft")[0]["extras"]["material_slot"], "copper")
        self.assertEqual(linked.primitives("west.post.shaft")[0]["extras"]["material_slot"], "stone")
        self.assertEqual(linked.nodes["west.post.shaft"]["mesh"], linked.nodes["solo.shaft"]["mesh"])
        self.p.unpack_all("east")
        self.assertEqual(linked.data, glb("local").data)
        self.save_reload()
        self.assertEqual(linked.data, glb("reopened").data)

    def test_many_placements_have_bounded_replies(self):
        scene = pk.Scene("many").resource("shared", self.leaf, kind="scene")
        for i in range(32):
            scene.reference(f"copy{i}", "shared", translation=[i * 3, 0, 0])
        self.p.load_inline(scene)
        self.assertEqual(self.p.build()["recomputed_geometry"], 1)
        self.p.override("copy0/shaft", translation=[0, 1, 0])
        result = self.p.apply_override("copy0/shaft", to="copy0", dry_run=True)
        self.assertEqual(result["extensions"]["prefab"][0]["placements"], 32)
        self.assertEqual(result["extensions"]["invalidated_total"], 31)
        self.assertEqual(len(result["extensions"]["invalidated_parts"]), 8)
        self.assertEqual(result["recomputed_geometry"], 0)

    def test_standalone_schemas_match_for_owned_groups(self):
        schemas = ROOT / "schemas/v1"
        scene = json.loads((schemas / "scene.schema.json").read_text(encoding="utf-8"))
        patch = json.loads((schemas / "patch.schema.json").read_text(encoding="utf-8"))
        body = {k: v for k, v in scene.items() if k in
                ("type", "required", "properties", "additionalProperties")}
        self.assertEqual(body, patch["$defs"]["LocalScene"])
        for key in ["Instance", "ModifierRef", "Output", "RefinementLayer",
                    "WorkflowStage", "PrefabOverride"]:
            self.assertEqual(scene["$defs"][key], patch["$defs"][key])
        self.assertEqual(scene["$defs"]["SceneReference"]["properties"]["local"]["$ref"], "#")
        for doc in [scene, patch]:
            def check(item):
                if isinstance(item, dict):
                    if "$ref" in item:
                        ref = item["$ref"]
                        self.assertTrue(ref.startswith("#"), ref)
                        current = doc
                        for token in ref.split("/")[1:]:
                            current = current[token]
                    for v in item.values():
                        check(v)
                if isinstance(item, list):
                    for v in item:
                        check(v)
            check(doc)
