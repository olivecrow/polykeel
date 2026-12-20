"""Local topology, selective subdivision and selectors, real stdio round trips."""

import json
import os
import shutil
from uuid import uuid4
from pathlib import Path
import sys
import unittest

SDK = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SDK))
from polykeel import Geo, PolykeelError, PolykeelSession, Scene, Sel

SQUARE = [(0, 0, 0), (1, 0, 0), (1, 1, 0), (0, 1, 0)]
FACES = [(0, 1, 2), (0, 2, 3), (4, 5, 6), (4, 6, 7)]


class LocalEditTests(unittest.TestCase):
    def setUp(self):
        self.pk = PolykeelSession(os.environ.get("POLYKEEL_TEST_EXE"))
        self.addCleanup(self.pk.close)
        self.pk.load_mesh(SQUARE * 2, FACES)

    def selected(self, selector, part="mesh"):
        rows = self.pk.select(part, selector)["selections"]
        return [i for row in rows for i in row["indices"]]

    def info(self):
        return self.pk.query("stats")["indexed"]

    def test_bounds_scope_checks_part_not_individual_elements(self):
        def scoped(x):
            return self.selected(dict(Sel.faces.indices(3, 0), scope=dict(
                bounds=dict(min=[x, .4, 0], max=[x, .6, 0]))))
        self.assertEqual(scoped(.5), [0, 3])
        self.assertEqual(scoped(2), [])
        self.pk.edit_mesh().add_vertex([4, 0, 0]).commit()
        self.assertEqual(scoped(2), [0, 3])
        self.pk.edit_mesh().delete_vertex(8).commit()
        self.assertEqual(scoped(2), [])

    def test_overlapping_islands_filtered_pick_and_boolean_pruning(self):
        f, e, v = Sel.faces, Sel.edges, Sel.vertices
        part = f.island("f:2") & f.bounds([0.3, 0, 0], [1, 0.5, 0], "center")
        self.assertEqual(self.selected((part & f.normal("z") & f.area(0.5, 0.5)).expect(1)), [2])
        self.assertEqual(self.selected(f.nearest([0.7, 0.3, 0])), [0])
        self.assertEqual(self.selected(f.island(vertex=7).nearest([0.7, 0.3, 0])), [2])
        self.assertEqual(self.selected(f.nearest([4, 0, 0], 0.3).expect(0)), [])
        self.assertEqual(self.selected(v.nearest([0, 0, 0])), [0])
        self.assertEqual(self.selected(e.nearest([0.5, 0.5, 0])), self.selected(e.between(2, 0)))
        self.assertEqual(self.selected((e.island(edge=0) & e.boundary()).expect(4)), [0, 2, 3, 4])
        self.assertEqual(
            self.selected(~f.indices(3, 0) & (f.near([0.7, 0.3, 0], 0.1) | f.island("v:0"))), [1, 2]
        )
        self.assertEqual(self.selected(f.sides(4)), [])
        self.assertEqual(self.selected(v.loose()), [])
        for s in [
            f.island(face=400) & f.near([4, 0, 0], 0.3),
            f.sides(2),
            f.indices(0, 0),
            f.bounds([0, 0, 0], [-1, 0, 0]),
            e.between(0, 0),
        ]:
            with self.assertRaises(PolykeelError):
                self.selected(s)

    def test_bridge_wire_and_cascading_deletes(self):
        pk = self.pk
        pk.edit_mesh().add_edge(0, 6).commit()
        self.assertEqual(self.selected(Sel.faces.island("f:0")), list(range(4)))
        wire = self.selected(Sel.edges.loose().expect(1))[0]
        pk.edit_mesh().subdivide_edge(wire, levels=2).commit()
        self.assertEqual(len(self.selected(Sel.edges.loose())), 4)
        self.assertEqual(self.selected(Sel.vertices.loose()), [])
        pk.edit_mesh().delete_vertex("v:8", cascade=True).commit()
        self.assertEqual(self.selected(Sel.faces.island("v:6")), [2, 3])
        pk.edit_mesh().delete_edge(Sel.edges.loose()).commit()
        self.assertEqual(self.selected(Sel.vertices.loose()), [9, 10])
        pk.edit_mesh().delete_vertex(Sel.vertices.loose()).commit()
        with self.assertRaises(PolykeelError):
            pk.edit_mesh().delete_edge(Sel.edges.between(0, 2)).commit()
        both = Sel.edges.between(0, 1) | Sel.edges.between(1, 2)
        pk.edit_mesh().delete_edge(both, cascade=True).commit()
        self.assertEqual(self.info()["faces"], 3)
        self.assertEqual(self.selected(Sel.vertices.loose()), [1])
        self.assertEqual(self.selected(Sel.edges.boundary().expect(7)), [0, 1, 2, 3, 5, 6, 7])
        self.assertEqual(self.selected(Sel.faces.island(face=1)), [1])

    def test_broad_spatial_plans_preserve_all_hits_and_mixed_unions(self):
        n = 100
        stride = n + 1
        points = [(x, y, 0) for y in range(stride) for x in range(stride)]
        tris = []
        for y in range(n):
            for x in range(n):
                a = y * stride + x
                tris.extend(((a, a + 1, a + stride + 1), (a, a + stride + 1, a + stride)))
        pk = self.pk
        pk.load_mesh(points, tris)
        f, e = Sel.faces, Sel.edges
        box = f.bounds([0, 0, 0], [90, n, 0])
        inside = [i for i in range(len(tris)) if i // 2 % n < 90]
        self.assertEqual(self.selected(box.expect(18000)), inside)
        self.assertEqual(self.selected(box & f.indices(0, 190, 19999)), [0])
        self.assertEqual(self.selected(box & f.area(max=0.01)), [])
        self.assertEqual(self.selected(box.nearest([94, 0.3, 0])), [178])
        wide = e.bounds([0, 0, 0], [n, n, 0])
        self.assertEqual(self.selected(wide & e.length(max=0.5)), [])
        self.assertEqual(self.selected(wide.nearest([0.5, 0, 0])), [0])
        self.assertEqual(len(self.selected(wide)), 3 * n**2 + 2 * n)
        pk.edit_mesh().subdivide_face(190).commit()
        local = f.bounds([0, 0, 0], [1, 1, 0])
        tiny = f.area(max=0.13)
        self.assertEqual(self.selected(local | tiny), [0, 1, 190, 20000, 20001, 20002])
        self.assertEqual(self.selected(tiny & box), [])
        self.assertEqual(self.selected(box | tiny), sorted(inside + [190, 20000, 20001, 20002]))
        with self.assertRaises(PolykeelError):
            self.selected(f.indices(0) & f.island(face=99999))

    def test_grow_uses_live_faces_and_stops_at_island_boundary(self):
        pk = self.pk
        f = Sel.faces
        self.assertIn("indexed_mesh", pk.describe()["capabilities"])
        self.assertIn("subdivide_selected", pk.describe()["capabilities"])
        seed = f.island(vertex=4).nearest([0.7, 0.3, 0])
        self.assertEqual(self.selected(seed.grow(1).expect(2)), [2, 3])
        pk.edit_mesh().subdivide_face(2).commit()
        self.assertEqual(self.selected(f.indices(3).grow().expect(5)), [2, 3, 4, 5, 6])
        self.assertEqual(len(self.selected(f.indices(3).grow(1).expect(3))), 3)
        pk.edit_mesh().delete_face("f:3").commit()
        self.assertEqual(self.selected(f.indices(2).grow()), [2, 4, 5, 6])
        self.assertEqual(self.selected(f.indices(2).grow(0)), [2])
        with self.assertRaises(PolykeelError):
            self.selected(f.indices(2).grow().expect(3))

    def test_tagged_pick_uses_fresh_geometry_and_final_guard(self):
        f, pk = Sel.faces, self.pk
        pk.edit_mesh().tag_faces(f.island("f:2"), "island").commit()
        self.assertEqual(self.selected(f.tag("island")), [2, 3])
        pk.edit_mesh().subdivide(target=f.tag("island").nearest([0.7, 0.3, 0])).commit()
        self.assertEqual(self.selected(f.tag("island")), [2, 3, 4, 5, 6])
        q = f.tag("island").nearest([0.33, 0.67, 0])
        q["guard"] = {"allow_split": False, "expected_count": 1}
        self.assertEqual(self.selected(q), [3])
        with self.assertRaises(PolykeelError):
            self.selected(q.nearest([0.83, 0.17, 0]))
        pk.edit_mesh().tag_faces(f.tag("island"), "island", remove=True).commit()
        self.assertEqual(self.selected(f.tag("island")), [])
        pk.edit_mesh().move_vertex("v:0", translation=[-5, 0, 0]).commit()
        self.assertEqual(self.selected(f.nearest([-1.33, 0.33, 0])), [0])
        lo, hi = [-5, 0, 0], [-4.9, 0.1, 0.1]
        self.assertEqual(self.selected(f.bounds(lo, hi)), [])
        self.assertEqual(self.selected(f.bounds(lo, hi, "inside")), [])
        self.assertEqual(self.selected(f.bounds(lo, hi, "intersects")), [0, 1])
        self.assertEqual(self.selected(f.bounds(lo, hi, "center")), [])
        self.assertEqual(self.selected(f.bounds([-1.01, 0.32, 0], [-0.99, 0.34, 0], "center")), [0])
        self.assertEqual(self.selected(f.sides(4)), [3])

    def test_atomicity_replay_and_live_indices(self):
        pk = self.pk
        initial = self.info()
        add = pk.edit_mesh(operation_id="make").add_vertex([2, 2, 0])
        preview = add.commit(dry_run=True)
        self.assertFalse(preview["applied"])
        self.assertEqual(self.info(), initial)
        committed = add.commit()
        self.assertEqual(add.commit(), committed)
        self.assertEqual(self.selected(Sel.vertices.loose()), [8])
        saved = self.info()
        with self.assertRaises(PolykeelError):
            pk.edit_mesh(operation_id="make").add_vertex([0, 0, 1]).commit()
        with self.assertRaises(PolykeelError):
            pk.edit_mesh().add_edge(8, 0).add_face([0, 2, 8]).commit()  # collinear
        with self.assertRaises(PolykeelError):
            pk.edit_mesh().add_face([2, 1, 0]).commit()
        with self.assertRaises(PolykeelError):
            pk.edit_mesh().subdivide_selected(Sel.vertices.indices(0)).commit()
        with self.assertRaises(PolykeelError):
            pk.edit_mesh().subdivide_face(0, levels=11).commit()
        with self.assertRaises(PolykeelError):
            pk.query("snapshot", target="mesh/v:8", revision=pk.revision - 1)
        self.assertEqual(self.info(), saved)
        pk.edit_mesh().move_vertex("v:8", translation=[10, 0, 0]).commit()
        self.assertEqual(self.selected(Sel.vertices.near([12, 2, 0], 0)), [8])
        pk.edit_mesh().add_edge(8, 1).add_face([1, 8, 2], tags=["rim"]).commit()
        self.assertEqual(self.selected(Sel.faces.tag("rim")), [4])
        self.assertEqual(self.info()["loose_edges"], 0)
        pk.edit_mesh().subdivide_face(Sel.faces.tag("rim").expect(1)).commit()
        self.assertEqual(self.selected(Sel.faces.tag("rim")), [4, 5, 6, 7])
        self.assertEqual(self.selected(Sel.faces.sides(4)), [0])
        self.assertEqual(self.selected(Sel.faces.area(max=0.4)), [])
        self.assertEqual(self.selected(Sel.faces.island("f:2")), [2, 3])
        self.assertEqual(self.info()["triangles"], 9)
        self.assertEqual(
            pk.query("snapshot", target="mesh/f:2")["indexed"]["element"]["vertices"], [4, 5, 6]
        )
        self.assertEqual(
            self.selected(Sel.faces.nearest([4, 0.5, 0])),
            self.selected(Sel.faces.nearest([4, 0.5, 0], 100)),
        )
        self.assertNotEqual(saved["snapshot_hash"], self.info()["snapshot_hash"])

    def test_regular_scene_uses_identical_selection_and_subdivision(self):
        scene = Scene("overlap")
        scene.part("tile", Geo.poly_build(SQUARE * 2, FACES)).at([10, 0, 0]).subdivide_face(0)
        pk = self.pk
        pk.load_inline(scene)
        pk.build()
        f = Sel.faces
        self.assertEqual(self.selected(f.island(face=2), "tile"), [2, 3])
        query = f.bounds([0, 0, 0], [1, 1, 0])
        self.assertEqual(
            self.selected(f.local_bounds([0, 0, 0], [1, 1, 0]).expect(7), "tile"), list(range(7))
        )
        self.assertEqual(self.selected(query, "tile"), [])
        self.assertEqual(
            self.selected(f.nearest([10.7, 0.3, 0]).space("world") & f.island(face=2), "tile"), [2]
        )
        pk.edit_mesh("tile").subdivide_edge((4, 6)).commit()
        self.assertEqual(self.selected(f.sides(4), "tile"), [1, 2, 3])

    def test_geometry_buffers_compact_holes_preserve_wires_and_export(self):
        directory = SDK / "tests" / f"buffers-{uuid4().hex}"
        directory.mkdir()
        self.addCleanup(shutil.rmtree, directory)
        pk = self.pk
        pk.load_mesh([(10, 5, 0)] + SQUARE + [(2, 1, 0)], [(1, 2, 3), (1, 3, 4)], edges=[(3, 5)])
        pk.edit_mesh().delete_vertex("v:0").subdivide_edge((3, 1)).commit()
        before = self.info()
        raw = pk.save_mesh(directory)
        self.assertEqual(raw, json.loads((directory / "indexed.json").read_text(encoding="utf-8")))
        self.assertEqual(raw["vertices"], before["vertices"])
        self.assertEqual(raw["triangle_count"], 4)
        self.assertEqual(raw["loose_edges"], 1)
        self.assertEqual(Path(raw["positions"]).stat().st_size, 6 * 24)
        self.assertEqual(Path(raw["triangles"]).stat().st_size, 4 * 12)
        self.assertEqual(Path(raw["edges"]).stat().st_size, 8)
        pk.load_mesh(raw["positions"], raw["triangles"], edges=raw["edges"])
        self.assertEqual(self.selected(Sel.edges.loose()), self.selected(Sel.edges.between(2, 4)))
        self.assertEqual(self.selected(Sel.faces.area(0.25, 0.25)), list(range(4)))
        for fmt in ["obj", "glb"]:
            result = pk.compile(directory / fmt, format=fmt)
            self.assertTrue(Path(result["geometry_path"]).is_file())
            self.assertTrue(any("loose edges" in loss for loss in result["losses"]))
            report = json.loads(Path(result["report_path"]).read_text(encoding="utf-8"))
            self.assertEqual(result["losses"], report["extensions"]["losses"])
        second = pk.save_mesh(directory)
        self.assertNotEqual(raw["triangles"], second["triangles"])
        self.assertEqual(
            Path(raw["triangles"]).read_bytes(), Path(second["triangles"]).read_bytes()
        )

    def test_sloped_diagonal_then_recut_one_transition_face(self):
        points = [
            (32, 32, -0.48865401458687135),
            (33, 32, -0.5434089372666266),
            (33, 33, -0.4445675254401029),
            (32, 33, -0.3898126027603477),
        ]
        pk = self.pk
        pk.load_mesh(points, FACES[:2])
        pk.edit_mesh().subdivide_edge((0, 2)).commit()
        self.assertEqual(self.selected(Sel.faces.sides(4)), [0, 1])
        self.assertEqual(self.info()["triangles"], 4)
        pk.edit_mesh().subdivide_face(0).commit()
        self.assertEqual(self.selected(Sel.faces.sides(6)), [1])
        self.assertEqual(self.info()["triangles"], 12)
        self.assertEqual(self.selected(Sel.faces.normal("z", 10)), list(range(5)))

    def test_snapshot_hash_changes_on_wire_only_edits(self):
        pk = self.pk
        scene = Scene("two")
        scene.part("tile", Geo.poly_build(SQUARE * 2, FACES))
        pk.load_inline(scene)
        old = pk.query("parts")["parts"][0]
        pk.edit_mesh("tile").add_edge(0, 6).commit()
        now = pk.query("parts")["parts"][0]
        self.assertEqual(old["geometry_hash"], now["geometry_hash"])
        self.assertNotEqual(old["snapshot_hash"], now["snapshot_hash"])
        self.assertEqual(len(self.selected(Sel.edges.loose(), "tile")), 1)
        pk.load_mesh(SQUARE * 2, FACES)
        target = pk.pick("mesh", Sel.faces.island("f:0").nearest([0.7, 0.3, 0]))
        self.assertEqual(target["indices"], [0])
        with self.assertRaises(ValueError):
            pk.pick("mesh", Sel.faces.sides(8))
        pk.edit_mesh().subdivide(target=target).commit()
        with self.assertRaises(PolykeelError):
            pk.edit_mesh().subdivide_selected(target).commit()
        with self.assertRaises(PolykeelError):
            pk.edit_mesh().subdivide_selected(dict(target, revision=pk.revision)).commit()

    def test_empty_mesh_and_subdivided_wire(self):
        pk = self.pk
        pk.load_mesh([], [])
        pk.edit_mesh().add_vertex([1, 0, 0]).add_vertex([0, 1, 0]).add_edge(0, 1).subdivide_edge(
            (1, 0), levels=2
        ).commit()
        self.assertEqual(self.info()["triangles"], 0)
        self.assertEqual(self.selected(Sel.edges.loose()), [0, 1, 2, 3])
        self.assertEqual(self.selected(Sel.vertices.island(vertex=0)), [0, 1, 2, 3, 4])
        self.assertEqual(self.selected(Sel.vertices.near([0.5, 0.5, 0], 0)), [2])
        pk.edit_mesh().delete_vertex("v:2", cascade=True).commit()
        self.assertEqual(self.selected(Sel.vertices.island(vertex=0)), [0, 3])
        self.assertEqual(self.selected(Sel.vertices.island(vertex=1)), [1, 4])

    def test_numpy_input_when_available(self):
        try:
            import numpy as np
        except ImportError:
            self.skipTest("NumPy is optional")
        pk = self.pk
        points = np.asfortranarray(SQUARE, dtype=">f4")
        pk.load_mesh(
            points, np.array(FACES[:1], dtype=np.int64), edges=np.array([(2, 3)], dtype=np.uint8)
        )
        self.assertEqual(self.selected(Sel.faces.area(0.5, 0.5)), [0])
        self.assertEqual(
            self.selected(Sel.edges.between(2, 3)), self.selected(Sel.edges.loose().expect(1))
        )
        self.assertEqual(self.selected(Sel.vertices.near([0, 1, 0], 0)), [3])
        before = self.info()
        for index in [-1, 2**32]:
            with self.assertRaises(ValueError):
                pk.load_mesh(points, np.array([[0, 1, index]]))
        self.assertEqual(self.info(), before)
        pk.load_mesh(
            np.array(SQUARE, dtype="<f8").tobytes(), np.array(FACES[:2], dtype="<u4").tobytes()
        )
        self.assertEqual(self.selected(Sel.faces.area(0.5, 0.5)), [0, 1])

    def test_numeric_ids_endpoint_pairs_and_scene_pick(self):
        pk = self.pk
        pk.load_mesh([], [])
        (
            pk.edit_mesh()
            .add_vertex([0, 0, 0])
            .add_vertex([1, 0, 0])
            .add_vertex([0, 1, 0])
            .add_face([0, 1, 2])
            .commit()
        )
        pk.edit_mesh().tag_faces(0, "keep").move_vertex(1, [2, 0, 0]).commit()
        self.assertEqual(self.selected(Sel.faces.tag("keep") & Sel.faces.area(1, 1)), [0])
        pk.edit_mesh().delete_face(0).add_edge(0, 2).split_edge((0, 2), t=0.25).commit()
        self.assertEqual(self.selected(Sel.vertices.near([0, 0.25, 0], 0)), [3])
        pk.edit_mesh().delete_edge((0, 3)).delete_vertex(0).commit()
        self.assertEqual(self.selected(Sel.edges.between(2, 3)), [0])
        with self.assertRaises(ValueError):
            pk.edit_mesh().delete_face(-1)
        with self.assertRaises(ValueError):
            pk.edit_mesh().subdivide_edge((0, 1, 2))

        s = Scene("regular")
        s.part("tile", Geo.poly_build(SQUARE, FACES[:2]))
        pk.load_inline(s)
        target = pk.pick("tile", Sel.faces.nearest([0.7, 0.3, 0]))
        pk.edit_mesh("tile").subdivide_selected(target).commit()
        self.assertEqual(pk.build()["total_triangles"], 6)
        with self.assertRaises(PolykeelError):
            pk.edit_mesh("tile").subdivide_selected(target).commit()

    def test_edge_queries_see_moved_wires_and_changed_dihedrals(self):
        pk = self.pk
        e = Sel.edges
        pk.load_mesh(SQUARE + [(0, 0, 3), (1, 0, 3)], FACES[:2], edges=[(4, 5)])
        self.assertEqual(self.selected(e.length(max=0.3)), [])
        self.assertEqual(self.selected(e.sharp()), [])
        pk.edit_mesh().move_vertex(5, [0.25, 0, 3]).move_vertex(2, [1, 1, 2]).commit()
        self.assertEqual(self.selected(e.length(max=0.3)), self.selected(e.between(4, 5)))
        self.assertEqual(self.selected(e.sharp(35).expect(1)), self.selected(e.between(0, 2)))
        pk.edit_mesh().move_vertex(5, [2, 0, 3]).move_vertex(2, [1, 1, 0]).commit()
        self.assertEqual(self.selected(e.sharp(35)), [])
        self.assertEqual(self.selected(e.length(max=0.3)), [])

    def test_load_replacement_and_lazy_indices(self):
        pk = self.pk
        with self.assertRaises(PolykeelError):
            pk.load_mesh(SQUARE, [(0, 1, 6)])
        self.assertEqual(self.info()["faces"], 4)
        pk.load_mesh(SQUARE, [], prepare=False)
        self.assertEqual(self.selected(Sel.vertices.loose()), list(range(4)))
        pk.edit_mesh().add_face([0, 1, 2, 3]).connect_edge(0, 2).commit()
        self.assertEqual(self.info()["faces"], 2)
        pk.edit_mesh().dissolve_edge(Sel.edges.between(2, 0)).commit()
        self.assertEqual(self.info()["faces"], 1)
        pk.edit_mesh().subdivide_face(0, levels=2).commit()
        self.assertEqual(self.info()["faces"], 16)
        self.assertEqual(self.info()["triangles"], 32)
        self.assertEqual(len(self.selected(Sel.edges.boundary())), 16)
        self.assertEqual(self.selected(Sel.faces.island(vertex=0)), [0, *range(2, 17)])


if __name__ == "__main__":
    unittest.main()
