"""Run the full indexed path on a 513 by 513 grid with standard Python."""
from hashlib import sha256
import json
from pathlib import Path
from struct import Struct
import sys
from time import perf_counter

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "sdk/python"))
from polykeel import PolykeelSession, Sel

XYZ, TRI = Struct("<3d"), Struct("<3I")


def verify(out):
    out.mkdir(parents=True, exist_ok=False)
    n = 513
    middle = n*n//2
    positions = out / "source.f64"
    triangles = out / "source.u32"
    with positions.open("wb") as stream:
        for j in range(n):
            for i in range(n):
                stream.write(XYZ.pack(i-256, j-256, 0))
    with triangles.open("wb") as stream:
        for y in range(n-1):
            for x in range(n-1):
                a = y*n+x
                stream.write(TRI.pack(a, a+1, a+n+1))
                stream.write(TRI.pack(a, a+n+1, a+n))
    original = positions.read_bytes()
    topology = triangles.read_bytes()
    job = json.loads((ROOT / "examples/relief/stamp.json").read_bytes())
    stamp = job["params"]["ops"][0]["modifier"]["edits"][0]
    image = out / "stamp.png"
    image.write_bytes(bytes.fromhex(stamp["png_hex"]))
    report = {}

    def checked_save(label, previous, allowed):
        files = pk.save_mesh(out / label)
        data = Path(files["positions"]).read_bytes()
        idx = Path(files["triangles"]).read_bytes()
        assert len(data) >= len(previous)
        changed = {i for i in range(len(previous)//24)
                   if data[24*i:24*i+24] != previous[24*i:24*i+24]}
        assert changed <= allowed, (label, len(changed-allowed))
        if label != "cut":
            assert changed and len(data) == len(previous)
            assert idx == topology
        else:
            assert not changed and len(data) == len(original)+3*24 and len(idx) == len(topology)+6*12
            before = set(TRI.iter_unpack(topology))
            before.difference_update(TRI.iter_unpack(idx))
            # Only the selected triangle and its three edge neighbors may be retriangulated.
            assert len(before)==4, len(before)
            report["original_triangles_replaced"] = len(before)
        report[label] = dict(affected=len(changed), unchanged=len(previous)//24-len(changed),
                             vertices=len(data)//24, triangles=len(idx)//12)
        return data

    with PolykeelSession() as pk:
        pk.load_mesh(positions, triangles)
        allowed = {middle+y*n+x for y in range(-4,5) for x in range(-4,5) if x*x+y*y<16}
        start=perf_counter()
        pk.edit_mesh().soft_move(f"v:{middle}", [0,0,.4], 2).commit()
        report["move_seconds"] = perf_counter()-start
        moved = checked_save("move", original, allowed)
        assert XYZ.unpack_from(moved,middle*24)[2]==.4
        assert abs(XYZ.unpack_from(moved,(middle+3)*24)[2]-.2)<1e-9
        selected = [middle+y*n+x for y in range(-4,5) for x in range(5)]
        start=perf_counter()
        pk.edit_mesh().height_stamp(Sel.vertices.indices(selected),image,center=[0,0,0],
            direction=[0,0,1],up=[0,1,0],size=[8,8],height=.2,falloff=.5).commit()
        report["stamp_seconds"] = perf_counter()-start
        stamped=checked_save("stamp",moved,set(selected))
        assert XYZ.unpack_from(stamped, middle*24)[2]>.54
        assert XYZ.unpack_from(stamped, (middle+4)*24)[2]==0
        first=2*256*(n-1)+2*256
        start=perf_counter()
        pk.edit_mesh().subdivide_face(first).commit()
        report["cut_seconds"]=perf_counter()-start
        checked_save("cut",stamped,set())
        views=dict(isolate=True,context_rings=1,style="lit_wire",size=384,out_dir=out/"views")
        capture=pk.capture(f"mesh/v:{middle}", "iso_fr", **views)
        assert pk.capture(f"mesh/v:{middle}", "iso_fr", **views)["reused_images"]==1
        report["camera"]=capture["cameras"][0]
        report["view"]=capture["paths"][0]
    assert positions.read_bytes()==original and triangles.read_bytes()==topology
    report["source_intact"]=True
    report["sha256"]=sha256(original+topology).hexdigest()
    (out/"evidence.json").write_text(json.dumps(report,indent=2),encoding="utf-8")
    print(json.dumps(report))


if __name__=="__main__":
    verify(Path(sys.argv[1]).resolve())
