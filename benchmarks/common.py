"""Shared, stdlib-only Polykeel benchmark runner.

    run_benchmark(scene, out, complexity=100, captures={
        "hero": dict(direction="iso_fr", preset="showcase1080"),
        "detail": dict(target="dial", isolate=True, preset="vision512"),
    })

One output directory per level. Timings are single wall-clock samples in ms.
"""
from __future__ import annotations

import filecmp
import hashlib
import itertools
import json
import math
from pathlib import Path
import platform
import re
import shutil
import struct
import sys
import time

SDK = Path(__file__).resolve().parents[1] / "sdk" / "python"
if str(SDK) not in sys.path:
    sys.path.insert(0, str(SDK))
from polykeel import Geo, PolykeelSession, Scene


def timed(fn, *args, **kwargs):
    start = time.perf_counter_ns()
    result = fn(*args, **kwargs)
    return result, (time.perf_counter_ns() - start) / 1_000_000


def _require(ok, message):
    if not ok:
        raise ValueError(message)


def _name(name):
    _require(name and Path(name).name == name and name not in (".", "..")
             and not any(c in name for c in "/\\:"), f"invalid output name {name!r}")
    return name


def _read(path):
    return json.loads(Path(path).read_text(encoding="utf-8"))


def save_metrics(out_dir, metrics):
    path = Path(out_dir) / "metrics.json"
    path.parent.mkdir(parents=True, exist_ok=True)
    _require(not path.is_symlink(), "unexpected metrics symlink")
    path.write_text(json.dumps(metrics, indent=2, ensure_ascii=False, allow_nan=False,
                               default=str) + "\n", encoding="utf-8")
    return path


def planar_redundancy(report):
    """Weight each evaluated placement by triangle count, including instances."""
    rows = report["planar_redundancy"]
    total = sum(r["total_triangles"] for r in rows.values())
    redundant = sum(r["redundant_triangles"] for r in rows.values())
    return dict(total_triangles=total, redundant_triangles=redundant,
                redundancy_ratio=redundant / total if total else 0.0,
                by_part={p: r["redundancy_ratio"] for p, r in rows.items()})


def capture(pk, out_dir, name, target, direction="iso_fr", preset="quick384",
            style="textured_lit", **options):
    """Capture one PNG, checking its header and recording the actual camera and adapter."""
    out = Path(out_dir).resolve()
    dest = out / (_name(name) + ".png")
    req = dict(target=target, preset=preset, style=style, **options)
    if "views" not in req:
        req["direction"] = direction
    if req.get("projection") == "auto":
        del req["projection"]
    result, ms = timed(pk.inspect, req, out_dir=out)
    src, = (Path(p).resolve() for p in result["paths"])
    _require(src.parent.parent == out and src.parent.name.startswith("capture-"),
             "unexpected capture path")
    data = src.read_bytes()
    _require(data[:8] == b"\x89PNG\r\n\x1a\n" and
             struct.unpack(">II", data[16:24]) == (result["width"], result["height"]),
             f"invalid PNG for {name}")
    src.replace(dest)
    src.parent.rmdir()
    return dict(path=dest.name, request=req, elapsed_ms=ms, sha256=hashlib.sha256(data).hexdigest(),
                **{k: result[k] for k in ("width", "height", "revision", "adapter", "backend",
                                           "drawn_instances", "cameras", "warnings", "samples")})


def _glb(path):
    """Read the flat, indexed GLB emitted by Polykeel without copying its BIN chunk."""
    with Path(path).open("rb") as f:
        magic, version, size, length, kind = struct.unpack("<4sIII4s", f.read(20))
        _require((magic, version, size, kind) == (b"glTF", 2, Path(path).stat().st_size, b"JSON")
                 and length <= size - 28, "invalid GLB header")
        doc = json.loads(f.read(length))
        length, kind = struct.unpack("<I4s", f.read(8))
        _require(kind == b"BIN\0" and f.tell() + length == size, "invalid GLB binary chunk")
        return doc, f.tell()


