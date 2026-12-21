import sys
from glb_fixture import FileCase, ROOT

sys.path.insert(0, str(ROOT / "examples/world-details"))
from details import trim, trim_source
from polykeel import PartHandle, Scene, Sel


class CleanupTests(FileCase):
    def test_preview_is_read_only_then_commit_twice(self):
        pk = self.pk
        path = trim_source().save(self.out / "trim.json")
        original = path.read_bytes()
        pk.load_path(path)
        stats = pk.build()
        self.assertEqual((stats["total_vertices"], stats["total_triangles"]), (7, 2))
        revision = pk.revision
        before = pk.query()["parts"]
        edit = pk.edit(pk.scene_id, revision, "clean").part("trim").cleanup()
        preview = edit.commit(dry_run=True)
        self.assertTrue(preview["would_apply"])
        self.assertFalse(preview["applied"])
        (action,) = preview["extensions"]["edits"]
        self.assertEqual(
            (
                action["welded_vertices"],
                action["dissolved_edges"],
                action["removed_faces"],
                action["removed_unused"],
            ),
            (2, 1, 0, 1),
        )
        self.assertEqual(pk.revision, revision)
        self.assertEqual(pk.query()["parts"], before)
        self.assertTrue(edit.commit()["applied"])
        self.assertEqual(pk.build()["total_vertices"], 4)
        cleaned = pk.query()["parts"]
        second = pk.edit(pk.scene_id, pk.revision, "again").part("trim").cleanup().commit()
        self.assertTrue(second["applied"])
        first, last = second["extensions"]["edits"]
        self.assertEqual(first, action)
        for key in ["welded_vertices", "dissolved_edges", "removed_faces", "removed_unused"]:
            self.assertEqual(last[key], 0)
        self.assertEqual(pk.query()["parts"], cleaned)
        self.assertEqual(path.read_bytes(), original)
        self.assertEqual(len(list(self.export(trim()).corners("trim"))), 6)

    def test_marked_seam_and_explicit_material_override(self):
        for flag in ["uv_seams", "hard_edges", "material"]:
            scene = Scene("Split")
            scene.material("stripe", [0.8, 0.6, 0.1])
            p = scene.poly_build(
                "strip", [(0, 0, 0), (1, 0, 0), (0, 1, 0), (1, 1, 0)], [[0, 1, 2], [1, 3, 2]]
            )
            if flag == "material":
                p.material_override(Sel.faces.role("face.1").expect(1), "stripe")
            elif flag == "hard_edges":
                p.hard_edges(Sel.edges.length(min=1.3).expect(1))
            p.cleanup()
            if flag == "uv_seams":
                self.assertFalse(hasattr(p, "uv_seams"))
                archive = scene.to_dict()
                archive["parts"]["strip"]["modifiers"].insert(0, dict(
                    kind="uv_seam", id="archived", enabled=True, selector=Sel.edges.length(min=1.3).expect(1)))
                glb = self.legacy_glb(archive)
            else:
                glb = self.export(scene)
            self.assertEqual(self.pk.build()["edits"][0]["dissolved_edges"], 0)
            if flag == "material":
                self.assertEqual({r[0] for r in glb.corners("strip")}, {"default", "stripe"})
            else:
                s = Sel.edges.hard() if flag == "hard_edges" else Sel.edges.uv_seam()
                self.assertEqual(self.pk.select("strip", s)["count"], 1)

    def test_invalid_options_preserve_source(self):
        scene = trim_source()
        before = scene.to_dict()
        with self.assertRaises(ValueError):
            PartHandle(scene, "trim").cleanup(weld=False, repair=False, dissolve=False)
        self.assertEqual(before, scene.to_dict())
