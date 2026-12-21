"""Compare actual split attributes before and after proximity transfer."""

from collections import Counter, defaultdict
import math
import sys

from glb_fixture import FileCase, Glb, ROOT, rotate

sys.path.insert(0, str(ROOT / "examples/world-details"))
from details import cladding, cladding_source
from polykeel import PartHandle, PolykeelError, Scene, Sel, check_glb


class TransferTests(FileCase):
    def test_rotated_nonuniform_corner_materials_without_uv(self):
        before = self.export(cladding_source()[0])
        glb = self.export(cladding())
        self.assertTrue(
            check_glb(glb.path, allow_open=["wall", "patch"])["passed"]
        )
        (report,) = self.pk.build()["edits"]
        self.assertEqual((report["corners"], report["faces"]), (8, 2))
        self.assertAlmostEqual(report["max_hit_distance"], math.sqrt(2) * 0.003)
        self.assertEqual(list(glb.corners("wall")), list(before.corners("wall")))

        self.assertTrue(all(not uv for _, _, _, uv in glb.corners("patch")))
        rotation = glb.nodes["patch"]["rotation"]
        splits = defaultdict(set)
        for (slot, p, n, uv), (_, _, world_n, _) in zip(
            glb.corners("patch", world=False), glb.corners("patch")
        ):
            x, y, z = p
            splits[p].add((slot, n))
            if slot == "brick":
                self.assertVec(n, (0, 0, 1))
            else:
                self.assertEqual(slot, "metal")
                self.assertVec(n, (1, 0, 0))
            self.assertVec(world_n, rotate(rotation, n))
        self.assertEqual(sorted(map(len, splits.values())), [1, 1, 1, 1, 2, 2])
        for key in range(2):
            self.assertEqual(sum(len({v[key] for v in vs}) == 2 for vs in splits.values()), 2)

    def test_oblique_normals_between_independent_coordinate_frames(self):
        scene = Scene("SlopedFlashing")
        # u runs along (1, 0, 1) locally. After nonuniform scale and a Y quarter
        # turn the world tangent is (.5, 0, -2), so the normal is (4, 0, 1) / sqrt(17).
        donor = scene.poly_build("slope", [(0, 0, 0), (1, 0, 1), (0, 1, 0)], [[0, 1, 2]])
        donor.scale((2, 1, 0.5)).rot_deg(0, 90, 0).at(3, 1, 4).weighted_normals()
        normal = (4 / math.sqrt(17), 0, 1 / math.sqrt(17))
        sample = [(0.1, 0.1, 0.002), (0.6, 0.1, 0.004), (0.1, 0.6, 0.006)]
        vertices = []
        for u, v, d in sample:
            x, y, z = 3 + 0.5 * u + normal[0] * d, 1 + v, 4 - 2 * u + normal[2] * d
            # Invert the receiver's distinct translation, X rotation and scale.
            vertices.append(((x - 2) / 0.75, (z - 3) / 1.5, -y / 2))
        trim = scene.poly_build("trim", vertices, [[0, 1, 2]])
        trim.scale((0.75, 1.5, 2)).rot_deg(90, 0, 0).at(2, 0, 3)
        trim.transfer_surface(donor, max_distance=0.0061)
        glb = self.export(scene)
        (report,) = self.pk.build()["edits"]
        self.assertAlmostEqual(report["max_hit_distance"], 0.006, places=10)
        for (_, _, n, channels), (u, v, _) in zip(glb.corners("trim"), sample, strict=True):
            self.assertVec(n, normal)
            self.assertEqual(channels, {})

    def test_single_attribute_choices_never_change_other_attributes(self):
        before = list(self.export(cladding_source()[0]).corners("patch"))
        for mode in ("normals", "materials"):
            scene, patch = cladding_source()
            patch.transfer_surface(
                "wall",
                max_distance=0.01,
                normals=mode == "normals",
                materials=mode == "materials",
            )
            after = list(self.export(scene).corners("patch"))
            for field, get in [
                ("normals", lambda a: a[2]),
                ("materials", lambda a: a[0]),
                ("positions", lambda a: a[1]),
            ]:
                self.assertEqual(sorted(map(get, before)) != sorted(map(get, after)), field == mode)

    def test_old_surface_transfer_only_runs_in_archive(self):
        doc = Scene("Recovery")
        for name in ["source", "patch"]:
            doc.plane(name, [1,1])
        old = doc.to_dict()
        old["parts"]["source"]["modifiers"] = [dict(kind="uv_project", id="uv", enabled=True,
            method="box", channel="uv0", output="authored")]
        old["parts"]["patch"]["modifiers"] = [dict(kind="transfer_surface", id="copy",
            enabled=True, source_part="source", max_distance=.01, normals=False, uv_channels=["uv0"])]
        result = self.legacy_glb(old)
        self.assertEqual([uv for *_, uv in result.corners("source")],
                         [uv for *_, uv in result.corners("patch")])
        del old["parts"]["source"]["modifiers"]
        with self.assertRaisesRegex(PolykeelError, "legacy_snapshot"):
            self.pk.load_inline(old)

    def test_miss_no_channel_and_cycle_are_atomic(self):
        scene, patch = cladding_source()
        self.export(scene)
        pk = self.pk
        revision = pk.revision
        before = pk.query()["parts"]
        for preview in [True, False]:
            with self.assertRaisesRegex(
                PolykeelError, r"missed face .*corner .*wall.*0.004 m"
            ) as caught:
                pk.edit(pk.scene_id, revision, "miss").part("patch").transfer_surface(
                    "wall", max_distance=0.004
                ).commit(dry_run=preview)
            self.assertEqual(caught.exception.native_code, "ATTACHMENT_UNRESOLVED")
            self.assertEqual((revision, before), (pk.revision, pk.query()["parts"]))
        retry = pk.edit(pk.scene_id, revision, "aligned").part("patch")
        retry.transfer_surface("wall", max_distance=0.005)
        self.assertTrue(retry.commit(dry_run=True)["would_apply"])
        with self.assertRaisesRegex(ValueError, "unsupported transfer_surface option"):
            pk.edit(pk.scene_id, revision, "missing").part("patch").transfer_surface(
                "wall", max_distance=1, uv_channels=["bad"]
            ).commit()
        self.assertEqual((revision, before), (pk.revision, pk.query()["parts"]))
        for args in (
            dict(max_distance=0),
            dict(max_distance=0.01, normals=False),
            dict(max_distance=0.01, uv_channels=["uv0", "uv0"]),
        ):
            with self.assertRaises(ValueError):
                patch.transfer_surface("wall", **args)
        patch.transfer_surface("wall", max_distance=0.01)
        PartHandle(scene, "wall").transfer_surface("patch", max_distance=2)
        with self.assertRaisesRegex(PolykeelError, "(?i)cycl"):
            pk.load_inline(scene)