def glb_stats(path):
    doc, _ = _glb(path)
    meshes, nodes = doc["meshes"], doc["nodes"]
    _require({n["mesh"] for n in nodes} == set(range(len(meshes))), "invalid mesh references")
    counts = []
    for mesh in meshes:
        total = 0
        for prim in mesh["primitives"]:
            count = doc["accessors"][prim["indices"]]["count"]
            _require(prim.get("mode", 4) == 4 and count % 3 == 0, "invalid triangle indices")
            total += count // 3
        counts.append(total)
    return dict(unique_meshes=len(meshes), node_count=len(nodes), bytes=Path(path).stat().st_size,
                triangles=sum(counts[n["mesh"]] for n in nodes))


def _bounds_error(a, b):
    return max(math.dist(a[key], b[key]) for key in ("min", "max"))


def _rotated_bounds(path):
    # query() transforms local bounding boxes. A flattened GLB import bounds actual
    # vertices instead. If those disagree, verify BOTH boxes independently.
    doc, binary = _glb(path)
    boxes = [dict(min=[math.inf]*3, max=[-math.inf]*3) for _ in range(2)]
    with Path(path).open("rb") as f:
        for node in doc["nodes"]:
            x, y, z, w = node["rotation"]
            rows = ((1-2*(y*y+z*z), 2*(x*y-z*w), 2*(x*z+y*w)),
                    (2*(x*y+z*w), 1-2*(x*x+z*z), 2*(y*z-x*w)),
                    (2*(x*z-y*w), 2*(y*z+x*w), 1-2*(x*x+y*y)))
            local_min, local_max = [math.inf]*3, [-math.inf]*3
            for prim in doc["meshes"][node["mesh"]]["primitives"]:
                acc = doc["accessors"][prim["attributes"]["POSITION"]]
                view = doc["bufferViews"][acc["bufferView"]]
                _require((acc["componentType"], acc["type"], view.get("byteStride", 12))
                         == (5126, "VEC3", 12), "unexpected GLB vertex layout")
                f.seek(binary + view.get("byteOffset", 0) + acc.get("byteOffset", 0))
                points = struct.iter_unpack("<3f", f.read(12 * acc["count"]))
                local_min = list(map(min, local_min, acc["min"]))
                local_max = list(map(max, local_max, acc["max"]))
                for box, vertices in zip(boxes, (itertools.product(*zip(local_min, local_max)), points)):
                    for point in vertices:
                        a, b, c = (u*v for u, v in zip(point, node["scale"]))
                        for i, (r, s, t) in enumerate(rows):
                            p = node["translation"][i] + r*a + s*b + t*c
                            box["min"][i] = min(p, box["min"][i])
                            box["max"][i] = max(p, box["max"][i])
    return boxes


def reimport_glb(path, triangles, bounds, *, exe_path=None, tolerance=1e-5):
    """Read the published GLB in a new session, with no repair, pivot or scale changes."""
    path = Path(path).resolve()
    scene = Scene("ReadBack").resource("glb", path.name, kind="mesh")
    scene.part("model", Geo.import_mesh("glb"))
    with PolykeelSession(exe_path, path.parent) as reader:
        reader.load_inline(scene, base_dir=path.parent)
        build, ms = timed(reader.build)
        actual = reader.query()["bounds"]
    _require(build["total_triangles"] == triangles, "GLB reimport triangle mismatch")
    delta = error = _bounds_error(bounds, actual)
    if delta > tolerance:
        conservative, tight = _rotated_bounds(path)
        error = max(_bounds_error(bounds, conservative), _bounds_error(actual, tight))
    _require(error <= tolerance, f"GLB bounds error {error:g} m exceeds {tolerance:g} m")
    return dict(triangles=triangles, bounds_m=actual, build_ms=ms, max_bound_error_m=error,
                scene_bound_delta_m=delta, tolerance_m=tolerance)


def _generation(out, manifest, names):
    job = manifest.get("job_id", "")
    if manifest.get("status") != "completed" or not re.fullmatch(r"pk-\d+-\d+-\d+", job):
        return None
    folder = out / job
    if not folder.is_dir() or folder.resolve() != folder or set(p.name for p in folder.iterdir()) != names:
        return None
    sizes = {o["path"]: o["bytes"] for o in manifest["outputs"]}
    if set(sizes) != {f"{job}/{name}" for name in names}:
        return None
    if all(p.is_file() and not p.is_symlink() and p.stat().st_size == sizes[f"{job}/{p.name}"]
           for p in folder.iterdir()):
        return folder
    return None


