"""Real CLI coverage of resident and scene edits, migration, and selection capture."""
import json
from pathlib import Path
import struct
import subprocess

from glb_fixture import FileCase, Glb, ROOT
from polykeel import Scene, Sel, PolykeelError


class ReliefTests(FileCase):
    def setUp(self):
        super().setUp()
        self.job = json.loads((ROOT/"examples/relief/stamp.json").read_bytes())
        self.image = self.out/"height.png"
        self.image.write_bytes(bytes.fromhex(self.job["params"]["ops"][0]["modifier"]["edits"][0]["png_hex"]))
        self.args = dict(center=[0,0,0], direction=[0,0,1], up=[0,1,0], size=[2,2], height=.2)
        self.pts = [(x,y,0) for y in (-1,0,1) for x in (-1,0,1)]
        self.faces = [f for a in (0,1,3,4) for f in ((a,a+1,a+4),(a,a+4,a+3))]

    def load(self, indexed):
        if indexed:
            self.pk.load_mesh(self.pts, self.faces)
        else:
            scene = Scene("Plate")
            scene.poly_build("mesh", self.pts, self.faces)
            self.pk.load_inline(scene)

    def z(self, indexed):
        if indexed:
            return [self.pk.query("snapshot", target=f"mesh/v:{i}")["indexed"]["element"]["position"][2]
                    for i in range(9)]
        glb = Glb(self.pk.compile(self.out)["geometry_path"])
        z = {}
        for _, p, _, uv in glb.corners("mesh"):
            self.assertFalse(uv)
            z[p[:2]] = p[2]
        return [z[p[:2]] for p in self.pts]

    def job_run(self, op, job, status=0):
        run = subprocess.run([self.pk.exe_path, op, "--request", "-", "--json"],
                             input=json.dumps(job), cwd=self.out, text=True, capture_output=True, encoding="utf-8")
        self.assertEqual(run.returncode, status, run.stdout+run.stderr)
        result = json.loads(run.stdout)
        self.assertEqual(result["request_id"], job["request_id"])
        return result

    def test_real_image_selection_orientation_border_and_replay(self):
        for indexed in (False, True):
            for change, peak in [({},8), (dict(up=[1,0,0]),2), (dict(direction=[0,0,-1]),6)]:
                self.load(indexed)
                edit = self.pk.edit_mesh("mesh").height_stamp(Sel.vertices.all(), self.image,
                                                              **dict(self.args, **change))
                self.assertTrue(edit.commit(dry_run=True)["would_apply"])
                self.assertEqual(self.z(indexed), [0]*9)
                self.assertTrue(edit.commit()["applied"])
                z = self.z(indexed)
                self.assertAlmostEqual(z[peak], -.2 if peak == 6 else .2)
                self.assertAlmostEqual(abs(z[4]), .2 * 49152 / 65535)
            self.load(indexed)
            self.pk.edit_mesh("mesh").height_stamp(Sel.vertices.indices(4,7,8), self.image,
                **self.args, falloff=.5, midlevel=.5).commit()
            z = self.z(indexed)
            self.assertAlmostEqual(z[4], .2 * (49152/65535 - .5))
            self.assertEqual(z[:4]+z[5:], [0]*8)
            self.load(indexed)
            self.pk.edit_mesh("mesh").height_stamp("v:4", self.image, **self.args).commit()
            z = self.z(indexed)
            self.assertEqual(z[:4]+z[5:], [0]*8)
            self.assertAlmostEqual(z[4], .2*49152/65535)
            self.load(indexed)
            self.pk.edit_mesh("mesh").height_stamp(Sel.vertices.all(),self.image,
                **dict(self.args,size=[1,1],height=-.1)).commit()
            z=self.z(indexed)
            self.assertEqual(z[:4]+z[5:],[0]*8)
            self.assertLess(z[4],0)

    def test_invalid_stamps_rollback_and_disconnect(self):
        for indexed in (False,True):
            self.load(indexed)
            revision = self.pk.revision
            for change in (dict(size=[-1,2]),dict(up=[0,0,1]),dict(direction=[0,0,0]),
                           dict(center=[5,5,0]),dict(falloff=1.1),dict(height=0)):
                with self.assertRaises(PolykeelError):
                    self.pk.edit_mesh("mesh").move_vertex(0,translation=[0,0,.01]).height_stamp(
                        "v:4",self.image,**dict(self.args,**change)).commit()
                self.assertEqual(revision,self.pk.revision)
            with self.assertRaises(PolykeelError):
                self.pk.edit_mesh("mesh").mesh_edit(dict(op="height_stamp",target="v:4",png_hex="ffff",
                                                          **self.args)).commit()
            self.assertEqual(self.z(indexed),[0]*9)
        self.pk.load_mesh(self.pts*2, self.faces+[[v+9 for v in f] for f in self.faces])
        self.pk.edit_mesh().soft_move("v:4",[0,0,.2],.5,curve="linear",falloff=1).commit()
        self.assertAlmostEqual(self.z(True)[5],.1)
        self.assertEqual(self.pk.query("snapshot",target="mesh/v:13")["indexed"]["element"]["position"][2],0)

    def test_file_stamp_and_invalid_authoring(self):
        job = self.job
        job["inputs"]["scene"] = str(ROOT/"examples/relief/scene.json")
        before = Path(job["inputs"]["scene"]).read_bytes()
        result = self.job_run("patch",job)
        self.assertTrue(result["result"]["applied"])
        self.assertEqual(before,Path(job["inputs"]["scene"]).read_bytes())
        self.pk.load_path(self.out/"stamped/scene.json")
        self.assertEqual(self.pk.build()["total_vertices"],1089)
        glb=Glb(self.pk.compile(self.out)["geometry_path"])
        self.assertGreater(max(p[2] for _,p,_,_ in glb.corners("plate")),.1)
        for op in [dict(op="uv_project",channel="uv0",method="box",output="authored"),
                   dict(op="uv_transform",channel="uv0",offset=[1,0]),
                   dict(op="insert_modifier",modifier=dict(kind="uv_project",enabled=True,
                        id="uv",channel="uv0",method="box",output="authored")),
                   dict(op="insert_modifier",modifier=dict(kind="transfer_surface",enabled=True,
                        id="copy",source_part="donor",max_distance=1,uv_channels=["uv0"]))]:
            job["output_dir"]="bad"
            job["params"]["ops"]=[dict(op,part="plate")]
            self.job_run("patch",job,2)
            self.assertFalse((self.out/"bad").exists())

    def test_selection_styles_cameras_and_cache(self):
        for indexed in (True,False):
            self.load(indexed)
            for target in ["mesh/v:4","mesh/e:1","mesh/f:1","mesh"]:
                for style in ["simple_lit","wireframe"]:
                    opts=dict(out_dir=self.out, isolate=True, style=style, size=[128,104],
                              context_rings=1, projection="orthographic", ortho_height=3)
                    first=self.pk.capture(target,"front",**opts)
                    second=self.pk.capture(target,"front",**opts)
                    self.assertEqual(second["reused_images"],1)
                    self.assertEqual(first["cameras"],second["cameras"])
                    camera=first["cameras"][0]["views"][0]
                    self.assertEqual(camera["viewport"],[0,0,128,104])
                    self.assertEqual(camera["projection"],"Orthographic")
                    self.assertEqual(struct.unpack(">II",Path(first["paths"][0]).read_bytes()[16:24]),(128,104))
            edit=self.pk.edit_mesh("mesh").soft_move("v:4",[0,0,.2],.2)
            res=edit.capture("v:4",isolate=True,out_dir=self.out)
            self.assertTrue(res["artifacts"],res)
            self.assertTrue(res["extensions"]["cameras"])
            self.assertEqual(self.pk.capture("mesh","front",**opts)["reused_images"],0)

    def test_lamp_and_nested_inspection(self):
        for file,target in [("desk-lamp","shade"),("nested-prefabs","east/post/shaft")]:
            job=dict(interface_version=1,request_id="capture",inputs=dict(scene=str(ROOT/"examples"/file/"scene.json")),
                     params=dict(target=target,style="simple_lit",views=["iso_fr","front"],isolate=True,
                                 size=128),output_dir=file)
            reply=self.job_run("inspect",job)["result"]
            root=self.out/file
            self.assertEqual(reply,json.loads((root/reply["captures"]).read_bytes()))
            self.assertEqual(reply,json.loads((root/"keel_result.json").read_bytes())["result"])
            self.assertEqual(len(reply["cameras"]),2)
            self.assertNotEqual(reply["cameras"][0],reply["cameras"][1])
            self.assertTrue(all((root/path).is_file() for path in reply["paths"]))
