import sys
from glb_fixture import FileCase, ROOT

sys.path.insert(0, str(ROOT / "examples/world-details"))
from details import pilaster, ramp, bar
from polykeel import PolykeelError, Scene, check_glb


class LoopTests(FileCase):
    def test_closed_cut_has_per_corner_interpolation_and_cached_counts(self):
        source = Scene("Uncut")
        bar(source, "shaft", segments=1)
        start = self.export(source)
        glb = self.export(pilaster())
        self.assertTrue(check_glb(glb.path, require_uv="uv0")["passed"])
        (info,) = self.pk.build()["edits"]
        self.assertEqual(
            info,
            dict(
                kind="loop_cut",
                part="shaft",
                modifier="loop_cut.1",
                closed=True,
                split_faces=4,
                added_vertices=4,
            ),
        )
        rows = list(glb.corners("shaft"))
        self.assertEqual(len(rows), 60)
        original = {(p, n): uv["uv0"] for _, p, n, uv in start.corners("shaft")}
        section = {(p, n): uv["uv0"] for _, p, n, uv in rows if abs(p[1] - 0.5) < 1e-6}
        self.assertEqual(len(section), 8)
        for ((x, _, z), n), uv in section.items():
            a, b = original[(x, 0, z), n], original[(x, 2, z), n]
            self.assertVec(uv, [(3 * u + v) / 4 for u, v in zip(a, b)])

    def test_boundary_preview_and_rejection(self):
        pk = self.pk
        pk.load_inline(ramp())
        before = pk.query()["parts"]
        revision = pk.revision
        for allow in [False, True]:
            edit = pk.edit(pk.scene_id, revision, f"cut{allow}").part("deck")
            edit.loop_cut((2, 3), allow_boundary=allow)
            if not allow:
                with self.assertRaisesRegex(PolykeelError, "boundary edge"):
                    edit.commit(dry_run=True)
            else:
                preview = edit.commit(dry_run=True)
                self.assertTrue(preview["would_apply"])
                self.assertFalse(preview["applied"])
                (result,) = preview["extensions"]["edits"]
                self.assertEqual(
                    (result["closed"], result["split_faces"], result["added_vertices"]),
                    (False, 3, 4),
                )
            self.assertEqual(pk.revision, revision)
            self.assertEqual(pk.query()["parts"], before)
        for edge, t in [((0, 0), 0.5), ((1, 2), 0), ((-1, 2), 0.5)]:
            with self.assertRaises(ValueError):
                edit.loop_cut(edge, t)