def cleanup_previous(out_dir, previous, base_name):
    """Only retire a superseded generation with intact stable copies and no live manifest."""
    out = Path(out_dir).resolve()
    names = {_name(base_name) + s for s in (".glb", ".meta.json", ".report.json")}
    folder = _generation(out, previous, names)
    current = out / (base_name + ".build.json")
    if not folder or not current.is_file() or not _generation(out, _read(current), names):
        return None
    if any(_read(p).get("job_id") == folder.name for p in out.glob("*.build.json")):
        return None
    if not all((out/n).is_file() and not (out/n).is_symlink()
               and filecmp.cmp(folder/n, out/n, shallow=False) for n in names):
        return None
    for name in names:
        (folder/name).unlink()
    folder.rmdir()
    return folder.name


def compile_glb(pk, out_dir, base_name, *, query=None, tolerance=1e-5):
    out = Path(out_dir).resolve()
    manifest = out / (_name(base_name) + ".build.json")
    previous = _read(manifest) if manifest.is_file() else {}
    query = pk.query() if query is None else query
    result, ms = timed(pk.compile, out, base_name=base_name, format="glb", preset="gltf")
    now = _read(manifest)
    names = {base_name + s for s in (".glb", ".meta.json", ".report.json")}
    folder = _generation(out, now, names)
    _require(folder and now == result["manifest"] and now["job_id"] == result["job_id"],
             "incomplete or superseded GLB publication")
    path = folder / (base_name + ".glb")
    stats = glb_stats(path)
    _require(stats["node_count"] == len(query["parts"]), "GLB placement count mismatch")
    _require(stats["triangles"] == sum(p["triangles"] for p in query["parts"]),
             "GLB triangle count mismatch")
    readback = reimport_glb(path, stats["triangles"], query["bounds"],
                            exe_path=pk.exe_path, tolerance=tolerance)
    _require(_read(manifest) == now, "GLB publication changed during readback")
    removed = cleanup_previous(out, previous, base_name)
    for name in names:
        _require(not (out/name).is_symlink(), f"unexpected symlink {name}")
        shutil.copyfile(folder/name, out/name)
    return dict(elapsed_ms=ms, job_id=folder.name, version=now["polykeel_version"],
                path=path.name, losses=result["losses"], glb=stats, reimport=readback, removed=removed)


def run_benchmark(scene, out_dir, *, base_name=None, complexity=None, captures=None,
                  exe_path=None, base_dir=None, tolerance=1e-5):
    """Run one fresh session. Pass captures={} to skip rendering."""
    out = Path(out_dir).resolve()
    out.mkdir(parents=True, exist_ok=True)
    doc = scene.to_dict() if isinstance(scene, Scene) else scene
    base_name = base_name or doc["scene_id"]
    metrics = dict(complexity=complexity, scene_id=doc["scene_id"], nodes=len(doc["nodes"]),
                   python=platform.python_version(), system=platform.platform(),
                   timing="Wall ms, n=1, fresh stdio build, warm captures, fresh GLB import")
    with PolykeelSession(exe_path, out) as pk:
        load, metrics["load_ms"] = timed(pk.load_inline, doc, base_dir=base_dir or out)
        metrics["input_hash"] = load["input_hash"]
        build, metrics["build_ms"] = timed(pk.build)
        check, metrics["check_ms"] = timed(pk.check)
        _require(check["passed"], check["diagnostics"])
        query = pk.query()
        metrics.update(triangles=build["total_triangles"], vertices=build["total_vertices"],
                       parts=len(query["parts"]), bounds_m=query["bounds"],
                       planar_redundancy=planar_redundancy(check), checks=check["checks_run"],
                       diagnostics=check["diagnostics"])
        # A list target accepts PartIds only. Bounds include every instance and reference.
        targets = query["bounds"]
        if captures is None:
            captures = {"quick": {}}
        metrics["captures"] = {name: capture(pk, out, name, **{"target": targets, **options})
                               for name, options in captures.items()}
        metrics["compile"] = compile_glb(pk, out, base_name, query=query, tolerance=tolerance)
    save_metrics(out, metrics)
    return metrics
