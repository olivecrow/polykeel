"""Exercise the installed CLI, not an in-process approximation of the renderer."""
import copy
import json
import math
from pathlib import Path
import subprocess

from glb_fixture import FileCase, Glb, ROOT
from polykeel import PolykeelError, Scene, Sel


EX = ROOT / "examples/selection-review"


def fixture(name):
    return json.loads((EX / (name + ".json")).read_bytes())


class SelectionReview(FileCase):
    def xyz(self, v):
        return self.pk.query("snapshot", target=f"mesh/v:{v}")["indexed"]["element"]["position"]

    def run_job(self, op, job, exit_code=0):
        p = subprocess.run([self.pk.exe_path, op, "--request", "-", "--json"], cwd=self.out,
                           input=json.dumps(job), text=True, encoding="utf8", capture_output=True)
        self.assertEqual(p.returncode, exit_code, p.stdout + p.stderr)
        reply = json.loads(p.stdout)
        self.assertEqual(reply["request_id"], job["request_id"])
        return reply

    def test_fold_modes_multiple_seeds_islands_and_world_scale(self):
        doc = fixture("fold")
        node = doc["nodes"]["sheet"]
        pts, tris = node["vertices"], node["faces"]
        for metric in ("geodesic", "connected", "euclidean"):
            for indexed in (True, False):
                if indexed:
                    self.pk.load_mesh(pts, tris)
                else:
                    self.pk.load_inline(doc)
                self.pk.edit_mesh("mesh").soft_move("v:0", [0,.1,0], .2, falloff=.3,
                    distance_metric=metric).commit()
                y = 0 if metric == "geodesic" else .1
                if indexed:
                    self.assertAlmostEqual(self.xyz(10)[1], y)
                    self.assertEqual(self.xyz(2), pts[2])
                else:
                    corners = list(Glb(self.pk.compile(self.out)["geometry_path"]).corners("mesh"))
                    self.assertTrue(any(math.dist(p,[0,y,.1]) < 1e-6 for _,p,_,_ in corners))
                    self.assertTrue(any(math.dist(p,[0,.1,0]) < 1e-6 for _,p,_,_ in corners))
        for metric in ("geodesic", "connected", "euclidean"):
            self.pk.load_mesh(pts*2, tris + [[v+len(pts) for v in f] for f in tris])
            self.pk.edit_mesh().soft_move(Sel.vertices.indices(0, 10), [0,.1,0], .5,
                falloff=1, curve="linear", distance_metric=metric).commit()
            self.assertAlmostEqual(self.xyz(2)[1], .05)
            self.assertAlmostEqual(self.xyz(8)[1], .05)
            self.assertAlmostEqual(self.xyz(12)[1], .1 if metric == "euclidean" else 0)
        self.pk.load_mesh([(0,0,0),(1,0,0),(2,0,0)], [], edges=[(0,1),(1,2)])
        self.pk.edit_mesh().soft_move("v:0", [0,1,0], .5, falloff=1,
                                      distance_metric="geodesic").commit()
        self.assertEqual([self.xyz(i)[1] for i in range(3)], [1,.5,0])
        for space, expected in [("local",.05), ("world",0)]:
            scene = Scene("Stretch")
            scene.poly_build("mesh",pts,tris).scale([2,1,1]).soft_move(
                "v:0",[0,.1,0],.5,falloff=1,curve="linear",distance_metric="geodesic",space=space)
            corners = list(self.export(scene).corners("mesh"))
            self.assertTrue(any(math.dist(p,[2,expected,0]) < 1e-6 for _,p,_,_ in corners))

    def test_smooth_patch_fixed_border_and_failures(self):
        pts = [(0,0,1),(-1,-1,0),(1,-1,0),(1,1,0),(-1,1,0),(3,0,0)]
        faces = [(0,1,2),(0,2,3),(0,3,4),(0,4,1),(2,5,3)]
        for smooth in (False,True):
            for indexed in (True,False):
                if indexed:
                    self.pk.load_mesh(pts,faces)
                else:
                    scene = Scene("Peak")
                    scene.poly_build("mesh",pts,faces)
                    self.pk.load_inline(scene)
                target = Sel.faces.indices(0,1,2,3)
                self.pk.edit_mesh("mesh").subdivide_selected(target,smooth=smooth).commit()
                if indexed:
                    self.assertEqual(self.xyz(0)[2], .75 if smooth else 1)
                    for i in range(1,6):
                        self.assertEqual(self.xyz(i),list(pts[i]))
                    self.assertEqual(self.pk.query("mesh")["indexed"]["triangles"],18)
                else:
                    corners = list(Glb(self.pk.compile(self.out)["geometry_path"]).corners("mesh"))
                    self.assertEqual(max(p[2] for _,p,_,_ in corners),.75 if smooth else 1)
                    self.assertTrue(set(pts[1:]) <= {p for _,p,_,_ in corners})
                    self.assertEqual(len(corners),54)
        self.pk.load_mesh(pts,faces)
        r = self.pk.revision
        for target, levels in [("e:0",1),(Sel.faces.all(),10)]:
            with self.assertRaises(PolykeelError):
                self.pk.edit_mesh().subdivide_selected(target,levels,smooth=True).commit()
            self.assertEqual(self.pk.revision,r)
            self.assertEqual(self.xyz(0),list(pts[0]))

    def test_point_aim_render_cache_and_cli_parity(self):
        job = fixture("inspect")
        path = EX/"scene.json"
        job["inputs"]["scene"] = str(path)
        result = self.run_job("inspect",job)["result"]
        point = job["params"]["look_at"]
        native = subprocess.run([self.pk.exe_path,"capture",str(path),"a","iso_fr","--isolate",
            "--look-at",json.dumps(point),"--out-dir",str(self.out/"native")], cwd=self.out,
            capture_output=True,encoding="utf8",check=True)
        self.assertEqual(json.loads(native.stdout)["cameras"],result["cameras"])
        for indexed in (False,True):
            if indexed:
                self.pk.load_mesh([[0,0,0],[1,0,0],[0,1,0]],[[0,1,2]],part_id="a")
            else:
                self.pk.load_path(path)
            for center, hits in [(point,0),(point,1),([.2,.1,.1],0)]:
                out = self.pk.capture("a","iso_fr",style="simple_lit",isolate=True,look_at=center,
                                      out_dir=self.out)
                self.assertEqual(out["cameras"][0]["views"][0]["target"],center)
                self.assertEqual(out["reused_images"],hits)
                if not indexed and center == point:
                    self.assertEqual(out["cameras"],result["cameras"])
        scene = Scene("Translated")
        scene.box("a",1).at([2,3,4]).scale([2,1,1])
        self.pk.load_inline(scene)
        info = self.pk.capture("a","front",space="local",look_at=[.25,.5,.5],out_dir=self.out)
        self.assertEqual(info["cameras"][0]["views"][0]["target"],[2.5,3.5,4.5])

    def test_source_isolation_markers_occlusion_and_invalid_ids(self):
        self.pk.load_asset(EX/"plates.obj")
        self.assertEqual(self.pk.asset_faces(0)[0]["indices"], [0,1,2])
        def render(name, focus, isolate=True, rings=0):
            view = dict(direction="iso_fr", focus=focus, isolate=isolate, context_rings=rings)
            out = self.pk.inspect_asset(self.out/name,views=[view],size=[128,128],
                                        modes=["simple_lit","wireframe"])
            manifest = json.loads(Path(out["manifest"]).read_bytes())
            return out,manifest["captures"][0]
        full,_ = render("occluded",{"face":0},False)
        face,info = render("single",{"face":0})
        self.assertNotEqual(Path(full["paths"][0]).read_bytes(),Path(face["paths"][0]).read_bytes())
        self.assertEqual(info["selection"]["rendered_triangles"],1)
        part,info = render("rear",{"part":"rear"})
        self.assertEqual(info["selection"]["rendered_triangles"],2)
        self.assertEqual(render("again",{"part":"rear"})[0]["reused_images"],2)
        for name, focus in [("v",{"vertex":0}),("e",{"edge":[0,1]})]:
            marker,info = render(name,focus)
            self.assertEqual(info["selection"]["rendered_triangles"],0)
            context,info = render(name+"ring",focus,True,1)
            self.assertEqual(info["selection"]["rendered_triangles"],2)
            self.assertNotEqual(Path(marker["paths"][0]).read_bytes(),Path(context["paths"][0]).read_bytes())
        for bad in [{"edge":[0,7]},{"vertex":90},{"face":3,"part":"rear"},{"face":0,"edge":[0,1]}]:
            with self.assertRaises(PolykeelError):
                render("bad",bad)
            self.assertFalse((self.out/"bad").exists())

    def test_invalid_mask_reference_update_and_check_inputs(self):
        self.pk.load_inline(fixture("scene"))
        self.pk.refs.add_overlay("p", "plate.png", ortho_height=2)
        previous = self.pk.review_revision
        for change in [dict(fov_deg=42), dict(scale=2), dict(principal_point=[.5,.5])]:
            with self.assertRaises(PolykeelError):
                self.pk.refs.update("p", **change)
            self.assertEqual(self.pk.review_revision, previous)
        scene = Scene("Mask")
        scene.box("a",1).fair(mask=dict(shape="sphere", space="local", center=[0,0,0],
            radius=1, falloff=.1, curve="linear", distance_metric="geodesic"))
        with self.assertRaises(PolykeelError):
            self.pk.load_inline(scene)
        for check, key, value in [("overlap","tolerance",-.1),
                ("shape","max_silhouette_delta",1.1), ("shape","cameras",[]),
                ("shape","cameras",["missing"])]:
            doc = fixture("scene")
            doc["checks"][check][key] = value
            with self.assertRaises(PolykeelError):
                self.pk.load_inline(doc)
        doc = fixture("scene")
        doc["compute_policy"] = "fast"
        with self.assertRaises(PolykeelError):
            self.pk.load_inline(doc)

    def test_measured_checks_and_schema_guards(self):
        doc = fixture("scene")
        self.pk.load_inline(doc)
        self.assertTrue(self.pk.check()["passed"])
        doc["checks"]["overlap"]["tolerance"] = .04
        doc["checks"]["shape"]["max_silhouette_delta"] = .4
        self.pk.load_inline(doc)
        findings = {d["check_id"]: d for d in self.pk.check()["diagnostics"]}
        self.assertAlmostEqual(findings["overlap"]["measurement"]["depth_m"],.05)
        self.assertEqual(findings["shape"]["measurement"]["silhouette_delta"],{"front":0,"right":.5})
        doc["checks"]["shape"]["cameras"] = ["front"]
        self.pk.load_inline(doc)
        self.assertTrue(self.pk.check(checks=["shape"])["passed"])
        for missing in ("cameras","max_silhouette_delta"):
            bad=copy.deepcopy(doc)
            del bad["checks"]["shape"][missing]
            with self.assertRaises(PolykeelError):
                self.pk.load_inline(bad)

    def test_metadata_preservation_and_unsupported_options(self):
        doc = fixture("scene")
        path = EX/"scene.json"
        job = dict(interface_version=1,request_id="meta",inputs=dict(scene=str(path)),
            params=dict(ops=[dict(op="set_parameter",parameter="label",value="checked")]),
            output_dir="meta")
        self.run_job("patch",job)
        saved=json.loads((self.out/"meta/scene.json").read_bytes())
        self.assertEqual(saved["parameters"]["label"],"checked")
        self.assertEqual(saved["nodes"],doc["nodes"])
        self.pk.load_inline(doc)
        rev=self.pk.review_revision
        for key in ["flip_x","preserve_aspect","double_sided"]:
            with self.assertRaises(PolykeelError):
                self.pk.refs.add_world_plane("plane","old.png",**{key:True})
        for key,value in [("offset_px",[1,1]),("crop",[0,0,1,1]),("scale",2),("rotation_deg",45)]:
            with self.assertRaises(PolykeelError):
                self.pk.refs.add_overlay("p","old.png",**{key:value})
        self.assertEqual(self.pk.review_revision,rev)
        for material in [dict(vertex_tint=True),dict(preview_tile_size=2),
                dict(textures=dict(albedo=dict(uri="a.png",channel_select="r"))),
                dict(textures=dict(albedo=dict(uri="a.png",color_space="linear")))]:
            with self.assertRaises(PolykeelError):
                self.pk.load_inline(dict(doc,materials=dict(slot=material)))
        bad=copy.deepcopy(doc)
        bad["parts"]["a"]["modifiers"]=[dict(kind="uv_seam",id="old",enabled=True)]
        with self.assertRaisesRegex(PolykeelError,"legacy_snapshot"):
            self.pk.load_inline(bad)
        self.assertFalse(hasattr(Scene("Plain").box("a",1),"uv_seams"))
        with self.assertRaises(PolykeelError):
            self.pk.edit_mesh("a").mesh_edit(dict(op="subdivide_selected",target="a/e:0",
                levels=1,smooth=True)).commit()
