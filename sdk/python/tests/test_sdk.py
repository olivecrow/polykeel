"""Round trips against a real polykeel executable, with no third-party modules."""
import json
import math
from pathlib import Path
import struct
import sys
import shutil
from uuid import uuid4
import unittest

SDK = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(SDK))
from polykeel import (Geo, Part, PolykeelError, PolykeelSession, Profile, Scene,
                      SceneBuilder, Section, Sdf, Sel, curve_segments)

sys.path.insert(0, str(SDK.parents[1] / "benchmarks"))
import common

WALL = SDK.parents[1] / "examples/windowed-wall/scene.json"
SQUARE = [[-.2, -.2], [.2, -.2], [.2, .2], [-.2, .2]]
PATH = [[0, 0, 0], [0, 0, 2]]


class OperationNames(unittest.TestCase):
    def test_scene_names(self):
        a, b = Scene("sample"), Scene("sample")
        a.box("p", 1).sub().fair().finish(.01).smooth()
        part = b.box("p", 1)
        self.assertIs(part.subdivide().relax_vertices().edge_finish(.01).smooth_shading(), part)
        self.assertEqual(a.to_dict(), b.to_dict())
        self.assertEqual([m["kind"] for m in b.to_dict()["parts"]["p"]["modifiers"]],
                         ["subdivide", "fair", "edge_finish", "smooth_shading"])

    def test_edit_names(self):
        from unittest.mock import Mock
        from polykeel import Edit
        for full in (False, True):
            old, new = Mock(), Mock()
            a = Edit(old, "sample", 1, "op").part("p").sub().finish(.01)
            b = Edit(new, "sample", 1, "op").part("p").subdivide().edge_finish(.01)
            if full:
                a.smooth()
                b.smooth_shading()
            a.freeze("prior", "saved").commit()
            b.freeze_modifiers("prior", "saved").commit()
            self.assertEqual(old.mock_calls, new.mock_calls)
            if full:
                new.patch.assert_called_once()
            else:
                self.assertEqual(new.patch_compact.call_args.args[0]["do"],
                                 [["sub", "p", 1, 1], ["finish", "p", .01, 2],
                                  ["freeze", "p", "prior", "saved", "final"]])


