"""Compare actual split attributes before and after proximity transfer."""

from collections import Counter, defaultdict
import math
import sys

from glb_fixture import FileCase, Glb, ROOT, rotate

sys.path.insert(0, str(ROOT / "examples/world-details"))
from details import cladding, cladding_source
from polykeel import PartHandle, PolykeelError, Scene, Sel, check_glb


class TransferTests(FileCase):
    def test_rotated_nonuniform_corner_materials_and_barycentric_uv(self):
        before = self.export(cladding_source()[0])
        glb = self.export(cladding())
        self.assertTrue(
            check_glb(glb.path, require_uv="uv0", allow_open=["wall", "patch"])["passed"]
        )
        (report,) = self.pk.build()["edits"]
        self.assertEqual((report["corners"], report["faces"]), (8, 2))
        self.assertAlmostEqual(report["max_hit_distance"], math.sqrt(2) * 0.003)
        self.assertEqual(list(glb.corners("wall")), list(before.corners("wall")))

        def kept_channels(asset):
            return Counter((p, uv["keep"]) for _, p, _, uv in asset.corners("patch", world=False))

        self.assertEqual(kept_channels(before), kept_channels(glb))
        rotation = glb.nodes["patch"]["rotation"]
        splits = defaultdict(set)
        for (slot, p, n, uv), (_, _, world_n, _) in zip(
            glb.corners("patch", world=False), glb.corners("patch")
        ):
            x, y, z = p
            splits[p].add((slot, n, uv["uv0"]))
            if slot == "brick":
                self.assertVec(n, (0, 0, 1))
                self.assertVec(uv["uv0"], (min(1, x / 4), y * 2))
            else:
                self.assertEqual(slot, "metal")
                self.assertVec(n, (1, 0, 0))
                self.assertVec(uv["uv0"], (y * 2, min(0, z / 0.75)))
            self.assertVec(world_n, rotate(rotation, n))
        self.assertEqual(sorted(map(len, splits.values())), [1, 1, 1, 1, 2, 2])
        for key in range(3):
            self.assertEqual(sum(len({v[key] for v in vs}) == 2 for vs in splits.values()), 2)

    def test_oblique_normals_and_two_uvs_between_independent_coordinate_frames(self):
        scene = Scene("SlopedFlashing")
        # u runs along (1, 0, 1) locally. After nonuniform scale and a Y quarter
        # turn the world tangent is (.5, 0, -2), so the normal is (4, 0, 1) / sqrt(17).
        donor = scene.poly_build("slope", [(0, 0, 0), (1, 0, 1), (0, 1, 0)], [[0, 1, 2]])
        donor.scale((2, 1, 0.5)).rot_deg(0, 90, 0).at(3, 1, 4).weighted_normals()
        donor.uv_project("uv0", method="planar", axis="+Z")
        donor.uv_project("uv1", method="planar", axis="+Z", tile_size=2)
        normal = (4 / math.sqrt(17), 0, 1 / math.sqrt(17))
        sample = [(0.1, 0.1, 0.002), (0.6, 0.1, 0.004), (0.1, 0.6, 0.006)]
        vertices = []
        for u, v, d in sample:
            x, y, z = 3 + 0.5 * u + normal[0] * d, 1 + v, 4 - 2 * u + normal[2] * d
            # Invert the receiver's distinct translation, X rotation and scale.
            vertices.append(((x - 2) / 0.75, (z - 3) / 1.5, -y / 2))
        trim = scene.poly_build("trim", vertices, [[0, 1, 2]])
        trim.scale((0.75, 1.5, 2)).rot_deg(90, 0, 0).at(2, 0, 3)
        trim.transfer_surface(donor, max_distance=0.0061, uv_channels=["uv0", "uv1"])
        glb = self.export(scene)
        (report,) = self.pk.build()["edits"]
        self.assertAlmostEqual(report["max_hit_distance"], 0.006, places=10)
        for (_, _, n, channels), (u, v, _) in zip(glb.corners("trim"), sample, strict=True):
            self.assertVec(n, normal)
            self.assertVec(channels["uv0"], (u, v))
            self.assertVec(channels["uv1"], (u / 2, v / 2))

    def test_single_attribute_choices_never_change_other_attributes(self):
        before = list(self.export(cladding_source()[0]).corners("patch"))
        for mode in ("normals", "uv", "materials"):
            scene, patch = cladding_source()
            patch.transfer_surface(
                "wall",
                max_distance=0.01,
                normals=mode == "normals",
                uv_channels="uv0" if mode == "uv" else (),
                materials=mode == "materials",
            )
            after = list(self.export(scene).corners("patch"))
            for field, get in [
                ("normals", lambda a: a[2]),
                ("uv", lambda a: a[3]["uv0"]),
                ("materials", lambda a: a[0]),
                ("keep", lambda a: a[3]["keep"]),
                ("positions", lambda a: a[1]),
            ]:
                self.assertEqual(sorted(map(get, before)) != sorted(map(get, after)), field == mode)

    def test_coplanar_uv_seam_and_attribute_only_cache_invalidation(self):
        scene = Scene("Coping")
        pts = [(x, y, 0) for x in (0, 1, 2) for y in (0, 1)]
        faces = [[0, 2, 3, 1], [2, 4, 5, 3]]
        source = scene.poly_build("source", pts, faces).uv_project()
        source.uv_transform(offset=[3, 0], selector=Sel.faces.role("face.1").expect(1))
        receiver = scene.poly_build("patch", pts, faces).at(0, 0, 0.01)
        receiver.transfer_surface(source, max_distance=0.011, normals=False, uv_channels="uv0")

        def seam(glb):
            return {uv["uv0"][0] for _, p, _, uv in glb.corners("patch") if p[0] == 1}

        self.assertEqual(seam(self.export(scene)), {1, 4})
        pk = self.pk
        self.assertTrue(
            pk.edit(pk.scene_id, pk.revision, "shift")
            .part("source")
            .uv_transform(offset=[0.25, 0])
            .commit()["applied"]
        )
        path = pk.compile(self.out, base_name="shifted")["geometry_path"]
        self.assertEqual(seam(Glb(path)), {1.25, 4.25})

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
        with self.assertRaisesRegex(PolykeelError, "no UV channel bad"):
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