class SessionTests(unittest.TestCase):
    def setUp(self):
        # Inherit the workspace ACL (Windows Python 3.13+ restricts mkdtemp to its owner).
        self.dir = SDK / "tests" / f"polykeel-검증-{uuid4().hex}"
        self.dir.mkdir()
        self.addCleanup(shutil.rmtree, self.dir)

    def png(self, result, w, h):
        self.assertEqual((result["width"], result["height"]), (w, h))
        self.assertTrue(result["cameras"])
        path = Path(result["paths"][0])
        self.assertTrue(path.is_relative_to(self.dir))
        data = path.read_bytes()
        self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
        self.assertEqual(struct.unpack(">II", data[16:24]), (w, h))
        return path

    def test_scene_captures_track_prefab_and_session_lifetime(self):
        scene = SDK.parents[1] / "examples/nested-prefabs/scene.json"
        targets = ["east/post/shaft", "west/post/shaft", "solo/shaft"]
        with PolykeelSession(artifact_dir=self.dir) as pk:
            def shots(expected):
                result = pk.inspect(target=targets, views=["front", "right", "iso_fr"],
                                    preset="quick384")
                self.assertEqual(result["reused_images"], expected)
                self.assertEqual(len(result["paths"]), 3)
                return [Path(p).read_bytes() for p in result["paths"]]

            pk.load_path(scene)
            original = shots(0)
            self.assertEqual(shots(3), original)
            single = pk.capture(targets[0], "front", isolate=True)
            self.assertEqual(single["drawn_instances"], [targets[0]])
            for bad in ["east//shaft", "east/../shaft", "east/post/missing",
                        [targets[0], targets[0]], [targets[0], "east/"]]:
                with self.assertRaises(PolykeelError):
                    pk.capture(bad, "front")
            self.assertEqual(shots(3), original)
            pk.override(targets[0], translation=[0, 1, 0])
            changed = shots(0)
            self.assertNotEqual(changed, original)
            self.assertEqual(shots(3), changed)
            pk.revert_override(targets[0], "translation")
            self.assertEqual(shots(0), original)
            pk.load_path(scene)
            self.assertTrue(pk.status()["gpu_initialized"])
            self.assertEqual(shots(0), original)
            pk.close_scene()
            self.assertFalse(pk.status()["gpu_initialized"])

    def test_model_review_export(self):
        s = SceneBuilder("Assembly")
        s.material("brass", [0.88, 0.52, 0.12], metallic=.7, roughness=.35)
        s.box("base", [2, .15, 1], center=[0, 0, 0]).material("brass").finish(.02, 2).smooth(45)
        cutter = s.box("tool", [.6, .4, .8], min=[.2, .25, -.2], node_only=True)
        s.box("body", [1, 1, .4]).csg_subtract(cutter).at([-.5, .075, -.2]).tags("frame")
        s.cylinder("pole", .08, 1.5).at([-.75, .75, 0]).material("brass").smooth(50)
        ring = s.profile("rim", SQUARE)
        s.loft("cap", [(ring, 0), (ring, .25)]).at([-.75, 1.5, 0]).rot_deg(-90, 0, 0)
        field = (Sdf.rounded_box([0, 0, 0], [.5, .45, .5], .06)
                 .smooth_union(Sdf.capsule([0, .1, 0], [0, .36, 0], .11), k=.015)
                 .smooth_diff(Sdf.sphere([0, 0, .24], .1), k=.025))
        s.sdf_surface("knob", field, [[-.4, -.4, -.4], [.4, .6, .4]], .04).at([.75, .35, 0])
        s.camera("front", [0, .7, 4], [0, .7, 0], projection="orthographic", ortho_height=2.2)
        scene_file = s.save(self.dir / "장면.json")
        with PolykeelSession(artifact_dir=self.dir) as pk:
            proc = pk._proc
            self.assertFalse(pk.describe()["gpu_initialized"])
            first = pk.load_path(scene_file)
            second = pk.load_inline(s.to_dict(), base_dir=self.dir)
            self.assertEqual(first["input_hash"], second["input_hash"])
            self.assertGreater(pk.build()["total_triangles"], 200)
            self.assertEqual(pk.build()["recomputed_geometry"], 0)
            self.assertTrue(pk.check()["passed"])
            parts = ["base", "body", "pole", "cap", "knob"]
            before = pk.query()
            self.assertEqual(sorted(p["id"] for p in before["parts"]), sorted(parts))
            quick = self.png(pk.capture(parts, "iso_fr", projection="auto"), 384, 384)
            self.assertEqual(pk.refs.add_overlay("guide", quick.relative_to(self.dir))["new_review_revision"], 1)
            pk.refs.align_camera("front", "guide")
            pk.refs.update("guide", opacity=.6)
            pk.refs.add_world_plane("plane", quick.relative_to(self.dir), width=1.2)
            self.assertEqual(len(pk.refs.list()["reference_images"]), 2)
            clear = dict(schema_version=1, scene_id=pk.scene_id, base_review_revision=4,
                         operation_id="preview", ops=[dict(op="clear_reference_images")])
            self.assertEqual(pk.review_patch(clear, dry_run=True)["reference_images"], [])
            self.assertEqual(len(pk.refs.list()["reference_images"]), 2)
            with self.assertRaises(PolykeelError):
                pk.review_patch(clear, base_revision=pk.revision)
            result = pk.inspect(target=parts, views=["front"], preset="showcase1080",
                                refs=["guide", "plane"], style="simple_lit")
            self.png(result, 1920, 1080)
            self.assertEqual(result["review_revision"], 4)
            self.assertEqual(result["revision"], second["revision"])
            self.assertEqual(before["parts"], pk.query()["parts"])
            pk.refs.remove("plane")
            pk.refs.clear()
            self.assertEqual(pk.refs.list()["reference_images"], [])
            self.assertTrue(quick.exists())
            export = pk.compile(self.dir / "내보내기", base_name="stand", uv_handoff=["body"])
            self.assertEqual(Path(export["geometry_path"]).read_bytes()[:4], b"glTF")
            for key in ("build_path", "report_path", "meta_path"):
                self.assertIsInstance(json.loads(Path(export[key]).read_text(encoding="utf-8")), dict)
            self.assertEqual(len(export["uv_handoff"]), 1)
        self.assertEqual(proc.returncode, 0)

    def test_edit_once_and_conflicts(self):
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_path(WALL)
            self.assertEqual(pk.check()["diagnostics"][0]["check_id"], "door_sweep")
            seq = pk._seq
            edit = pk.edit("WindowedWall", 1, "move_post_02").part("post").move_to([1.8, 0, .78])
            self.assertEqual(pk._seq, seq)
            result = edit.capture(target=["wall", "door", "post"], direction="iso_fr",
                                  check=["support", "door_sweep"])
            self.assertEqual(pk._seq, seq + 1)
            self.assertEqual(result["diagnostics"], [])
            self.assertTrue(Path(result["artifacts"][0]["path"]).is_file())
            self.assertEqual(pk.revision, 2)
            self.assertTrue(pk.edit(pk.scene_id, 2, "readonly").check()["passed"])
            rollback = pk.edit(pk.scene_id, 2, "reject").part("post").move_to([1.06, 0, .78])
            self.assertFalse(rollback.check("door_sweep", reject_on=["error"])["applied"])
            self.assertTrue(pk.check()["passed"])
            self.assertEqual(pk.revision, 2)
            preview = pk.edit(pk.scene_id, 2, "add").box("panel", [1, 1, .2]).finish(.01).smooth(45)
            self.assertTrue(preview.commit(dry_run=True)["would_apply"])
            self.assertEqual(pk.status()["revision"], 2)
            added = preview.commit()
            self.assertEqual(added, preview.commit())
            self.assertEqual(added["new_revision"], 3)
            with self.assertRaises(PolykeelError) as error:
                pk.edit(pk.scene_id, 2, "stale").part("post").move_to([0, 0, 0]).commit()
            self.assertEqual(error.exception.data["code"], "REVISION_CONFLICT")
            self.assertEqual(pk.revision, 3)
            pk.close_scene()
            self.assertIsNone(pk.status()["scene_id"])
            self.assertEqual(pk.load_path(WALL)["revision"], 1)

    def test_thin_trigger_geometry_diagnostic(self):
        s = SceneBuilder("thin")
        s.poly_build("trigger_l_gap", [
            [-0.03794, 0.09846, -0.00823],
            [-0.03436183246, 0.0984590444, -0.00678485461],
            [-0.03794, 0.09846, -0.00823106053],
        ], [[0, 1, 2]])
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(s.to_dict())
            with self.assertRaises(PolykeelError) as caught:
                pk.build()
        err = caught.exception
        self.assertEqual(err.code, -32000)
        self.assertEqual(err.data["code"], "INVALID_GEOMETRY")
        for message in (str(err), err.data["message"]):
            self.assertIn("part 'trigger_l_gap'", message)
            self.assertIn("node 'trigger_l_gap.geometry' (poly_build)", message)
            self.assertIn("face 0, triangle 0: degenerate triangle", message)
            self.assertIn("minimum height", message)
            self.assertIn("tolerance", message)

    def test_geometry_catalog(self):
        s = SceneBuilder("Shapes")
        s.cone("cone", .5, 1)
        s.icosphere("ico", .3)
        s.capsule("capsule", .3, 1.5)
        s.torus("torus", .8, .15)
        s.prism("prism", .5, 1)
        s.arch("arch", 2, 3, .3)
        s.plane("plane", [2, 3]).solidify(.1, mode="planar")
        s.disk("disk", 1)
        s.grid("grid", [1, 2], 3, 2)
        s.extrude("extrude", SQUARE, .3)
        s.lathe("lathe", [[0, 0], [.4, 0], [.4, 1], [0, 1]])
        s.sweep("sweep", SQUARE, PATH)
        s.tube("tube", PATH, .2, .1)
        s.rope("rope", PATH, .2)
        s.ribbon("ribbon", PATH, .2)
        s.curve_wall("wall", PATH, 1, .1)
        s.curve_shell("shell", PATH, SQUARE, .03)
        s.molding("molding", PATH, SQUARE)
        s.poly_build("face", [[0, 0, 0], [1, 0, 0], [0, 1, 0]], [[0, 1, 2]])
        s.sphere("sphere", .5).linear_array(2, [2, 0, 0])
        s.box("tile", 1).grid_array([2, 2, 1], [2, 2, 0])
        s.box("spokes", .2, min=[1, 0, 0]).radial_array(4)
        s.box("pair", 1).mirror(point=[-1, 0, 0])
        s.box("stack", 1).subdivide(1).fair(2, .2).displace(.01).smooth(45)
        s.box("map", 1).uv_project().uv_transform(offset=[.25, .25])
        s.box("edit", 1).soft_move("v:0", [.01, 0, 0], .2).weld(.001, "part")
        s.box("edge", 1).bevel(.01).crease(.5)
        s.box("rounded", 1).round(.01)
        s.icosphere("lod", 1).qem_decimate(.8)
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(s.to_dict())
            self.assertGreater(pk.build()["total_triangles"], 0)
            self.assertEqual(len(pk.query()["parts"]), len(s.to_dict()["parts"]))

    def test_transform_and_references(self):
        s = SceneBuilder("Source")
        s.box("base", 1).anchor("top", [0, 1, 0]).rot_deg(90, 90, 0).scale(2)
        q = s.to_dict()["parts"]["base"]["transform"]["rotation_xyzw"]
        for a, b in zip(q, [.5, .5, -.5, .5]):
            self.assertTrue(math.isclose(a, b))
        s.save(self.dir / "source.json")
        assembly = SceneBuilder("Instances")
        assembly.resource("src", "source.json", kind="scene").reference("ref", "src")
        item = assembly.box("item", 1).quat([0, 0, 0, 1])
        assembly.instance("copy", item, [2, 0, 0])
        assembly.layer("decor", parts=["item"])
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(assembly.to_dict(), base_dir=self.dir)
            self.assertGreaterEqual(len(pk.query()["parts"]), 3)
            obj = pk.compile(self.dir / "obj", format="obj", embed_textures=False)
            self.assertTrue(Path(obj["mtl_path"]).is_file())

    def test_freeze_uv_and_bake_exchange(self):
        scene = SceneBuilder("Exchange")
        scene.material("mat", [1, .5, .2])
        high = scene.box("high", 1, chamfer=.03, node_only=True)
        scene.box("item", 1, material="mat", variants={
            "low": {"geometry": "item.geometry"}, "high": {"geometry": high}})
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(scene.to_dict(), base_dir=self.dir)
            out = pk.compile(self.dir / "bake_out", bake_handoff=[
                dict(part="item", pair_id="pair", cage_offset=.01)])
            pair = out["bake_handoff"]["pairs"][0]
            self.assertEqual(pair["cage"]["topology_hash"], pair["low_poly"]["topology_hash"])
            texture = self.png(pk.capture("item"), 384, 384)
            edit = pk.edit(pk.scene_id, pk.revision, "uv").part("item")
            uv = (edit.texture("mat", "albedo", texture.relative_to(self.dir))
                  .uv_project("uv0", "box").uv_transform("uv0", offset=[.1, .2]).commit())
            self.assertEqual(uv["recomputed_geometry"], 0)
            sub = pk.edit(pk.scene_id, pk.revision, "sub").part("item").sub(1)
            modifier = sub.commit(expand=True)["ops"][0]["modifier"]["id"]
            self.assertEqual(pk.revision, 2)
            sub.commit()
            pk.edit(pk.scene_id, pk.revision, "off").part("item").toggle(modifier, False).commit()
            pk.edit(pk.scene_id, pk.revision, "on").part("item").toggle(modifier, True).commit()
            freeze = pk.edit(pk.scene_id, pk.revision, "freeze").part("item").freeze(modifier, "saved")
            freeze.commit(dry_run=True)
            self.assertEqual(pk.status()["checkpoints"], [])
            freeze.commit()
            self.assertEqual(pk.status()["checkpoints"], ["saved"])

    def test_cube_c100(self):
        scene = Scene("Cube")
        scene.part("cube", Geo.box(1))
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(scene)
            cube, = pk.query()["parts"]
            self.assertEqual((cube["vertices"], cube["triangles"]), (8, 12))
            report = pk.check()
            self.assertTrue(report["passed"])
            self.assertEqual(report["planar_redundancy"]["cube"]["redundancy_ratio"], 0.0)
        stats = common.run_benchmark(scene, self.dir, complexity=100, captures={})
        self.assertEqual(stats["compile"]["reimport"]["triangles"], 12)

    def test_grid_redundancy(self):
        scene = Scene("Sheet")
        scene.part("sheet", Geo.grid((1, 1), 10, 10))
        scene.part("cube", Geo.box(1))
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(scene)
            report = pk.check()
        self.assertTrue(report["passed"])
        sheet = report["planar_redundancy"]["sheet"]
        self.assertEqual(sheet["total_triangles"], 200)
        self.assertGreaterEqual(sheet["redundancy_ratio"], .90)
        self.assertAlmostEqual(common.planar_redundancy(report)["redundancy_ratio"],
                               sheet["redundant_triangles"] / 212)

    def test_transformed_cut_and_clamped_bevel(self):
        scene = Scene("Bore")
        drill = Geo.cylinder(.25, 2).at(.4, .2, 0).rot_deg(90, 0, 0)
        stock = Geo.box([2, 2, .5], center=(0, 0, 0))
        plate = scene.part("plate", stock.cut(drill, tag="hole"))
        rim = Sel.edges.cut_boundary("hole")
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(scene)
            before = pk.build()
            hit = pk.select("plate", rim.expect(min=1))
            self.assertEqual(hit["edge_stats"]["convex"], hit["count"])
            self.assertGreater(hit["edge_stats"]["suggested_max_width"], 0)
            self.assertEqual(pk.select("plate", Sel.edges.cut_boundary("wrong"))["count"], 0)
            # The bore passes through Z at (.4, .2), not the untransformed origin.
            region = Sel.edges.bounds((.14, -.06, -.26), (.66, .46, .26))
            self.assertEqual(pk.select(plate, rim & region)["count"], hit["count"])
            plate.bevel(.5, segments=2, selector=rim, clamp_overlap=True, id="rim")
            pk.load_inline(scene)
            after = pk.build()
            self.assertGreater(after["total_triangles"], before["total_triangles"])
            self.assertTrue(0 < after["applied_bevel_widths"]["plate/rim"][0] < .5)
            self.assertGreater(pk.select("plate", rim)["edge_stats"]["min_length"], 0)

    def test_pointed_arch_instances_glb(self):
        scene = Scene("Arches")
        outer = Profile.arch(2, 3, style="pointed")
        frame = Geo.extrude(outer.cut(outer.offset(-.1)), .2)
        scene.part("arch", frame).grid_instances(count=(5, 6), step=(2.4, 3.5), origin=(.2, .6, 1))
        doc = scene.to_dict()
        self.assertEqual(len(doc["instances"]), 29)
        self.assertEqual(doc["parts"]["arch"]["transform"]["translation"], [.2, .6, 1])
        stats = common.run_benchmark(scene, self.dir, captures={"front": dict(direction="front")})
        self.assertEqual(stats["parts"], 30)
        self.assertEqual(len(stats["captures"]["front"]["drawn_instances"]), 30)
        self.assertTrue((self.dir / "front.png").is_file())
        result = stats["compile"]
        self.assertEqual(result["glb"]["unique_meshes"], 1)
        self.assertEqual(result["glb"]["node_count"], 30)
        self.assertEqual(result["reimport"]["triangles"], stats["triangles"])
        self.assertLess(result["reimport"]["max_bound_error_m"], 1e-5)
        self.assertEqual(json.loads((self.dir / "metrics.json").read_text("utf-8")), stats)
        glb = (self.dir / result["path"]).read_bytes()
        length, = struct.unpack_from("<I", glb, 12)
        nodes = json.loads(glb[20:20+length])["nodes"]
        self.assertEqual({n["mesh"] for n in nodes}, {0})
        self.assertEqual(len({tuple(n["translation"]) for n in nodes}), 30)

    def test_inset_then_recess_by_tag(self):
        scene = Scene("Panel")
        (scene.part("panel", Geo.box(1))
         .inset_face(Sel.faces.top(), .05, tag="inner")
         .extrude_face(Sel.faces.tag("inner"), -.02))
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(scene)
            cap = Sel.faces.tag("inner") & Sel.faces.bounds((.049, .979, .049), (.951, .981, .951))
            self.assertEqual(pk.select("panel", cap.expect(exact=1))["count"], 1)
            self.assertEqual(pk.select("panel", Sel.edges.concave())["count"], 8)
            self.assertEqual(pk.query()["parts"][0]["vertices"], 16)

    def test_loft_pole_mirror_and_support(self):
        scene = Scene("Towers")
        base = scene.part("base", Geo.box((4, 1, 2), center=(0, .5, 0)))
        ring = Section(Profile.rect(1, 1)).scale(.8).rot_deg(-90, 0, 0).at([1, 0, 0])
        roof = Geo.loft([ring, Section.pole(1, 1, 0)]).symmetry("x")
        scene.part("roof", roof).on_top_of(base, gap=.1)
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(scene)
            top, = pk.query(part="roof")["parts"]
            self.assertEqual(top["supports"], ["base"])
            self.assertEqual(top["vertices"], 10)
            self.assertAlmostEqual(top["bounds"]["min"][1], 1.1)
            self.assertAlmostEqual(top["bounds"]["max"][1], 2.1)
            self.assertAlmostEqual(top["bounds"]["min"][0], -1.4)
            self.assertAlmostEqual(top["bounds"]["max"][0], 1.4)

    def test_legacy_csg_rejects_placed_or_modified_handles(self):
        scene = SceneBuilder("Legacy")
        body = scene.box("body", 1)
        moved = scene.cylinder("drill", .1, 2).at([.5, .5, .5])
        edited = scene.box("tool", .1).bevel(.01)
        original = scene.to_dict()
        for cutter in (moved, edited, [moved]):
            with self.assertRaisesRegex(ValueError, r"Geo\(.*\)\.at\(.*\)\.cut\("):
                body.csg_subtract(cutter)
            self.assertEqual(scene.to_dict(), original)
        body.csg_subtract(scene.box("plain", .1))
        self.assertEqual(scene.to_dict()["nodes"][body.node_id]["cutters"], ["plain.geometry"])

    def test_legacy_field_node_names_are_local_to_each_surface(self):
        scene = SceneBuilder("Mountains")
        field = Sdf.sphere([0, 0, 0], .2).smooth_union(Sdf.sphere([.1, 0, 0], .15), .02)
        field = field.displace(.02, 2, 2, 47).intersect(Sdf.plane([0, 1, 0], .1))
        for name in ("hill", "sacred_rock"):
            scene.sdf_surface(name, field, [[-.4]*3, [.4]*3])
        nodes = scene.to_dict()["nodes"]
        for name in ("hill", "sacred_rock"):
            self.assertEqual(nodes[f"{name}.field.4"]["op"], "field_displace")
            self.assertEqual(nodes[f"{name}.field.4"]["input"], f"{name}.field.3")
            self.assertEqual(nodes[f"{name}.geometry"]["field"], f"{name}.field.6")

    def test_shared_dag_and_scoped_selectors(self):
        size = [1, 1, 1]
        geo = Geo.box(size)
        size[0] = 9
        raised = geo.at(0, 1, 0).scale(2).quat([0, 0, 0, 1])
        scene = Scene("DAG").material("base").material("cap", [1, 0, 0])
        a = scene.part("a", geo, "base", tags=["case"])
        self.assertIsInstance(a, Part)
        b = scene.part("b", geo).at(3, 0, 0)
        scene.part("c", raised)
        scene.part("d", raised.reflected())
        a.crease(.6, Sel.edges.sharp(), strength=.5).material_override(Sel.faces.top(), "cap")
        self.assertEqual(a.node_id, b.node_id)
        doc = scene.to_dict()
        self.assertEqual(len(doc["nodes"]), 3)
        self.assertEqual(doc["nodes"][a.node_id]["size"], [1, 1, 1])
        self.assertEqual(doc["nodes"]["c.geometry"]["input"], a.node_id)
        self.assertEqual(doc["nodes"]["d.geometry"]["input"], "c.geometry")
        with self.assertRaises(AttributeError):
            geo.op = "sphere"
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(scene)
            ends = (Sel.faces.top() | Sel.faces.bottom()).space("world").expect(exact=2)
            self.assertEqual(pk.select(a, ends)["count"], 2)
            self.assertNotIn("scope", ends)
            self.assertEqual(pk.select(a, Sel.faces.normal("y") & Sel.faces.material("cap"))["count"], 1)
            self.assertEqual(pk.select(a, Sel.vertices.tag("case"))["count"], 8)
            self.assertEqual(pk.select(a, Sel.faces.area())["count"], 6)
            self.assertEqual(pk.select(a, Sel.edges.length())["count"], 12)
            edges = Sel.edges.sharp() & Sel.edges.convex() & ~Sel.edges.boundary()
            edges = edges & Sel.edges.crease(.29, .31) & Sel.edges.generated_by(a.node_id)
            self.assertEqual(pk.select(a, edges.expect(max=12))["count"], 12)
            with self.assertRaises(PolykeelError):
                pk.select(a, ends.expect(exact=3))
        with self.assertRaises(ValueError):
            Sel.faces.top() & Sel.edges.boundary()

    def test_radial_instances_and_anchors(self):
        scene = Scene("Assembly")
        pin = Geo.cylinder(.05, .2, axis="-y")
        hub = scene.part("hub", Geo.box(1)).at(2, 0, 0).anchor("socket", [.5, 1, .5])
        scene.part("cap", pin).attach(hub, "socket")
        scene.part("arm", pin).offset_from(hub, (1, 0, 0), anchor="socket")
        scene.part("light", pin).at(0, 0, -1).look_at(hub)
        scene.part("post", pin).aligned_with("hub", axis="x")
        scene.part("bolt", pin).scale(2).radial_instances(4, radius=1, start_angle_deg=90)
        scene.part("spare", pin).instance_at([2, 1, 1], rot_deg=(0, 0, 90), scale=.5, id="copy")
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(scene)
            poses = {p["id"]: p["transform"] for p in pk.query()["parts"]}
            self.assertEqual(poses["cap"]["translation"], [2.5, 1, .5])
            self.assertEqual(poses["arm"]["translation"], [3.5, 1, .5])
            self.assertEqual(poses["post"]["translation"], [2, 0, 0])
            self.assertNotEqual(poses["light"]["rotation"], [0, 0, 0, 1])
            self.assertEqual(poses["spare/copy"]["scale"], [.5]*3)
            bolts = [p for name, p in poses.items() if name.startswith("bolt")]
            self.assertEqual(len(bolts), 4)
            self.assertAlmostEqual(poses["bolt"]["translation"][2], -1)
            self.assertEqual(len({tuple(p["rotation"]) for p in bolts}), 4)
            self.assertTrue(all(p["scale"] == [2]*3 for p in bolts))
            self.assertEqual(pk.select("bolt", Sel.faces.top().expect(exact=4))["count"], 4)

    def test_curve_budget_and_catalog(self):
        self.assertEqual(curve_segments(.1), math.ceil(math.pi / math.acos(.995)))
        self.assertEqual(curve_segments(.0001), 8)
        self.assertEqual(curve_segments(1e12), 64)
        with self.assertRaises(ValueError):
            curve_segments(0)
        p = Profile.rect(.4, .4)
        block = Geo.box(1)
        side = Geo.box(.7, min=[.6, .4, .5])
        shapes = [
            block.union(side), block.intersect([side]),
            Geo.cone(.5, 1), Geo.icosphere(.3), Geo.capsule(.3, 1.5), Geo.torus(.8, .15),
            Geo.prism(.5, 1), Geo.arch(2, 3, .3, "ogee"), Geo.plane(2).solidify(.1, "planar"),
            Geo.disk(1), Geo.extrude(p.fillet(.04), .3), Geo.lathe([[0, 0], [.4, 0], [.4, 1], [0, 1]]),
            Geo.sweep(p, PATH), Geo.tube(PATH, .2, .1), Geo.rope(PATH, .2), Geo.ribbon(PATH, .2),
            Geo.curve_wall(PATH, 1, .1), Geo.curve_shell(PATH, p, .03), Geo.molding(p, PATH),
            Geo.poly_build([[0, 0, 0], [1, 0, 0], [0, 1, 0]], [[0, 1, 2]]),
            Geo.sphere(.5).linear(2, [2, 0, 0]), Geo.box(1).grid((2, 2), (2, 2)),
            Geo.box(.2, min=[1, 0, 0]).radial(4),
            Geo.sdf(Sdf.sphere([0, 0, 0], .1), [[-.2]*3, [.2]*3]),
            Geo.extrude(Profile.rounded_rect(1, 1, .5).cut(Profile.circle(.2)), .1),
            Geo.extrude(p.union(Profile.rect(.3, .3, (.2, 0))).intersect(Profile.circle(.18)), .1),
        ]
        scene = Scene("Catalog")
        for i, geo in enumerate(shapes):
            scene.part(f"item{i}", geo)
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(scene)
            self.assertEqual(len(pk.query()["parts"]), len(shapes))

    def test_new_patch_modifiers_in_one_round_trip(self):
        scene = Scene("Patch")
        scene.part("board", Geo.box(1))
        with PolykeelSession(artifact_dir=self.dir) as pk:
            pk.load_inline(scene)
            seq = pk._seq
            edit = pk.edit(pk.scene_id, pk.revision, "detail").part("board")
            edit.inset_face(Sel.faces.top(), .05, "inner")
            result = edit.extrude_face(Sel.faces.tag("inner"), -.02, "floor").commit()
            self.assertTrue(result["applied"])
            self.assertEqual(pk._seq, seq + 1)
            self.assertEqual(pk.select("board", Sel.faces.tag("floor"))["count"], 1)

    def test_benchmark_reimport_bounds_and_cleanup(self):
        scene = Scene("Rotated")
        scene.part("ball", Geo.icosphere(1)).rot_deg(30, 40, 20)
        first = common.run_benchmark(scene, self.dir, captures={})["compile"]
        self.assertGreater(first["reimport"]["scene_bound_delta_m"], .1)
        self.assertLess(first["reimport"]["max_bound_error_m"], 1e-5)
        second = common.run_benchmark(scene, self.dir, captures={})["compile"]
        self.assertEqual(second["removed"], first["job_id"])
        self.assertFalse((self.dir / first["job_id"]).exists())
        extra = self.dir / second["job_id"] / "unrelated.txt"
        extra.write_text("preserve", encoding="utf-8")
        third = common.run_benchmark(scene, self.dir, captures={})["compile"]
        self.assertIsNone(third["removed"])
        self.assertTrue(extra.exists())
        with self.assertRaisesRegex(ValueError, "bounds"):
            common.reimport_glb(self.dir / third["path"], third["glb"]["triangles"],
                                dict(min=[0]*3, max=[1]*3))


if __name__ == "__main__":
    unittest.main()
