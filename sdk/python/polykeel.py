"""PolyKeel Python SDK. Build a local DAG and send Scene v1 JSON over stdio.

    scene = Scene("Stand")
    scene.part("base", Geo.box([1, .1, 1])).finish(.01).smooth(45)
    with PolykeelSession() as pk:
        pk.load_inline(scene.to_dict())
        print(pk.capture("base", "iso_fr")["paths"])
"""

from __future__ import annotations

from dataclasses import dataclass, replace

import json
import math
import os
import re
from pathlib import Path
import subprocess
import struct
import tempfile
from types import MappingProxyType
from uuid import uuid4


__version__ = "0.1.0"
SDK_REVISION = 1


class CompatibilityError(RuntimeError):
    """The executable cannot serve this SDK. No extra probe on normal jobs."""

    def __init__(self, exe, detail):
        super().__init__(
            f"PolyKeel SDK/CLI mismatch at {exe}: {detail}. "
            f"Expected PolyKeel {__version__}, sdk_revision {SDK_REVISION}, v1. "
            "Run polykeel describe --json and refresh the executable and "
            "sdk/python/polykeel.py from the same build, then restart the session."
        )


def _compatible(exe, response, *, session=False, require=()):
    if not isinstance(response, dict):
        raise CompatibilityError(exe, "expected a JSON object")
    key = "protocol_version" if session else "interface_version"
    if (response.get("tool") != "polykeel" or response.get(key) != 1
            or response.get("version") != __version__
            or response.get("sdk_revision") != SDK_REVISION):
        raise CompatibilityError(exe, f"got {response.get('tool', '?')} "
                                 f"{response.get('version', '?')}, "
                                 f"sdk_revision {response.get('sdk_revision', 'missing')}, "
                                 f"{key} {response.get(key, 'missing')}")
    available = response.get("capabilities" if session else "features", [])
    if not isinstance(available, list) or not all(isinstance(k, str) for k in available):
        raise CompatibilityError(exe, "invalid feature list")
    missing = set([require] if isinstance(require, str) else require).difference(available)
    if missing:
        raise CompatibilityError(exe, "missing " + ", ".join(sorted(missing)))
    return response


def describe(exe_path=None, *, require=()):
    """Read actual one-shot capabilities once, without loading a scene or GPU."""
    exe = exe_path or _executable()
    call = subprocess.run([exe, "describe", "--json"], capture_output=True, encoding="utf-8")
    try:
        info = json.loads(call.stdout)
    except ValueError as exc:
        raise CompatibilityError(exe, f"describe --json unavailable (exit {call.returncode})") from exc
    if call.returncode:
        raise CompatibilityError(exe, f"describe --json failed (exit {call.returncode})")
    return _compatible(exe, info, require=require)


def _fields(**values):
    return {key: value for key, value in values.items() if value is not None}


def _executable():
    root = Path(__file__).resolve().parents[2]
    name = "polykeel.exe" if os.name == "nt" else "polykeel"
    for folder in (root/"target"/"release", root/"target"/"debug", root):
        path = folder / name
        if path.is_file():
            return path
    raise FileNotFoundError(f"No {name} at {root} or in target/release or target/debug. "
                            "Build polykeel-cli or specify exe_path.")


class PolykeelError(RuntimeError):
    def __init__(self, error):
        super().__init__(error["message"])
        self.code = error["code"]
        self.data = error.get("data")
        self.field = error.get("field")
        native = self.data.get("code") if isinstance(self.data, dict) else None
        self.native_code = error.get("native_code", native)
        self.retryable = error.get("retryable")


def check_glb(path, *, require_uv=(), allow_open=(), budgets=None,
              scene=None, checks=None, output_dir=None, exe_path=None):
    """Run the read-only Keel check job. Return the envelope even on a failed verdict.

    Paths are relative to the calling process. Pass a scene file for its declared
    checks and a fresh output_dir to retain all part costs and findings.
    """
    def names(value):
        return [value] if isinstance(value, str) else list(value)

    params = _fields(budgets=budgets, require_uv=names(require_uv), allow_open=names(allow_open),
                     checks=None if checks is None else names(checks))
    return _job("check", _fields(glb=path, scene=scene), params, output_dir, exe_path)


def check_asset(path, *, output_dir=None, exe_path=None, **review):
    """Read one OBJ, GLB, indexed JSON path or small dict. output_dir retains review.json."""
    response = _job("check", {"asset": path}, {"review": review}, output_dir, exe_path)
    return dict(response["result"], passed=response["passed"], findings=response["diagnostics"])


def inspect_asset(path, output_dir, *, exe_path=None, **preview):
    """Capture one asset and optional comparison variants. Return paths and camera manifest."""
    response = _job("inspect", {"asset": path}, {"preview": preview}, output_dir, exe_path)
    info = response["result"]
    manifest = Path(output_dir) / info["captures"]
    captures = json.loads(manifest.read_bytes())["captures"]
    paths = [str(manifest.parent / c[k]) for c in captures
             for k in ("path", "diff", "reference") if k in c]
    return dict(paths=paths, manifest=str(manifest), adapter=info["adapter"],
                backend=info["backend"], warnings=info["warnings"])


def _job(op, inputs, params, output_dir, exe_path):
    job = _fields(interface_version=1, request_id=uuid4().hex, params=params,
                  inputs=inputs, output_dir=output_dir)
    exe = exe_path or _executable()
    call = subprocess.run([exe, op, "--request", "-", "--json"],
                          input=json.dumps(job, default=os.fspath, allow_nan=False),
                          encoding="utf-8", capture_output=True)
    try:
        result = json.loads(call.stdout)
    except ValueError as e:
        raise CompatibilityError(exe, f"missing {op} response (exit {call.returncode})") from e
    _compatible(exe, result)
    if result.get("operation") != op or result.get("request_id") != job["request_id"]:
        raise RuntimeError(f"Unexpected {op} response")
    if result.get("ok") is False and call.returncode in (1, 2) and result.get("passed") is None:
        raise PolykeelError(result["error"])
    valid = ((call.returncode in (0, 3) and result.get("passed") is (call.returncode == 0))
             if op == "check" else call.returncode == 0)
    if result.get("ok") is not True or not valid:
        raise RuntimeError(f"Unexpected {op} result or exit status")
    return result


def _finite_components(values, size, name):
    if not isinstance(values, (tuple, list)) or len(values) != size or any(
            type(v) not in (int, float) or not math.isfinite(v) for v in values):
        raise ValueError(f"expected {size} finite numbers for {name}")
    return tuple(values)


def _unit_rotation(values):
    q = _finite_components(values, 4, "rotation_xyzw")
    if abs(math.hypot(*q) - 1) > 1e-7:
        raise ValueError("expected a unit quaternion")
    return q


@dataclass(frozen=True)
class PathPlacement:
    """World position and distance in metres. None keeps the part's rotation."""
    distance: float
    position: tuple[float, float, float]
    rotation_xyzw: tuple[float, float, float, float] | None = None

    def __post_init__(self):
        if type(self.distance) not in (float, int) or not math.isfinite(self.distance) or self.distance < 0:
            raise ValueError("distance must be finite and nonnegative")
        object.__setattr__(self, "position", _finite_components(self.position, 3, "position"))
        if self.rotation_xyzw is not None:
            object.__setattr__(self, "rotation_xyzw", _unit_rotation(self.rotation_xyzw))


@dataclass(frozen=True)
class SurfacePlacement:
    """World pose, uniform source-scale multiplier and evaluated polygon index."""
    position: tuple[float, float, float]
    rotation_xyzw: tuple[float, float, float, float]
    scale: float
    face: int

    def __post_init__(self):
        object.__setattr__(self, "position", _finite_components(self.position, 3, "position"))
        object.__setattr__(self, "rotation_xyzw", _unit_rotation(self.rotation_xyzw))
        if _number(self.scale, "scale") <= 0 or type(self.face) is not int or self.face < 0:
            raise ValueError("expected positive scale and a nonnegative face index")


@dataclass(frozen=True)
class ScatterResult:
    """Pass this iterable directly to place_instances after checking shortfall."""
    placements: tuple[SurfacePlacement, ...]
    area_m2: float
    requested: int
    attempts: int
    shortfall: int

    def __iter__(self):
        return iter(self.placements)

    def __len__(self):
        return len(self.placements)


class PolykeelSession:
    """A synchronous client owning one warm stdio process. Use as a context manager."""

    def __init__(self, exe_path=None, artifact_dir=None, idle_timeout_secs=120):
        self.exe_path = exe_path or _executable()
        self.artifact_dir = artifact_dir
        self.idle_timeout_secs = idle_timeout_secs
        self._proc = None
        self._seq = 0
        self.scene_id = None
        self.revision = self.review_revision = 0
        self.refs = _References(self)

    def __enter__(self):
        if self._proc is None:
            args = [self.exe_path, "serve", "--stdio", "--idle-timeout-secs",
                    str(self.idle_timeout_secs)]
            if self.artifact_dir is not None:
                args.extend(["--artifact-dir", self.artifact_dir])
            # This client never has concurrent requests. Older v1 executables
            # ignore the child-only hint and keep their regular supervisor.
            env = os.environ.copy()
            env.setdefault("POLYKEEL_STDIO_SEQUENTIAL", "1")
            self._proc = subprocess.Popen(
                args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env,
                encoding="utf-8", errors="strict",
            )
            try:
                try:
                    description = self.describe()
                except (EOFError, BrokenPipeError, ValueError, PolykeelError) as exc:
                    raise CompatibilityError(self.exe_path, f"stdio negotiation failed ({exc})") from exc
                _compatible(self.exe_path, description, session=True,
                            require=("check_asset", "inspect_asset", "loft_preserve_samples"))
                self._capabilities = frozenset(description.get("capabilities", ()))
            except BaseException:
                self._stop()
                raise
        return self

    def __exit__(self, exc_type, exc, tb):
        self.close()

    def _rpc(self, method, **params):
        if self._proc is None:
            self.__enter__()
        self._seq += 1
        request = dict(jsonrpc="2.0", id=self._seq, method=method, params=params)
        line = json.dumps(request, ensure_ascii=False, allow_nan=False,
                          separators=(",", ":"), default=os.fspath)
        self._proc.stdin.write(line + "\n")
        self._proc.stdin.flush()
        line = self._proc.stdout.readline()
        if not line:
            raise EOFError("Polykeel closed the output pipe")
        response = json.loads(line)
        if response.get("id") != self._seq or response.get("jsonrpc") != "2.0":
            raise RuntimeError("Unexpected Polykeel response")
        if "error" in response:
            raise PolykeelError(response["error"])
        return response["result"]

    def describe(self):
        return self._rpc("describe", protocol_versions=[1])

    def sample_path(self, path, *, spacing=None, count=None, closed=None,
                    orientation="keep", forward="+Z", tolerance=.0005):
        """Read ordered PathPlacement records without loading or modifying a scene.

        Supply spacing in metres or a count. Paths are world XYZ points or a scene
        path dict. Use keep, upright (+Y up) or tangent and a signed local forward axis.
        """
        if self._proc is None:
            self.__enter__()
        if "sample_path" not in self._capabilities:
            raise RuntimeError("This CLI lacks sample_path. Rebuild polykeel-cli or set exe_path.")
        if isinstance(forward, str):
            forward = forward.upper()
            if forward in ("X", "Y", "Z"):
                forward = "+" + forward
        records = self._rpc("sample_path", path=_curve(path), orientation=orientation,
                            forward=forward, tolerance=tolerance,
                            **_fields(spacing=spacing, count=count, closed=closed))
        return tuple(PathPlacement(**record) for record in records)

    def scatter_surface(self, part, *, faces=None, count=None, density=None, seed=0,
                        min_distance=0, align_normal=True, scale=(1, 1),
                        rotation_deg=(0, 0), max_attempts=None):
        """Sample one evaluated placement. Density is points/m² and separation is 3D metres.

        Return a ScatterResult with absolute rotations, uniform scale multipliers
        and a bounded attempt count. No instances are created by this query.
        """
        if self._proc is None:
            self.__enter__()
        if "scatter_surface" not in self._capabilities:
            raise RuntimeError("This CLI lacks scatter_surface. Rebuild polykeel-cli or set exe_path.")
        out = self._rpc("scatter_surface", part=_part_id(part), revision=self.revision,
                        seed=seed, min_distance=min_distance, align_normal=align_normal,
                        scale=scale, rotation_deg=rotation_deg,
                        **_fields(faces=faces, count=count, density=density, max_attempts=max_attempts))
        out["placements"] = tuple(SurfacePlacement(**p) for p in out["placements"])
        return ScatterResult(**out)

    def _load(self, replace, base_revision, **source):
        if base_revision is None and replace and self.scene_id is not None:
            base_revision = self.revision
        result = self._rpc("load", **_fields(**source, replace=replace, base_revision=base_revision))
        self.scene_id = result["scene_id"]
        self.revision = result["revision"]
        self.review_revision = 0
        return result

    def load_path(self, path, replace=True, base_revision=None):
        return self._load(replace, base_revision, path=path)

    def load_inline(self, scene_dict, base_dir=None, replace=True, base_revision=None):
        if isinstance(scene_dict, SceneBuilder):
            scene_dict = scene_dict.to_dict()
        return self._load(replace, base_revision, inline=scene_dict, base_dir=base_dir)

    def load_asset(self, source, *, replace=True, base_revision=None):
        """Keep a read-only file or indexed dict for repeated QA and inspection."""
        return self._load(replace, base_revision, asset=source)

    def check_asset(self, *, details=False, **review):
        """Re-evaluate intent against cached measurements of the loaded asset."""
        return self._rpc("check", review=review, details=details, revision=self.revision)

    def inspect_asset(self, out_dir, *, source=None, **preview):
        """Capture to a fresh directory. With source, load and inspect in one call.

        A successful source capture replaces the subject. Without source, reuse
        the current subject, GPU buffers and any matching preview images.
        """
        if source is not None:
            if self._proc is None:
                self.__enter__()
            if "load_preview" not in self._capabilities:
                raise CompatibilityError(self.exe_path, "missing load_preview, use load_asset first")
            result = self._load(True, None, asset=source, preview=preview, out_dir=out_dir)
            return result["captures"]
        return self._rpc("inspect", preview=preview, out_dir=out_dir, revision=self.revision)

    def asset_faces(self, *faces):
        """Return source records for up to 64 zero-based triangle IDs."""
        return self._rpc("query", kind="asset_faces", faces=faces)["faces"]

    def load_mesh(self, positions, triangles, *, edges=None, part_id="mesh", prepare=True,
                  replace=True, base_revision=None):
        """Open a single resident indexed net. Accept triples, contiguous
        buffers, or paths to little-endian float64 xyz and uint32 triangles.
        Optional loose edges are pairs of uint32 vertex indices.
        Files may be released once this returns. No NumPy dependency.
        """
        def buffer(data, kind, path, width=3):
            if isinstance(data, (str, os.PathLike)):
                return Path(data).resolve(strict=True)
            try:
                view = memoryview(data)
            except TypeError:
                view = None
            with path.open("wb") as output:
                if (view is not None and view.ndim == 2 and view.shape[1] == width
                        and hasattr(data, "astype") and hasattr(data, "dtype")):
                    if kind == "I" and (data.dtype.kind not in "ui" or
                                        data.size and data.dtype.str not in ("<u4", ">u4") and
                                        (int(data.min()) < 0 or int(data.max()) >= 2**32)):
                        raise ValueError("indices must be unsigned 32-bit integers")
                    if kind == "d" and data.dtype.kind not in "iuf":
                        raise ValueError("positions must contain real numbers")
                    view = memoryview(data.astype("<" + kind, order="C", copy=False))
                if (view is not None and view.c_contiguous
                        and (view.format in (kind, "<" + kind) or view.ndim == 1 and view.format == "B")
                        and (view.ndim == 1 or view.ndim == 2 and view.shape[1] == width)
                        and struct.pack("=I", 1) == struct.pack("<I", 1)):
                    output.write(view)
                else:
                    record = struct.Struct(f"<{width}{kind}")
                    for row in data:
                        output.write(record.pack(*row))
            return path

        with tempfile.TemporaryDirectory(prefix="polykeel-mesh-") as folder:
            root = Path(folder).resolve()
            mesh = dict(part=part_id, prepare=prepare,
                        positions=buffer(positions, "d", root / "vertices.f64"),
                        triangles=buffer(triangles, "I", root / "faces.u32"))
            if edges is not None:
                mesh["edges"] = buffer(edges, "I", root / "edges.u32", 2)
            return self._load(replace, base_revision, mesh=mesh)

    def save_mesh(self, out_dir):
        """Write geometry buffers for load_mesh. Compacts IDs, triangulates
        polygons and retains loose edges. Tags and editing history are omitted.
        """
        return self._rpc("compile", out_dir=Path(out_dir).resolve(), format="buffers",
                         revision=self.revision)

    def edit_mesh(self, part_id=None, *, operation_id=None):
        """Accumulate direct edits and publish them with one commit()."""
        return self.edit(self.scene_id, self.revision, operation_id or uuid4().hex).part(
            _part_id(part_id if part_id is not None else self.scene_id))

    def build(self, revision=None):
        return self._rpc("build", **_fields(revision=revision))

    def query(self, kind="parts", **options):
        result = self._rpc("query", **_fields(kind=kind, **options))
        self.review_revision = result["review_revision"]
        return result

    def select(self, part_id, selector):
        """Select across this part and its instances, retaining per-placement results."""
        part_id = _part_id(part_id)
        # Session::query evaluates a SelectorAst before considering QueryRequest.part.
        scope = dict(selector.get("scope", {}))
        if "parts" in scope and part_id not in scope["parts"]:
            raise ValueError("part outside selector scope")
        scope["parts"] = [part_id]
        result = self.query("select", part=part_id, selector=dict(selector, scope=scope))
        hits = result["selections"]
        result["count"] = sum(len(hit["indices"]) for hit in hits)
        stats = [hit["edge_stats"] for hit in hits if "edge_stats" in hit]
        result["edge_stats"] = None
        if stats:
            result["edge_stats"] = {
                **{k: sum(s[k] for s in stats) for k in ("convex", "concave", "boundary")},
                **{k: min(s[k] for s in stats) for k in ("min_length", "suggested_max_width")},
            }
        return result

    def pick(self, part_id, selector):
        """Freeze a nonempty selection as a revision-checked edit target."""
        part_id = _part_id(part_id)
        result = self.select(part_id, selector)
        rows = result["selections"]
        if len(rows) != 1 or rows[0]["part"] != part_id:
            raise ValueError("pick requires one nonempty selection on the owning part")
        row = rows[0]
        if row["domain"] not in ("vertex", "edge", "face"):
            raise ValueError("pick requires a vertex, edge or face selector")
        return dict(part=part_id, revision=result["revision"], snapshot_hash=row["snapshot_hash"],
                    kind=row["domain"], indices=row["indices"])

    def patch(self, request=None, *, expand=False, dry_run=False, artifact_dir=None, **fields):
        params = dict(request or {}, **fields)
        if expand:
            params["expand"] = True
        if dry_run:
            params["dry_run"] = True
        if artifact_dir is not None:
            params["artifact_dir"] = artifact_dir
        result = self._rpc("patch", **params)
        if result.get("applied"):
            # A replay can return an earlier successful revision.
            self.revision = max(self.revision, result.get("new_revision", 0))
            self.review_revision = max(self.review_revision, result.get("new_review_revision", 0))
        return result

    def _require_prefabs(self):
        if self._proc is None:
            self.__enter__()
        if "nested_prefabs" not in self._capabilities:
            raise CompatibilityError(self.exe_path, "missing nested_prefabs")

    def prefab_edit(self, operation_id=None):
        """Batch placement edits with ordinary part edits in one transaction."""
        self._require_prefabs()
        return self.edit(self.scene_id, self.revision, operation_id or uuid4().hex)

    def override(self, target, *, dry_run=False, **changes):
        """Change fields on one placement. Use node={"size": [...]} for a generator."""
        return self.prefab_edit().override(target, **changes).commit(dry_run=dry_run)

    def list_overrides(self, target=None, *, offset=0, limit=8):
        """Read a bounded page of local differences and source conflicts."""
        self._require_prefabs()
        return self._rpc("query", **_fields(kind="list_overrides", target=target,
                                            offset=offset, limit=limit))

    def revert_override(self, target, field=None, *, dry_run=False):
        return self.prefab_edit().revert_override(target, field).commit(dry_run=dry_run)

    def apply_override(self, target, field=None, *, to, source_hash=None, dry_run=False):
        """Promote to the source at reference path to. Save the new graph with save_scene."""
        edit = self.prefab_edit().apply_override(target, field, to=to, source_hash=source_hash)
        return edit.commit(dry_run=dry_run)

    def unpack(self, target, *, dry_run=False):
        return self.prefab_edit().unpack(target).commit(dry_run=dry_run)

    def unpack_all(self, target, *, dry_run=False):
        return self.prefab_edit().unpack_all(target).commit(dry_run=dry_run)

    def make_unique(self, target, name, *, dry_run=False):
        return self.prefab_edit().make_unique(target, name).commit(dry_run=dry_run)

    def create_variant(self, target, name, *, dry_run=False):
        return self.prefab_edit().create_variant(target, name).commit(dry_run=dry_run)

    def edit_group(self, target, ops, *, dry_run=False):
        return self.prefab_edit().edit_group(target, ops).commit(dry_run=dry_run)

    def save_scene(self, out_dir):
        """Atomically publish an editable scene and changed sources to a fresh directory."""
        self._require_prefabs()
        return self._rpc("compile", format="scene", output_dir=out_dir, revision=self.revision)

    def patch_compact(self, request=None, **options):
        return self.patch(request, **options)

    def review_patch(self, request=None, **options):
        return self.patch(request, **options)

    def edit(self, scene_id, base_revision, operation_id):
        return Edit(self, scene_id, base_revision, operation_id)

    def check(self, scope="all", checks=None, **options):
        return self._rpc("check", **_fields(scope=scope, checks=checks, **options))

    def inspect(self, request=None, out_dir=None, **options):
        params = dict(request or {}, **options)
        if out_dir is not None:
            params["out_dir"] = out_dir
        return self._rpc("inspect", **params)

    def capture(self, target, direction="iso_fr", preset="quick384", **options):
        return self.inspect(_capture(target, direction, preset=preset, **options))

    def compile(self, out_dir, base_name=None, format="glb", preset="gltf", pivot="preserve",
                embed_textures=True, uv_handoff=None, bake_handoff=None, **options):
        return self._rpc("compile", **_fields(
            out_dir=out_dir, base_name=base_name, format=format, preset=preset, pivot=pivot,
            embed_textures=embed_textures, uv_handoff=uv_handoff, bake_handoff=bake_handoff,
            **options))

    def status(self):
        return self._rpc("status")

    def close_scene(self):
        result = self._rpc("close", scope="scene")
        self.scene_id = None
        self.revision = self.review_revision = 0
        return result

    def _stop(self):
        proc, self._proc = self._proc, None
        self.scene_id = None
        self.revision = self.review_revision = 0
        try:
            try:
                proc.stdin.close()
            except BrokenPipeError:
                pass
            try:
                proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()
                raise
        finally:
            proc.stdout.close()

    def close(self):
        if self._proc is not None:
            try:
                if self._proc.poll() is None:
                    return self._rpc("close", scope="session")
            except (BrokenPipeError, EOFError):
                if self._proc.wait(timeout=5) != 0:
                    raise
            finally:
                self._stop()


class _References:
    def __init__(self, session):
        self.pk = session

    def list(self):
        return self.pk.query("reference_images")

    def _apply(self, op, **params):
        return self.pk.review_patch(
            schema_version=1, scene_id=self.pk.scene_id,
            base_review_revision=self.pk.review_revision, operation_id=uuid4().hex,
            ops=[dict(op=op, **params)])

    def add_overlay(self, id, uri, opacity=0.5, blend="alpha", depth_mode="overlay",
                    fit="contain", camera="front", projection="orthographic",
                    enabled=True, **options):
        return self._apply("add_reference_image", image=_fields(
            mode="camera_overlay", id=id, uri=uri, camera=camera, projection=projection,
            opacity=opacity, blend=blend, depth_mode=depth_mode, fit=fit, enabled=enabled,
            **options))

    def add_world_plane(self, id, uri, position=(0, 0, 0), rotation_xyzw=(0, 0, 0, 1),
                        width=1, height=None, opacity=0.5, depth_mode="behind",
                        enabled=True, **options):
        return self._apply("add_reference_image", image=_fields(
            mode="world_plane", id=id, uri=uri, position=position, rotation_xyzw=rotation_xyzw,
            width=width, height=height, opacity=opacity, enabled=enabled, depth_mode=depth_mode,
            **options))

    def update(self, id, changes=None, **options):
        return self._apply("update_reference_image", id=id, changes=dict(changes or {}, **options))

    def remove(self, id):
        return self._apply("remove_reference_image", id=id)

    def clear(self):
        return self._apply("clear_reference_images")

    def align_camera(self, camera, reference_id):
        return self._apply("align_camera", camera=camera, reference_id=reference_id)


def _capture(target, direction, **options):
    if options.get("projection") == "auto":
        del options["projection"]
    return _fields(target=target, direction=direction, **options)


def _target(part, target):
    if isinstance(target, str) and target.startswith(("v:", "e:", "f:")):
        return f"{part}/{target}"
    return target


def _element(kind, value):
    """Allow a local ID or an endpoint pair wherever the domain is known."""
    if type(value) is int:
        if not 0 <= value < 2**32:
            raise ValueError("element index must be a nonnegative u32")
        return f"{kind}:{value}"
    if kind == "e" and isinstance(value, (tuple, list)):
        if len(value) != 2:
            raise ValueError("an edge needs two vertex indices")
        return Sel.edges.between(*value).expect(1)
    return value


def _identifier(value, name):
    if not isinstance(value, str) or not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_.-]*", value):
        raise ValueError(f"expected a valid {name} ID")
    return value


def _number(value, name):
    if type(value) not in (int, float) or not math.isfinite(value):
        raise ValueError(f"expected a finite number for {name}")
    return value


def _named_axis(value):
    name = value.upper() if isinstance(value, str) else ""
    if name in ("X", "Y", "Z"):
        name = "+" + name
    if name not in ("+X", "-X", "+Y", "-Y", "+Z", "-Z"):
        raise ValueError("expected a named axis")
    return name


def _direction(value):
    result = _finite_components(_axis(value), 3, "direction")
    if not any(result):
        raise ValueError("expected a nonzero direction")
    return result


def _flags(*values):
    if any(type(v) is not bool for v in values):
        raise ValueError("expected boolean flags")


class _Modifiers:
    """Shared fluent arguments for scene stacks and full-precision patch operations."""

    def smooth(self, angle_deg=45, **options):
        """Smooth shading normals without moving vertices."""
        return self._modifier("smooth_shading", None, options, angle_deg=angle_deg)

    smooth_shading = smooth

    def subdivide(self, levels=1, final_levels=None, *, target=None, **options):
        """Use target= for local linear cuts. The regular modifier applies
        Catmull-Clark with a shared topology and optional smoothing weights.
        """
        if target is not None:
            if final_levels not in (None, levels) or any(k in options for k in ("mask", "selector", "strength")):
                raise ValueError("local cuts use one target and one subdivision level")
            return self.subdivide_selected(target, levels, **options)
        final = levels if final_levels is None else final_levels
        return self._modifier("subdivide", ["sub", self.id, levels, final], options,
                              preview_levels=levels, final_levels=final,
                              scheme="catmull_clark", boundary="preserve")

    sub = subdivide

    def mesh_edit(self, *edits, **options):
        if not edits:
            raise ValueError("mesh_edit requires at least one edit")
        operations = [dict(edit) for edit in edits]
        for op in operations:
            if "target" in op:
                op["target"] = _target(self.id, op["target"])
        return self._modifier("mesh_edit", None, options, edits=operations)

    def add_vertex(self, position, **options):
        return self.mesh_edit(dict(op="add_vertex", position=position), **options)

    def move_vertex(self, target, position=None, *, translation=None, **options):
        return self.mesh_edit(_fields(op="move_vertex", target=_element("v", target), position=position,
                                      translation=translation), **options)

    def delete_vertex(self, target, *, cascade=False, **options):
        return self.mesh_edit(dict(op="delete_vertex", target=_element("v", target), cascade=cascade), **options)

    def add_edge(self, a, b, **options):
        return self.mesh_edit(dict(op="add_edge", vertices=[a, b]), **options)

    def connect_edge(self, a, b, **options):
        return self.mesh_edit(dict(op="connect_edge", vertices=[a, b]), **options)

    def delete_edge(self, target, *, cascade=False, **options):
        return self.mesh_edit(dict(op="delete_edge", target=_element("e", target), cascade=cascade), **options)

    def dissolve_edge(self, target, **options):
        return self.mesh_edit(dict(op="dissolve_edge", target=_element("e", target)), **options)

    def split_edge(self, target, t=.5, **options):
        return self.mesh_edit(dict(op="split_edge", target=_element("e", target), t=t), **options)

    def add_face(self, vertices, tags=None, **options):
        return self.mesh_edit(_fields(op="create_face", vertices=vertices, tags=tags), **options)

    create_face = add_face

    def delete_face(self, target, **options):
        return self.mesh_edit(dict(op="delete_face", target=_element("f", target)), **options)

    def tag_faces(self, target, tag, *, remove=False, **options):
        """Mark matching faces for subsequent Sel.faces.tag(tag) queries."""
        return self.mesh_edit(dict(op="tag", target=_element("f", target), tag=tag, remove=remove), **options)

    def subdivide_selected(self, target, levels=1, **options):
        """Split only these edges or faces. Preserve the original vertex positions."""
        return self.mesh_edit(dict(op="subdivide_selected", target=target, levels=levels), **options)

    def subdivide_edge(self, edge, levels=1, **options):
        return self.subdivide_selected(_element("e", edge), levels, **options)

    def subdivide_face(self, face, levels=1, **options):
        return self.subdivide_selected(_element("f", face), levels, **options)

    def bevel(self, width, segments=1, selector=None, clamp_overlap=None, **options):
        options.update(_fields(selector=selector, clamp_overlap=clamp_overlap))
        return self._modifier("edge_curve", ["bevel", self.id, width, segments], options,
                              width=width, segments=segments, profile=0)

    def round(self, width, segments=4, selector=None, clamp_overlap=None, **options):
        options.update(_fields(selector=selector, clamp_overlap=clamp_overlap))
        return self._modifier("edge_curve", ["round", self.id, width, segments], options,
                              width=width, segments=segments, profile=1)

    def finish(self, width, segments=2, angle_deg=30, selector=None, clamp_overlap=None, **options):
        """Bevel sharp edges and request weighted normals. Width is in meters."""
        options.update(_fields(selector=selector, clamp_overlap=clamp_overlap))
        if angle_deg != 30:
            options["angle_deg"] = angle_deg
        return self._modifier("edge_finish", ["finish", self.id, width, segments], options,
                              width=width, segments=segments, angle_deg=30, weighted_normals=True)

    edge_finish = finish

    def hard_edges(self, selector=None, **options):
        """Mark edges before computing normals. Omit the selector for all edges."""
        return self._modifier("hard_edge", None, options, selector=selector)

    def uv_seams(self, selector, **options):
        """Mark selected seams without unwrapping or modifying a UV channel."""
        return self._modifier("uv_seam", None, options, selector=selector)

    def weighted_normals(self, **options):
        """Compute weighted corner normals without beveling."""
        return self.edge_finish(0, **options)

    def crease(self, sharpness=1.0, selector=None, strength=1.0, **options):
        options.update(_fields(selector=selector))
        return self._modifier("crease", None, options, sharpness=sharpness, strength=strength)

    def inset_face(self, selector, width, tag=None, **options):
        edit = _fields(op="inset_face", target=_element("f", selector), width=width, tag=tag)
        return self.mesh_edit(edit, **options)

    def extrude_face(self, selector, distance, tag=None, **options):
        edit = _fields(op="extrude_face", target=_element("f", selector), distance=distance, tag=tag)
        return self.mesh_edit(edit, **options)

    def soft_move(self, target, delta, radius, **options):
        target = _target(self.id, target)
        return self._modifier("soft_move", ["soft_move", target, delta, radius], options,
                              target=target, translation=delta, radius=radius, falloff=radius,
                              curve="smoothstep", space="local", distance_metric="connected")

    def _stack_edit(self, kind, options, **fields):
        """Validate metadata before appending an unmodulated stack operation."""
        _identifier(self.id, "part")
        if isinstance(self, PartHandle):
            self._require_inherited("modifiers")
        unknown = options.keys() - {"id", "enabled", "extensions"}
        if unknown:
            raise ValueError(f"unsupported {kind} option {min(unknown)}")
        if "id" in options:
            _identifier(options["id"], "modifier")
        if "enabled" in options:
            _flags(options["enabled"])
        if "extensions" in options and not isinstance(options["extensions"], dict):
            raise ValueError("extensions must be an object")
        return self._modifier(kind, None, options, **fields)

    def _deform(self, kind, axis, pivot, interval, options, **fields):
        start, end = _finite_components(interval, 2, "interval")
        if end <= start or not math.isfinite(end - start):
            raise ValueError("expected an increasing deformation interval")
        return self._stack_edit(kind, options, axis=_named_axis(axis),
                              pivot=_finite_components(pivot, 3, "pivot"),
                              interval=(start, end), **fields)

    def bend(self, angle_deg, *, axis, toward, interval, pivot=(0, 0, 0), **options):
        """Bend along a local axis toward a perpendicular axis over a signed metre interval."""
        toward = _named_axis(toward)
        if _named_axis(axis)[1] == toward[1]:
            raise ValueError("bend toward must be perpendicular to axis")
        return self._deform("bend", axis, pivot, interval, options, toward=toward,
                            angle_deg=_number(angle_deg, "angle_deg"))

    def taper(self, end_scale, *, axis, interval, pivot=(0, 0, 0), **options):
        """Scale both transverse dimensions linearly from 1 to end_scale."""
        if _number(end_scale, "end_scale") <= 0:
            raise ValueError("taper requires a positive end_scale")
        return self._deform("taper", axis, pivot, interval, options, end_scale=end_scale)

    def twist(self, angle_deg, *, axis, interval, pivot=(0, 0, 0), **options):
        """Rotate the section about the signed local axis through pivot, right handed."""
        return self._deform("twist", axis, pivot, interval, options,
                            angle_deg=_number(angle_deg, "angle_deg"))

    def curve_deform(self, path, *, axis, source, tolerance=.0005, **options):
        """Fit a signed local axis interval in metres to an open path, without subdivision."""
        axis = _named_axis(axis)
        lo, hi = _finite_components(source, 2, "source")
        if hi <= lo or _number(tolerance, "tolerance") <= 0:
            raise ValueError("expected increasing source coordinates and positive tolerance")
        path = _curve(path)
        if path.get("closed") or path.get("kind") not in ("polyline", "cubic_bezier", "catmull_rom"):
            raise ValueError("expected an open polyline, cubic_bezier or catmull_rom")
        points = [_finite_components(p, 3, "path point") for p in path["points"]]
        if (len(points) < 2 or path["kind"] == "catmull_rom" and len(points) < 3
                or path["kind"] == "cubic_bezier" and len(points) != 4
                or path["kind"] == "polyline" and any(a == b for a, b in zip(points, points[1:]))):
            raise ValueError("invalid curve points or zero-length segment")
        return self._stack_edit("curve_deform", options, path=dict(path, points=points),
                              axis=axis, source=[lo, hi], tolerance=tolerance)

    def project_vertices(self, selector, targets, *, direction, max_distance,
                         normal_offset=0, keep_on_miss=False, **options):
        """Raycast selected vertices in world metres. Targets are part IDs or handles.

        Sel.vertices.world_bounds(lo, hi) takes world XYZ corners, even with
        .space("local"). An empty selection can succeed without casting a ray.
        Use selector.expect(n) for a known selection count, including misses.
        Check pk.build()["projection"]["projected"] for the actual hit count.
        """
        if not isinstance(selector, dict) or selector.get("domain") != "vertex":
            raise ValueError("expected a vertex selector")
        if isinstance(targets, (str, PartHandle)):
            targets = [targets]
        ids = [_identifier(_part_id(p), "target part") for p in targets]
        if len(set(ids)) != len(ids) or not any(p != self.id for p in ids):
            raise ValueError("expected distinct target parts other than the source")
        if _number(max_distance, "max_distance") <= 0:
            raise ValueError("expected positive max_distance")
        _flags(keep_on_miss)
        return self._stack_edit("project_vertices", options, selector=selector, target_parts=ids,
                              direction=_direction(direction), max_distance=max_distance,
                              normal_offset=_number(normal_offset, "normal_offset"),
                              keep_on_miss=keep_on_miss)

    def transfer_surface(self, source, *, max_distance, normals=True, uv_channels=(),
                         materials=False, **options):
        """Copy named attributes from one nearby part in world metres, without moving vertices."""
        source = _identifier(_part_id(source), "source part")
        if source == self.id or _number(max_distance, "max_distance") <= 0:
            raise ValueError("use a different source part and positive max_distance")
        _flags(normals, materials)
        if isinstance(uv_channels, str):
            uv_channels = [uv_channels]
        channels = [_identifier(name, "UV channel") for name in uv_channels]
        if len(set(channels)) != len(channels) or not (normals or materials or channels):
            raise ValueError("select normals, distinct UV channels or materials")
        if isinstance(self, PartHandle) and set(channels).intersection(self._attached_uvs()):
            raise ValueError("choose a channel without an external attachment")
        return self._stack_edit("transfer_surface", options, source_part=source,
                              max_distance=max_distance, normals=normals,
                              uv_channels=channels, materials=materials)

    def cleanup(self, *, repair=True, weld=True, dissolve=True, **options):
        """Opt in to conservative repair, exact boundary welding and flat triangle pairing.

        Preview with Edit.commit(dry_run=True). Inspect extensions.edits by modifier ID.
        """
        _flags(repair, weld, dissolve)
        if not (repair or weld or dissolve):
            raise ValueError("enable at least one cleanup step")
        return self._stack_edit("cleanup", options, repair=repair, weld=weld, dissolve=dissolve)

    def loop_cut(self, edge, t=.5, *, allow_boundary=False, **options):
        """Trace opposite quad edges from a directed vertex pair. Split once at fraction t."""
        if (not isinstance(edge, (list, tuple)) or len(edge) != 2
                or any(type(v) is not int or not 0 <= v < 2**32 for v in edge)
                or edge[0] == edge[1] or not 0 < _number(t, "t") < 1):
            raise ValueError("expected a directed vertex pair and 0 < t < 1")
        _flags(allow_boundary)
        return self._stack_edit("loop_cut", options, edge=tuple(edge), t=t,
                              allow_boundary=allow_boundary)

    def bridge_loops(self, first, second, *, offset=0, reverse=False, material=None, tag=None, **options):
        """Join ordered boundary vertex lists. Start at second[offset], then step +1 or -1."""
        first, second = list(first), list(second)
        n = len(first)
        if (n < 3 or len(second) != n or type(offset) is not int or not 0 <= offset < n
                or any(type(i) is not int or not 0 <= i < 2**32 for i in first + second)
                or len(set(first + second)) != 2*n):
            raise ValueError("expected disjoint equal rings and an in-range offset")
        _flags(reverse)
        return self._stack_edit("bridge_loops", options, first=first, second=second,
                              offset=offset, reverse=reverse, **_fields(material=material, tag=tag))

    def bisect(self, point, normal, *, space, keep="positive", cap=False, cap_material=None,
               coplanar="keep", tag=None, **options):
        """Keep one side of a local or world plane, optionally closing simple cut loops."""
        if space not in ("local", "world") or keep not in ("positive", "negative"):
            raise ValueError("expected local or world and positive or negative")
        _flags(cap)
        if coplanar not in ("keep", "discard") or not cap and (cap_material is not None or tag is not None):
            raise ValueError("expected keep or discard, and cap=True for cap_material or tag")
        return self._stack_edit("bisect", options, point=_finite_components(point, 3, "point"),
                              normal=_direction(normal), space=space, keep=keep, cap=cap,
                              coplanar=coplanar, **_fields(cap_material=cap_material, tag=tag))

    def weld(self, distance, scope="boundary", **options):
        return self._modifier("weld", ["weld", self.id, distance, scope], options,
                              distance=distance, scope=scope)


class Edit(_Modifiers):
    """Collect a transaction. Only terminal methods talk to the server."""

    def __init__(self, session, scene_id, revision, operation_id):
        self.pk = session
        self.scene_id = scene_id
        self.base_revision = revision
        self.operation_id = operation_id
        self.id = None
        self._tuples = []
        self._ops = []

    def part(self, part):
        self.id = _part_id(part)
        return self

    def _add(self, compact, *operations):
        # Keep explicit ops for a mixed transaction (e.g. smooth_shading has
        # no v1 tuple). Never interpret a user-supplied compact request here.
        if compact is None:
            self._tuples = None
        elif self._tuples is not None:
            self._tuples.append(compact)
        self._ops.extend(operations)
        return self

    def set_reference(self, reference, resource, translation=None, rotation_xyzw=None,
                      scale=None, **options):
        """Insert or replace a complete scene reference, including its transform."""
        options.setdefault("transform", _placement(translation, rotation_xyzw, scale))
        return self._add(None, dict(op="set_reference", reference=reference,
                                    value=dict(resource=resource, **options)))

    def override(self, target, **changes):
        self.pk._require_prefabs()
        fields = []
        for key, value in changes.items():
            if key == "node":
                if not isinstance(value, dict) or not value:
                    raise ValueError("node expects a nonempty dictionary of fields")
                fields.extend(("node." + k, v) for k, v in value.items())
            else:
                fields.append((key, value))
        if not fields:
            raise ValueError("override requires one or more fields")
        return self._add(None, *(dict(op="override", target=target, field=k, value=v)
                                 for k, v in fields))

    def _prefab(self, op, target, **params):
        self.pk._require_prefabs()
        return self._add(None, _fields(op=op, target=target, **params))

    def apply_override(self, target, field=None, *, to, source_hash=None):
        return self._prefab("apply_override", target, field=field, to=to, source_hash=source_hash)

    def revert_override(self, target, field=None):
        return self._prefab("revert_override", target, field=field)

    def make_unique(self, target, name):
        return self._prefab("make_unique", target, name=name)

    def create_variant(self, target, name):
        return self._prefab("create_variant", target, name=name)

    def unpack(self, target):
        return self._prefab("unpack", target)

    def unpack_all(self, target):
        return self._prefab("unpack_all", target)

    def edit_group(self, target, ops):
        return self._prefab("edit_group", target, ops=list(ops))

    def _modifier(self, kind, compact, options, **params):
        modifier = dict(kind=kind, id=f"edit.{self.base_revision}.{len(self._ops)+1}",
                        enabled=True, **params)
        modifier.update(options)
        return self._add(None if options else compact,
                         dict(op="insert_modifier", part=self.id, modifier=modifier))

    def box(self, part, size):
        self.part(part)
        node = f"{part}.geometry"
        return self._add(["box", part, size],
                         dict(op="replace_node", node=node, value=dict(op="box", min=[0, 0, 0], size=size)),
                         dict(op="add_part", part=part, value=dict(geometry=node)))

    def move_to(self, xyz):
        return self._add(["move_to", self.id, xyz],
                         dict(op="set_transform", part=self.id, transform=dict(translation=xyz)))

    def toggle(self, modifier_id, enabled):
        return self._add(["toggle", self.id, modifier_id, enabled],
                         dict(op="set_modifier_enabled", part=self.id,
                              modifier_id=modifier_id, enabled=enabled))

    def texture(self, material, slot, binding):
        texture = binding if isinstance(binding, dict) else dict(uri=binding)
        return self._add(["texture", material, slot, binding],
                         dict(op="set_texture", material=material, slot=slot, texture=texture))

    def uv_project(self, channel="uv0", method="box", tile_size=1, output="authored", **options):
        params = _fields(channel=channel, method=method, tile_size=tile_size, output=output, **options)
        return self._add(["uv_project", self.id, params],
                         dict(op="uv_project", part=self.id, **params))

    def uv_transform(self, channel="uv0", **options):
        return self._add(["uv_transform", self.id, channel, options],
                         dict(op="uv_transform", part=self.id, channel=channel, **options))

    def freeze(self, through, checkpoint_id, profile="final"):
        """Queue a checkpoint through the given modifier ID inclusive. Keep the recipe."""
        return self._add(["freeze", self.id, through, checkpoint_id, profile],
                         dict(op="freeze_modifiers", part=self.id, through=through,
                              checkpoint_id=checkpoint_id, profile=profile, retain_recipe=True))

    freeze_modifiers = freeze

    def _send(self, check=None, see=None, **options):
        if not self._ops:
            if see is not None:
                return self.pk.inspect(see, **options)
            if check is not None:
                return self.pk.check(**_validation(check), **options)
            raise ValueError("empty edit")
        capture_keys = {"target", "direction", "preset", "style", "size", "isolate", "hide",
                        "wire_color", "wire_width", "distance", "projection", "fov_deg", "refs"}
        if self._tuples and (not see or see.keys() <= capture_keys):
            request = _fields(s=self.scene_id, r=self.base_revision, id=self.operation_id,
                              do=self._tuples, check=check, see=see)
            return self.pk.patch_compact(request, **options)
        request = _fields(schema_version=1, scene_id=self.scene_id,
                          base_revision=self.base_revision, operation_id=self.operation_id,
                          ops=self._ops, validate=_validation(check), inspect=see)
        return self.pk.patch(request, **options)

    def commit(self, **options):
        return self._send(**options)

    def check(self, checks=None, scope="affected", reject_on=None, **options):
        if isinstance(checks, str):
            if checks in ("all", "affected"):
                scope, checks = checks, None
            else:
                checks = [checks]
        validation = _fields(scope=scope, checks=checks, reject_on=reject_on)
        return self._send(check=validation, **options)

    def capture(self, target=None, direction="iso_fr", check=None, out_dir=None,
                expand=False, dry_run=False, **options):
        see = _capture(self.id if target is None else target, direction, **options)
        if not self._ops:
            return self.pk.inspect(see, out_dir=out_dir)
        return self._send(check=check, see=see, artifact_dir=out_dir, expand=expand, dry_run=dry_run)


def _validation(check):
    if isinstance(check, str):
        return dict(scope=check)
    if isinstance(check, (list, tuple)):
        return dict(checks=check)
    return check


def _vec3(v):
    return [v, v, v] if isinstance(v, (float, int)) else list(v)


def _quat(rx, ry, rz):
    """Right-handed active rotations about fixed X, then Y, then Z (qz * qy * qx)."""
    x, y, z = (math.radians(a) / 2 for a in (rx, ry, rz))
    sx, sy, sz = math.sin(x), math.sin(y), math.sin(z)
    cx, cy, cz = math.cos(x), math.cos(y), math.cos(z)
    return [sx*cy*cz - cx*sy*sz, cx*sy*cz + sx*cy*sz,
            cx*cy*sz - sx*sy*cz, cx*cy*cz + sx*sy*sz]


def _xyz(x, y, z):
    if y is None and z is None and not isinstance(x, (int, float, str)):
        x, y, z = x
    if y is None or z is None:
        raise ValueError("expected x, y, z or a 3-vector")
    return [x, y, z]


def _axis(axis):
    if not isinstance(axis, str):
        return axis
    name = axis.lower()
    sign = -1 if name.startswith("-") else 1
    if name.startswith(("-", "+")):
        name = name[1:]
    if name not in ("x", "y", "z"):
        raise ValueError("axis must be x, y, z, -x, -y, -z or a vector")
    return tuple(sign if a == name else 0 for a in "xyz")


def curve_segments(radius, tolerance=0.0005, min_seg=8, max_seg=64) -> int:
    """Full circle segment count for a maximum sagitta in metres, subject to the cap."""
    if any(not math.isfinite(x) or x <= 0 for x in (radius, tolerance)):
        raise ValueError("radius and tolerance must be finite and positive")
    if not (isinstance(min_seg, int) and isinstance(max_seg, int) and 3 <= min_seg <= max_seg):
        raise ValueError("expected 3 <= min_seg <= max_seg")
    # acos(1 - e/r) = 2 asin(sqrt(e/(2r))), stable for very small tolerances.
    angle = 2 * math.asin(math.sqrt(min(1, tolerance / radius / 2)))
    return max_seg if angle == 0 else min(max_seg, max(min_seg, math.ceil(math.pi / angle)))


def pixel_tolerance(distance, fov_deg, height_px, pixels=.5):
    """Metres spanning pixels at a given camera depth and vertical FOV."""
    if (_number(distance, "distance") <= 0 or not 0 < _number(fov_deg, "fov_deg") < 180
            or type(height_px) is not int or height_px <= 0 or _number(pixels, "pixels") <= 0):
        raise ValueError("expected positive distance, height_px, pixels and 0 < fov_deg < 180")
    return 2 * distance * math.tan(math.radians(fov_deg) * .5) * pixels / height_px


def adaptive_curve(point, *, tolerance=.0005, segments=4, max_segments=4096, closed=False):
    """Sample a 2D profile or 3D path on t=0..1. Test quarter-point chord error.

    Supply enough initial segments to expose narrow features. Closed curves
    must return to their starting point. The closing vertex is not repeated.
    """
    if (_number(tolerance, "tolerance") <= 0 or type(segments) is not int
            or type(max_segments) is not int or not (3 if closed else 1) <= segments <= max_segments):
        raise ValueError("invalid tolerance or segment budget")
    start = tuple(point(0.))
    if len(start) not in (2, 3):
        raise ValueError("expected 2D or 3D curve points")
    cache = {0.: _finite_components(start, len(start), "curve point")}

    def sample(t):
        if t not in cache:
            cache[t] = _finite_components(tuple(point(t)), len(start), "curve point")
        return cache[t]

    if closed and math.dist(sample(1.), start) > tolerance:
        raise ValueError("closed curve endpoints differ")
    if closed:
        cache[1.] = start
    points = [start]
    stack = [(i/segments, (i+1)/segments) for i in reversed(range(segments))]
    while stack:
        lo, hi = stack.pop()
        a, b = sample(lo), sample(hi)
        chord = tuple(y-x for x, y in zip(a, b))
        length2 = sum(x*x for x in chord)
        for fraction in (.5, .25, .75):
            p = sample(lo+(hi-lo)*fraction)
            d = sum((x-y)*c for x, y, c in zip(p, a, chord))
            u = max(0., min(1., d/length2)) if length2 else 0.
            if math.dist(p, tuple(x+u*c for x, c in zip(a, chord))) > tolerance:
                mid = (lo+hi)*.5
                if len(points)+len(stack) >= max_segments or not lo < mid < hi:
                    raise ValueError("curve tolerance exceeds max_segments")
                stack.extend(((mid, hi), (lo, mid)))
                break
        else:
            points.append(b)
    return points[:-1] if closed else points


def _relief(size, height, tolerance, subdivisions, max_depth, max_triangles):
    """Sample a height function with a shared integer lattice on cell borders."""
    from bisect import bisect_left
    from collections import defaultdict
    from functools import lru_cache

    w, h = _finite_components(_pair(size), 2, "size")
    nx, ny = _pair(subdivisions)
    if (min(w, h, _number(tolerance, "tolerance")) <= 0
            or any(type(n) is not int or n <= 0 for n in (nx, ny, max_triangles))
            or type(max_depth) is not int or not 0 <= max_depth <= 24):
        raise ValueError("invalid relief sampling parameters")
    if 2*nx*ny > max_triangles:
        raise ValueError("initial relief grid exceeds max_triangles")
    step = 2 << max_depth
    dx, dy = w/(nx*step), h/(ny*step)

    @lru_cache(maxsize=None)
    def z(i, j):
        return _number(height(i*dx-w*.5, j*dy-h*.5), "height")

    leaves, corners = [], set()
    stack = [(x*step, y*step, step) for x in reversed(range(nx)) for y in reversed(range(ny))]
    while stack:
        x, y, s = stack.pop()
        u, v, d = x+s, y+s, s//2
        a, b, c, e = z(x,y), z(u,y), z(u,v), z(x,v)
        # Use the shorter 3D diagonal. Test its center and each edge midpoint.
        first = abs(a-c) <= abs(b-e)
        error = max(abs(z(x+d,y+d) - .5*(a+c if first else b+e)),
                    abs(z(x+d,y) - .5*(a+b)), abs(z(u,y+d) - .5*(b+c)),
                    abs(z(x+d,v) - .5*(c+e)), abs(z(x,y+d) - .5*(e+a)))
        if error > tolerance:
            if d == 1 or 2*(len(stack)+len(leaves)+4) > max_triangles:
                raise ValueError("relief tolerance exceeds max_depth or max_triangles")
            stack.extend([(x+d,y+d,d), (x,y+d,d), (x+d,y,d), (x,y,d)])
        else:
            leaves.append((x, y, u, v, first))
            corners.update(((x,y), (u,y), (u,v), (x,v)))

    # Include every finer neighbor's edge points before triangulating a leaf.
    # Only transition cells need a center vertex, even across several levels.
    rows, cols = defaultdict(list), defaultdict(list)
    for x, y in sorted(corners):
        rows[y].append(x)
        cols[x].append(y)

    def between(values, lo, hi):
        return values[bisect_left(values, lo)+1:bisect_left(values, hi)]

    vertices, faces, ids = [], [], {}

    def index(x, y):
        if (x, y) not in ids:
            ids[x,y] = len(vertices)
            vertices.append((x*dx-w*.5, y*dy-h*.5, z(x,y)))
        return ids[x,y]

    for x, y, u, v, first in leaves:
        a, b, c, e = index(x,y), index(u,y), index(u,v), index(x,v)
        ring = [a, *(index(i,y) for i in between(rows[y], x, u)),
                b, *(index(u,j) for j in between(cols[u], y, v)),
                c, *(index(i,v) for i in reversed(between(rows[v], x, u))),
                e, *(index(x,j) for j in reversed(between(cols[x], y, v)))]
        if len(ring) == 4:
            faces.extend(((a,b,c), (a,c,e)) if first else ((a,b,e), (b,c,e)))
        else:
            center = index((x+u)//2, (y+v)//2)
            faces.extend((center,i,j) for i,j in zip(ring,ring[1:]+ring[:1]))
        if len(faces) > max_triangles:
            raise ValueError("stitched relief exceeds max_triangles")
    return vertices, faces


class _Selector(dict):
    """A JSON-native SelectorAst. Space and guard belong to the entire predicate."""

    def _combine(self, op, other):
        if not isinstance(other, _Selector) or self["domain"] != other["domain"]:
            raise ValueError("combine selectors from the same domain")
        if "grow" in self or "grow" in other:
            raise ValueError("combine seeds before grow()")
        if "guard" in self or "guard" in other:
            raise ValueError("apply expect() to the combined selector")
        if "space" in self and "space" in other and self["space"] != other["space"]:
            raise ValueError("conflicting selector spaces")
        if "nearest" in self and "nearest" in other and self["nearest"] != other["nearest"]:
            raise ValueError("use one nearest point per selection")
        return _Selector(domain=self["domain"], where={op: [self["where"], other["where"]]},
                         **_fields(space=self.get("space", other.get("space")),
                                   nearest=self.get("nearest", other.get("nearest"))))

    def __and__(self, other):
        return self._combine("and", other)

    def __or__(self, other):
        return self._combine("or", other)

    def __invert__(self):
        if "grow" in self:
            raise ValueError("invert seeds before grow()")
        if "nearest" in self:
            raise ValueError("negate predicates before applying nearest()")
        return _Selector(self, where={"not": self["where"]})

    def grow(self, steps=None, *, max_angle_deg=None, stop_at_material=False,
             stop_at_hard_edge=False, stop_at_uv_seam=False):
        """Grow face seeds across shared edges. Omit steps for the connected region."""
        if self["domain"] != "face" or "grow" in self or "guard" in self:
            raise ValueError("grow face seeds once, before expect()")
        if steps is not None and (type(steps) is not int or not 0 <= steps < 2**32):
            raise ValueError("expected nonnegative integer steps")
        if max_angle_deg is not None and not 0 <= _number(max_angle_deg, "max_angle_deg") <= 180:
            raise ValueError("expected max_angle_deg in [0, 180]")
        _flags(stop_at_material, stop_at_hard_edge, stop_at_uv_seam)
        return _Selector(self, grow=_fields(steps=steps, max_angle_deg=max_angle_deg,
                                           stop_at_material=stop_at_material,
                                           stop_at_hard_edge=stop_at_hard_edge,
                                           stop_at_uv_seam=stop_at_uv_seam))

    def nearest(self, point):
        """Pick the nearest matching center in each part. Ties use the lowest ID."""
        return _Selector(self, nearest=point)

    def space(self, space):
        if space not in ("local", "world"):
            raise ValueError("space must be local or world")
        return _Selector(self, space=space)

    def expect(self, exact=None, min=None, max=None):
        limits = [x for x in (exact, min, max) if x is not None]
        if not limits or any(type(x) is not int or not 0 <= x < 2**64 for x in limits):
            raise ValueError("expected nonnegative integer count or range")
        if exact is not None and len(limits) != 1:
            raise ValueError("exact cannot be combined with min or max")
        if min is not None and max is not None and min > max:
            raise ValueError("inverted count range")
        count = exact if exact is not None else dict(min=min or 0, max=2**64-1 if max is None else max)
        return _Selector(self, guard=dict(expected_count=count))

    def to_dict(self):
        return json.loads(json.dumps(self, allow_nan=False))


class _Domain:
    def _geo(self, kind, **params):
        return _Selector(domain=self.domain, where=dict(geometric=_fields(kind=kind, **params)))

    def all(self):
        return self._geo("all")

    def _semantic(self, **params):
        return _Selector(domain=self.domain, where=dict(semantic=params))

    def bounds(self, min, max, mode=None):
        """World-space box, including when .space("local") is set on a selector."""
        return self._geo("bounds", bounds=dict(min=min, max=max), mode=mode)

    def local_bounds(self, min, max, mode=None):
        """Box in the part's own coordinates, before placement."""
        return self._geo("bounds", bounds=dict(min=min, max=max), mode=mode, space="local")

    def island(self, seed=None, *, vertex=None, edge=None, face=None):
        """Match a vertex-connected island. The seed can be in any domain."""
        fields = _fields(vertex=vertex, edge=edge, face=face)
        if seed is not None:
            if fields or not isinstance(seed, str) or not seed.startswith(("f:", "e:", "v:")):
                raise ValueError("expected one island seed, e.g. 'f:3' or vertex=1")
            fields[{"f": "face", "v": "vertex", "e": "edge"}[seed[0]]] = int(seed[2:])
        if len(fields) != 1 or any(type(v) is not int or v < 0 for v in fields.values()):
            raise ValueError("expected one nonnegative island seed")
        return self._geo("island", **fields)

    def indices(self, *indices):
        if len(indices) == 1 and isinstance(indices[0], (list, tuple, range)):
            indices = indices[0]
        return self._geo("indices", indices=list(indices))

    def near(self, point, radius):
        return self._geo("near_point", point=point, radius=radius)

    def nearest(self, point, radius=None):
        """Closest center in this domain, optionally limited to a radius."""
        if radius is None:
            return self.all().nearest(point)
        return self.near(point, radius).nearest(point)

    world_bounds = bounds

    def tag(self, t):
        return self._semantic(tag=t)


class _Vertices(_Domain):
    domain = "vertex"

    def loose(self):
        return self._geo("loose")


class _SurfaceDomain(_Domain):
    def role(self, r):
        return self._semantic(role=r)

    def generated_by(self, node_id):
        return self._semantic(generated_by=node_id)


class _Faces(_SurfaceDomain):
    domain = "face"

    def sides(self, count):
        return self._geo("sides", count=count)

    def top(self):
        return self._geo("top")

    def bottom(self):
        return self._geo("top", axis=_axis("-y"))

    def normal(self, vec, within=5.0):
        return self._geo("normal_within", normal=_axis(vec), angle_deg=within)

    def material(self, m):
        return self._semantic(material=m)

    def face_group(self, g):
        return self._semantic(face_group=g)

    def area(self, min=None, max=None):
        if min is None and max is None:
            min = 0
        return self._geo("area", min=min, max=max)

    def exposed(self):
        return self._geo("exposed")


class _Edges(_SurfaceDomain):
    domain = "edge"

    def between(self, a, b):
        return self._geo("endpoints", vertices=[a, b])

    def loose(self):
        return self._geo("loose")

    def sharp(self, min_angle=35.0):
        return self._geo("sharp", min_angle_deg=min_angle)

    def boundary(self):
        return self._geo("boundary")

    def convex(self):
        return self._geo("convex")

    def concave(self):
        return self._geo("concave")

    def cut_boundary(self, tag=None):
        return self._geo("cut_boundary", tag=tag)

    def length(self, min=None, max=None):
        if min is None and max is None:
            min = 0
        return self._geo("length", min=min, max=max)

    def crease(self, min=None, max=None):
        return self._geo("crease", min=min, max=max)

    def hard(self):
        return self._geo("hard_edge")

    def uv_seam(self):
        return self._geo("uv_seam")


class Sel:
    faces = _Faces()
    edges = _Edges()
    vertices = _Vertices()


def _freeze(value):
    """Snapshot containers, keeping child expression identities intact."""
    if isinstance(value, dict):
        return MappingProxyType({k: _freeze(v) for k, v in value.items()})
    if isinstance(value, (list, tuple)):
        return tuple(_freeze(v) for v in value)
    return value


@dataclass(frozen=True, eq=False)
class _Node:
    op: str
    params: MappingProxyType

    def __init__(self, op, **params):
        object.__setattr__(self, "op", op)
        object.__setattr__(self, "params", _freeze(_fields(**params)))


def _segments(n, minimum):
    if type(n) is not int or n < minimum:
        raise ValueError(f"expected at least {minimum} segments")
    return range(n)


class Profile(_Node):
    """Immutable XY rings. Offsets and fillets are applied by the kernel before Booleans."""

    @staticmethod
    def polygon(points, holes=None):
        if holes is not None:
            holes = [h if isinstance(h, dict) else dict(id=f"hole.{i}", points=list(h))
                     for i, h in enumerate(holes)]
        return Profile("profile", outer=list(points), holes=holes or None)

    @staticmethod
    def rect(w, h, center=(0, 0)):
        if w <= 0 or h <= 0:
            raise ValueError("rectangle dimensions must be positive")
        x, y = center
        return Profile.polygon([(x + dx*w/2, y + dy*h/2)
                                for dx, dy in ((-1, -1), (1, -1), (1, 1), (-1, 1))])

    @staticmethod
    def rounded_rect(w, h, radius, center=(0, 0), segments=8):
        if radius == 0:
            return Profile.rect(w, h, center)
        if radius < 0 or 2 * radius > min(w, h):
            raise ValueError("radius must fit inside the rectangle")
        x, y = center
        a, b = w/2 - radius, h/2 - radius
        points = []
        for k, (dx, dy) in enumerate(((a, b), (-a, b), (-a, -b), (a, -b))):
            for i in _segments(segments, 1):
                t = (k + i/segments) * math.pi/2
                points.append((x + dx + radius*math.cos(t), y + dy + radius*math.sin(t)))
            # Include both tangency points only when there is a straight segment.
            if (a, b)[k % 2] > 0:
                t = (k + 1) * math.pi/2
                points.append((x + dx + radius*math.cos(t), y + dy + radius*math.sin(t)))
        return Profile.polygon(points)

    @staticmethod
    def circle(radius, segments=32, center=(0, 0)):
        if radius <= 0:
            raise ValueError("radius must be positive")
        x, y = center
        return Profile.polygon((x + radius*math.cos(math.tau*i/segments),
                                y + radius*math.sin(math.tau*i/segments))
                               for i in _segments(segments, 3))

    @staticmethod
    def arch(width, height, style="round", rise=None, segments=16):
        """Same spring line and crown samples as the native arch primitive."""
        rise = min(width/2, height) if rise is None else rise
        if width <= 0 or not 0 < rise <= height or segments % 2:
            raise ValueError("arch requires positive width, 0 < rise <= height and even segments")
        half = width / 2
        points = [(-half, 0), (half, 0)] if height > rise else []
        _segments(segments, 2)
        for i in range(segments + 1):
            t = 2*i/segments
            u, sign = min(t, 2-t), 1 if t <= 1 else -1
            if style == "round":
                x, y = math.cos(math.pi*t/2), math.sin(math.pi*t/2)
            elif style == "pointed":
                x = sign * (2*math.cos(u*math.pi/3) - 1)
                y = math.sin(u*math.pi/3) / math.sin(math.pi/3)
            elif style == "ogee":
                x, y = sign * (1 - u*u*(3-2*u)), u
            else:
                raise ValueError("style must be round, pointed or ogee")
            points.append((half*x, height-rise + rise*y))
        return Profile.polygon(points)

    def _boolean(self, mode, other):
        if not isinstance(other, Profile):
            raise TypeError("expected a Profile operand")
        return Profile("profile_boolean", mode=mode, inputs=(self, other))

    def cut(self, other):
        return self._boolean("subtract", other)

    def union(self, other):
        return self._boolean("union", other)

    def intersect(self, other):
        return self._boolean("intersect", other)

    def _with(self, **changes):
        if self.op != "profile":
            raise ValueError("apply offset/fillet to individual profiles before a Boolean")
        return Profile(self.op, **{**self.params, **changes})

    def offset(self, dist):
        return self._with(offset=dist)

    def fillet(self, radius):
        return self._with(fillet_radius=radius)


def _as_profile(value):
    if isinstance(value, (Profile, str)):
        return value
    if isinstance(value, dict):
        return Profile("profile", **value)
    return Profile.polygon(value)


@dataclass(frozen=True)
class Section:
    """One simple XY ring or endpoint pole of a loft."""
    profile: Profile | str | None
    _pole: tuple | None = None
    _translation: tuple | None = None
    _rotation: tuple | None = None
    _scale: tuple | None = None

    def __post_init__(self):
        if (self.profile is None) == (self._pole is None):
            raise ValueError("choose a profile or an endpoint pole")
        if self.profile is not None:
            object.__setattr__(self, "profile", _as_profile(self.profile))

    @staticmethod
    def pole(x, y, z):
        return Section(None, (x, y, z))

    def at(self, x, y=None, z=None):
        return replace(self, _translation=tuple(_xyz(x, y, z)))

    def rot_deg(self, rx, ry, rz):
        return replace(self, _rotation=tuple(_quat(rx, ry, rz)))

    def scale(self, s):
        return replace(self, _scale=tuple(_vec3(s)))

    def _ring(self):
        return _fields(profile=self.profile, pole=self._pole,
                       transform=_placement(self._translation, self._rotation, self._scale))


def _pair(value):
    return (value, value) if isinstance(value, (int, float)) else tuple(value)


def _operands(values):
    items = (values,) if isinstance(values, Geo) else tuple(values)
    if not items or not all(isinstance(item, Geo) for item in items):
        raise TypeError("expected a Geo or a nonempty sequence of Geo operands")
    return items


class _Grid:
    """Geo.grid builds a mesh. On an existing Geo, grid builds an array."""

    def __get__(self, obj, owner):
        return owner._grid_mesh if obj is None else obj._grid_array


class Geo(_Node):
    """Immutable mesh expression. Object identity determines DAG sharing in a Scene."""

    @staticmethod
    def box(size, center=None, min=(0, 0, 0), chamfer=None):
        size = _vec3(size)
        if center is not None:
            min = [c - s/2 for c, s in zip(center, size)]
        return Geo("box", size=size, min=min, chamfer=chamfer)

    @staticmethod
    def cylinder(radius, height, segments=32, center=(0, 0, 0), axis="y"):
        return Geo("cylinder", radius=radius, height=height, segments=segments,
                   center=center, axis=_axis(axis))

    @staticmethod
    def cone(bottom_radius, height, top_radius=0, segments=32, axis="y"):
        return Geo("cone", bottom_radius=bottom_radius, height=height, top_radius=top_radius,
                   segments=segments, axis=_axis(axis))

    @staticmethod
    def sphere(radius, center=(0, 0, 0), segments=None, rings=None):
        return Geo("sphere", radius=radius, center=center, segments=segments, rings=rings)

    @staticmethod
    def icosphere(radius, subdivisions=2):
        return Geo("icosphere", radius=radius, subdivisions=subdivisions)

    @staticmethod
    def capsule(radius, height, segments=32, rings=8, axis="y"):
        return Geo("capsule", radius=radius, height=height, segments=segments,
                   rings=rings, axis=_axis(axis))

    @staticmethod
    def torus(major_radius, minor_radius, major_segments=48, minor_segments=12, axis="y"):
        return Geo("torus", major_radius=major_radius, minor_radius=minor_radius,
                   major_segments=major_segments, minor_segments=minor_segments, axis=_axis(axis))

    @staticmethod
    def prism(radius, height, sides=6, axis="y"):
        return Geo("prism", radius=radius, height=height, sides=sides, axis=_axis(axis))

    @staticmethod
    def arch(width, height, depth, style="round", segments=24, rise=None):
        return Geo("arch", width=width, height=height, depth=depth,
                   style=style, segments=segments, arch_height=rise)

    @staticmethod
    def disk(radius, normal="y", segments=32, center=(0, 0, 0)):
        return Geo("disk", radius=radius, normal=_axis(normal), segments=segments, center=center)

    @staticmethod
    def plane(size, center=(0, 0, 0), normal="y", up_hint=None):
        return Geo("plane", size=_pair(size), center=center, normal=_axis(normal),
                   up_hint=_axis(up_hint))

    grid = _Grid()

    @staticmethod
    def _grid_mesh(size, subdivisions_x=1, subdivisions_y=1, center=(0, 0, 0),
                   normal="z", *, subdivisions=None):
        """Subdivided plane. Use geo.grid(count, step) for a mesh array."""
        if subdivisions is not None:
            subdivisions_x, subdivisions_y = _pair(subdivisions)
        return Geo("grid", size=_pair(size), subdivisions_x=subdivisions_x,
                   subdivisions_y=subdivisions_y, center=center, normal=_axis(normal))

    @staticmethod
    def extrude(profile, depth, chamfer=None, direction=None, **options):
        return Geo("extrude", profile=_as_profile(profile), depth=depth, chamfer=chamfer,
                   direction=_axis(direction), **options)

    @staticmethod
    def lathe(profile_rh, segments=32, angle_deg=360, mode="solid", axis="y", **options):
        return Geo("lathe", profile_rh=profile_rh, segments=segments, angle_deg=angle_deg,
                   mode=mode, axis=_axis(axis), **options)

    @staticmethod
    def loft(sections, closed_v=False, caps=None, *, preserve_samples=None, **options):
        rings = [s._ring() if isinstance(s, Section) else s for s in sections]
        return Geo("loft", sections=rings, closed_v=closed_v, caps=caps,
                   preserve_samples=preserve_samples, **options)

    @staticmethod
    def sweep(profile, path, frame="bishop", miter_limit=None, up_hint=None, **options):
        """Build geometry from a profile along a path. For swing clearance use checks."""
        return Geo("sweep", profile=_as_profile(profile), path=_curve(path), frame=frame,
                   miter_limit=miter_limit, up_hint=_axis(up_hint), **options)

    @staticmethod
    def molding(profile, path, frame=None):
        return Geo("molding", profile=_as_profile(profile), path=_curve(path), frame=frame)

    @staticmethod
    def tube(path, outer_radius, inner_radius=None, segments=12):
        return Geo("tube", path=_curve(path), outer_radius=outer_radius,
                   inner_radius=inner_radius, segments=segments)

    @staticmethod
    def rope(path, radius, segments=12, twist_deg=None):
        return Geo("rope", path=_curve(path), radius=radius, segments=segments, twist_deg=twist_deg)

    @staticmethod
    def ribbon(path, width, thickness=None, twist_deg=None, up_hint=None):
        return Geo("ribbon", path=_curve(path), width=width, thickness=thickness,
                   twist_deg=twist_deg, up_hint=_axis(up_hint))

    @staticmethod
    def curve_wall(path, height, thickness, frame="upright"):
        return Geo("curve_wall", path=_curve(path), height=height, thickness=thickness, frame=frame)

    @staticmethod
    def curve_shell(path, profile, thickness, offset=None):
        return Geo("curve_shell", path=_curve(path), profile=_as_profile(profile),
                   thickness=thickness, offset=offset)

    @staticmethod
    def relief(size, height, *, tolerance=.0005, subdivisions=4, max_depth=6, max_triangles=100000):
        """Open XY patch centered at zero. Sample height(x,y) in metres along +Z.

        Initial cells must resolve the smallest feature. Only cells with excessive
        sampled interpolation error subdivide. Use solidify() to add a rim and back.
        """
        return Geo.poly_build(*_relief(size, height, tolerance, subdivisions, max_depth, max_triangles))

    @staticmethod
    def poly_build(vertices, faces, **options):
        return Geo("poly_build", vertices=vertices, faces=faces, **options)

    @staticmethod
    def sdf(field, bounds, voxel_size=0.02, method="surface_nets", max_cells=2_000_000):
        if not isinstance(bounds, dict):
            lo, hi = bounds
            bounds = dict(min=lo, max=hi)
        return Geo("field_surface", field=field, bounds=bounds, voxel_size=voxel_size,
                   method=method, max_cells=max_cells)

    @staticmethod
    def import_mesh(resource, fit="preserve", orientation=None, pivot="preserve",
                    repair=None, budget=None, pivot_anchor=None):
        # The IR requires a nonempty budget. Default to the u32 mesh index range.
        if budget is None:
            budget = dict(max_vertices=2**32 - 1)
        return Geo("import_mesh", resource=resource, fit=dict(mode=fit) if isinstance(fit, str) else fit,
                   orientation=orientation or dict(up="+Y", forward="+Z"), pivot=pivot,
                   repair=repair or {}, budget=budget, pivot_anchor=pivot_anchor)

    def _transform(self, **change):
        # A fluent TRS chain sets components of one local transform. Rotating a
        # positioned cutter thus leaves its chosen translation intact.
        if self.op == "transform":
            return Geo("transform", input=self.params["input"],
                       transform={**self.params["transform"], **change})
        return Geo("transform", input=self, transform=change)

    def at(self, x, y=None, z=None):
        return self._transform(translation=_xyz(x, y, z))

    def rot_deg(self, rx, ry, rz):
        return self.quat(_quat(rx, ry, rz))

    def quat(self, xyzw):
        return self._transform(rotation_xyzw=xyzw)

    def scale(self, s):
        return self._transform(scale=_vec3(s))

    def cut(self, cutters, tag=None):
        return Geo("subtract", base=self, cutters=_operands(cutters), cut_tag=tag)

    subtract = cut

    def union(self, others):
        return Geo("union", inputs=(self, *_operands(others)))

    def intersect(self, others):
        return Geo("intersect", inputs=(self, *_operands(others)))

    def symmetry(self, axis="x", point=(0, 0, 0), weld=True):
        return Geo("mirror", input=self, normal=_axis(axis), point=point, merge=weld)

    def reflected(self, axis="x", point=(0, 0, 0)):
        return self.symmetry(axis, point, weld=False)

    def solidify(self, thickness, mode="shell", offset=0.0, fill_rim=True):
        return Geo("solidify", input=self, thickness=thickness, mode=mode,
                   offset=offset, fill_rim=fill_rim)

    def linear(self, count, step):
        return Geo("linear_array", input=self, count=count, step=step)

    def radial(self, count, angle_deg=360, axis="y", center=(0, 0, 0), include_end=False):
        return Geo("radial_array", input=self, count=count, angle_deg=angle_deg,
                   axis=_axis(axis), center=center, include_end=include_end)

    def _grid_array(self, count, step):
        """Repeat the mesh in two (XY) or three dimensions."""
        if len(count) == 2:
            count = (*count, 1)
        if len(step) == 2:
            step = (*step, 0)
        return Geo("grid_array", input=self, count=count, step=step)


def _part_id(part):
    return part.id if isinstance(part, PartHandle) else part


def _anchor(part, anchor):
    part = _part_id(part)
    return part if anchor is None else dict(part=part, anchor=anchor)


def _quat_product(a, b):
    x, y, z, w = a
    i, j, k, r = b
    return [w*i + x*r + y*k - z*j, w*j + y*r + z*i - x*k,
            w*k + z*r + x*j - y*i, w*r - x*i - y*j - z*k]


def _count(n):
    if type(n) is not int or n < 1:
        raise ValueError("instance count must be a positive integer")
    return range(n)


def _node_ids(other):
    values = other if isinstance(other, (list, tuple)) else [other]
    for p in values:
        if isinstance(p, PartHandle) and (p._part.get("transform") or p._part.get("modifiers")):
            raise ValueError(f"{p.id}: CSG uses geometry only and cannot include Part transforms "
                             "or modifiers. Use Geo(...).at(...).cut(...) before s.part(...).")
    return [p.node_id if isinstance(p, PartHandle) else p for p in values]


class PartHandle(_Modifiers):
    """A part's transform, modifier stack and geometry node chain."""

    def __init__(self, scene, id):
        self.scene = scene
        self.id = id
        self._part = scene._doc["parts"][id]

    def _active_variant(self):
        name = self._part.get("variant") or "default"
        return self._part.get("variants", {}).get(name, {})

    def _require_inherited(self, field):
        if self._active_variant().get(field) is not None:
            name = self._part.get("variant") or "default"
            raise ValueError(f"{self.id}: active variant {name} replaces {field}. "
                             f"Edit variants.{name}.{field} or omit it to inherit the base value.")

    def _attached_uvs(self):
        return self._active_variant().get("uv_attachments", self._part.get("uv_attachments", {}))

    @property
    def node_id(self):
        return self._part["geometry"]

    def at(self, xyz, y=None, z=None):
        self._part.setdefault("transform", {})["translation"] = _xyz(xyz, y, z)
        return self

    def rot_deg(self, rx, ry, rz):
        return self.quat(_quat(rx, ry, rz))

    def quat(self, xyzw):
        self._part.setdefault("transform", {})["rotation_xyzw"] = list(xyzw)
        return self

    def scale(self, s):
        self._part.setdefault("transform", {})["scale"] = _vec3(s)
        return self

    def material(self, m):
        self._part["material"] = m
        return self

    def material_override(self, selector, material):
        self._part.setdefault("material_overrides", []).append(
            dict(selector=selector, material=material))
        return self

    def tags(self, *tags):
        if len(tags) == 1 and not isinstance(tags[0], str):
            tags = tags[0]
        self._part["tags"] = list(dict.fromkeys([*self._part.get("tags", []), *tags]))
        return self

    def anchor(self, id, position, axis=None, frame=None):
        self._part.setdefault("anchors", {})[id] = _fields(position=position, axis=_axis(axis), frame=frame)
        return self

    def _relation(self, kind, **params):
        name = self.scene._available(f"{self.id}.{kind}", "relations")
        self.scene.relation(name, kind, **params)
        return self

    def on_top_of(self, target, gap=0.0):
        return self._relation("on_top_of", part=self.id, support=_part_id(target), gap=gap)

    def aligned_with(self, target, axis="x", anchor=None, source_anchor=None):
        return self._relation("align", source=_anchor(self, source_anchor),
                              target=_anchor(target, anchor), axis=_axis(axis))

    def offset_from(self, target, offset, anchor=None):
        return self._relation("offset_from", source=self.id, target=_anchor(target, anchor),
                              offset=offset)

    def attach(self, target, target_anchor, source_anchor=None, align="position"):
        if source_anchor is None:
            source_anchor = "origin"
            if source_anchor not in self._part.get("anchors", {}):
                self.anchor(source_anchor, (0, 0, 0))
        return self._relation("attach", source=_anchor(self, source_anchor),
                              target=_anchor(target, target_anchor), align=align)

    def look_at(self, target, up_hint=None):
        return self._relation("look_at", part=self.id, target=_part_id(target), up_hint=_axis(up_hint))

    def _copy_at(self, xyz, rotation, scale, id=None):
        if id is None:
            id = self.scene._available(f"{self.id}.i", "instances")
        self.scene.instance(id, self, xyz, rotation, scale)
        return self

    def instance_at(self, xyz, rot_deg=None, scale=None, id=None):
        """Add one absolute placement. Inherit unspecified rotation and scale."""
        trs = self._part.get("transform", {})
        rotation = trs.get("rotation_xyzw") if rot_deg is None else _quat(*rot_deg)
        return self._copy_at(xyz, rotation, trs.get("scale") if scale is None else scale, id)

    def place_instances(self, placements):
        """Move this part to the first record, add the rest as instances, return self.

        Use a source without instances or a relation controlling its pose.
        A record's rotation is absolute when present. Validate before any edit.
        """
        doc = self.scene._doc
        instances = doc.get("instances", {})
        if any(i["part"] == self.id for i in instances.values()):
            raise ValueError(f"{self.id} already has instances")
        for key, relation in doc.get("relations", {}).items():
            kind = relation["kind"]
            if kind in ("inside", "keep_clear") or (
                    kind == "supported_by" and relation.get("mode") == "validate"):
                continue
            owner = relation.get("source", relation.get("part"))
            if (owner.get("part") if isinstance(owner, dict) else owner) == self.id:
                raise ValueError(f"{self.id} is positioned by relation {key}")
        # The exporter flattens each instance/part pair into one dotted ID.
        exported = {f"{key}.{item['part']}" for key, item in instances.items()}
        source = self._part.get("transform", {})
        scale = source.get("scale")
        if scale is not None and 0 in _finite_components(scale, 3, "scale"):
            raise ValueError("scale must be nonsingular")
        base = source.get("rotation_xyzw")
        if base is not None:
            base = _unit_rotation(base)
        first, copies = None, {}
        for i, record in enumerate(placements):
            if not isinstance(record, (PathPlacement, SurfacePlacement)):
                raise TypeError(f"expected a PathPlacement or SurfacePlacement at index {i}")
            rotation = base if record.rotation_xyzw is None else record.rotation_xyzw
            size = scale
            if isinstance(record, SurfacePlacement):
                size = [v * record.scale for v in (scale or [1, 1, 1])]
                if 0 in _finite_components(size, 3, "placement scale"):
                    raise ValueError("placement scale must be nonsingular")
            transform = _placement(record.position, rotation, size)
            if i == 0:
                first = transform
            else:
                name = f"{self.id}.i.{i}"
                if name in instances:
                    raise ValueError(f"duplicate instances id {name}")
                export_id = f"{name}.{self.id}"
                if export_id in doc["parts"] or export_id in exported:
                    raise ValueError(f"duplicate export id {export_id}")
                copies[name] = dict(part=self.id, transform=transform)
        if first is None:
            raise ValueError("expected at least one placement")
        self._part["transform"] = first
        if copies:
            doc.setdefault("instances", {}).update(copies)
        return self

    def radial_instances(self, count, center=(0, 0, 0), radius=0.0, axis="y",
                         angle_deg=360.0, orient=True, start_angle_deg=0.0):
        """Place the original first. Positive angles follow the right-hand rule."""
        normal = _axis(axis)
        length = math.hypot(*normal)
        if not length or not math.isfinite(length) or len(normal) != 3:
            raise ValueError("expected a finite nonzero axis")
        x, y, z = n = tuple(v/length for v in normal)
        # Project +X (or +Y for an X axis) onto the plane, then take n cross u.
        basis = (0, 1, 0) if abs(x) > .999999 else (1, 0, 0)
        dot = sum(a*b for a, b in zip(basis, n))
        u = [a - dot*b for a, b in zip(basis, n)]
        norm = math.hypot(*u)
        a, b, c = u = [d/norm for d in u]
        v = (y*c - z*b, z*a - x*c, x*b - y*a)
        trs = self._part.get("transform", {})
        base = trs.get("rotation_xyzw", [0, 0, 0, 1])
        for i in _count(count):
            t = math.radians(start_angle_deg + i*angle_deg/count)
            cos, sin = math.cos(t), math.sin(t)
            pos = [p + radius*(r*cos + s*sin) for p, r, s in zip(center, u, v)]
            rotation = base
            if orient:
                half_sin = math.sin(t/2)
                turn = [d*half_sin for d in n] + [math.cos(t/2)]
                rotation = _quat_product(turn, base)
            if i == 0:
                self.at(pos).quat(rotation)
            else:
                self._copy_at(pos, rotation, trs.get("scale"))
        return self

    def grid_instances(self, count, step, origin=(0, 0, 0), plane="xy"):
        """Place the original at origin, then traverse the two plane axes in row order."""
        if plane not in ("xy", "xz", "yz", "yx", "zx", "zy"):
            raise ValueError("expected two distinct plane axes, e.g. xy or xz")
        a, b = ("xyz".index(c) for c in plane)
        nx, ny = (_count(n) for n in count)
        step = _pair(step)
        dx, dy = (step[a], step[b]) if len(step) == 3 else step
        for j in ny:
            for i in nx:
                pos = list(origin)
                pos[a] += i * dx
                pos[b] += j * dy
                if i == j == 0:
                    self.at(pos)
                else:
                    self.instance_at(pos)
        return self

    def _modifier(self, kind, compact, options, **params):
        stack = self._part.setdefault("modifiers", [])
        ids = {m["id"] for m in stack}
        n = 1
        while f"{kind}.{n}" in ids:
            n += 1
        modifier = dict(kind=kind, id=f"{kind}.{n}", enabled=True, **params)
        modifier.update(options)
        if modifier["id"] in ids:
            raise ValueError(f"duplicate modifier {modifier['id']}")
        stack.append(_fields(**modifier))
        return self

    def fair(self, iterations=1, strength=0.5, method="taubin", **options):
        """Relax vertex positions. This can change the silhouette."""
        return self._modifier("fair", None, options, iterations=iterations,
                              strength=strength, method=method)

    relax_vertices = fair

    def displace(self, amount, direction=None, seed=None, frequency=None, **options):
        return self._modifier("displace", None, options, amount=amount, direction=direction,
                              seed=seed, frequency=frequency)

    def qem_decimate(self, target_ratio, max_error=None, **options):
        return self._modifier("qem_decimate", None, options, target_ratio=target_ratio,
                              max_error=max_error)

    def uv_project(self, channel="uv0", method="box", tile_size=1, output="authored", **options):
        return self._modifier("uv_project", None, options, channel=channel, method=method,
                              tile_size=tile_size, output=output)

    def uv_transform(self, channel="uv0", **options):
        return self._modifier("uv_transform", None, options, channel=channel)

    def _geometry(self, op, **params):
        node_id = self.scene._available(f"{self.id}.{op}")
        self._part["geometry"] = self.scene.node(node_id, op, **params)
        return self

    def csg_subtract(self, cutter_node_id, cut_tag=None):
        return self._geometry("subtract", base=self.node_id, cutters=_node_ids(cutter_node_id),
                              cut_tag=cut_tag)

    def csg_union(self, other):
        return self._geometry("union", inputs=[self.node_id, *_node_ids(other)])

    def csg_intersect(self, other):
        return self._geometry("intersect", inputs=[self.node_id, *_node_ids(other)])

    def mirror(self, normal=(1, 0, 0), point=(0, 0, 0), merge=None):
        return self._geometry("mirror", input=self.node_id, normal=normal, point=point, merge=merge)

    def solidify(self, thickness, mode="shell", offset=0, fill_rim=True):
        return self._geometry("solidify", input=self.node_id, mode=mode, thickness=thickness,
                              offset=offset, fill_rim=fill_rim)

    def radial_array(self, count, angle_deg=360, axis=(0, 1, 0), center=(0, 0, 0), include_end=False):
        return self._geometry("radial_array", input=self.node_id, count=count, angle_deg=angle_deg,
                              axis=axis, center=center, include_end=include_end)

    def linear_array(self, count, step):
        return self._geometry("linear_array", input=self.node_id, count=count, step=step)

    def grid_array(self, count, step):
        return self._geometry("grid_array", input=self.node_id, count=count, step=step)


def _curve(path):
    return path if isinstance(path, dict) else dict(kind="polyline", points=path)


def _placement(translation, rotation_xyzw, scale):
    return _fields(translation=translation, rotation_xyzw=rotation_xyzw,
                   scale=None if scale is None else _vec3(scale)) or None


@dataclass(frozen=True)
class TileMapping:
    """Repeat an authored tile on LOD0. Reuse this frame across modules.

    Box mapping uses the dominant face axis. Supply a plane normal for planar
    mapping instead. Positive rotation acts on UV after division by tile size.
    """
    tile_size: float | tuple[float, float] = 1
    origin: tuple[float, float, float] = (0, 0, 0)
    space: str = "world"
    axis: str | tuple[float, float, float] | None = None
    rotate_deg: float = 0
    channel: str = "uv0"
    offset: tuple[float, float] = (0, 0)

    def __post_init__(self):
        size = self.tile_size
        if type(size) in (int, float):
            size = (size, size)
        size = _finite_components(size, 2, "tile_size")
        if min(size) < 1e-5 or self.space not in ("local", "world"):
            raise ValueError("use local or world space and a tile size of at least 1e-5 m")
        _identifier(self.channel, "UV channel")
        _number(self.rotate_deg, "rotate_deg")
        object.__setattr__(self, "tile_size", size)
        object.__setattr__(self, "origin", _finite_components(self.origin, 3, "origin"))
        object.__setattr__(self, "offset", _finite_components(self.offset, 2, "offset"))
        if self.axis is not None:
            object.__setattr__(self, "axis", _direction(self.axis))

    def apply(self, part, material=None, *, bevel=0, edges=None, segments=1,
              hard_angle=30, overrides=()):
        """Append a finish and authored projection. Return the same PartHandle.

        Each override is a (face selector, slot ID) pair and runs after the stack.
        A nonzero bevel changes topology. Choose a free channel on imported parts.
        """
        if not isinstance(part, PartHandle):
            raise TypeError("expected a PartHandle")
        if _number(bevel, "bevel") < 0 or (edges is not None and not bevel):
            raise ValueError("use a positive bevel width with an edge selection")
        if type(segments) is not int or not 1 <= segments <= 4096:
            raise ValueError("segments must be an integer in [1, 4096]")
        if edges is not None and (not isinstance(edges, dict) or edges.get("domain") != "edge"):
            raise ValueError("bevel needs an edge selector")
        if hard_angle is not None and not 0 <= _number(hard_angle, "hard_angle") <= 180:
            raise ValueError("expected hard_angle in [0, 180] or None")
        if material is not None:
            _identifier(material, "material")
        overrides = tuple(overrides)
        for faces, slot in overrides:
            if not isinstance(faces, dict) or faces.get("domain") != "face":
                raise ValueError("expected a face selector for each override")
            _identifier(slot, "material")
        part._require_inherited("modifiers")
        if material is not None:
            part._require_inherited("material")
        if overrides:
            part._require_inherited("material_overrides")
        if self.channel in part._attached_uvs():
            raise ValueError("choose a channel without an external attachment")
        if material is not None:
            part.material(material)
        if bevel:
            part.bevel(bevel, segments, selector=edges)
        if hard_angle is not None:
            part.hard_edges(Sel.edges.sharp(hard_angle))
        part.weighted_normals()
        method = "planar" if self.axis is not None else "box"
        part.uv_project(self.channel, method, self.tile_size, space=self.space,
                        axis=self.axis, origin=self.origin, rotate_deg=self.rotate_deg,
                        check_instance_phase=True if self.space == "world" else None)
        if any(self.offset):
            part.uv_transform(self.channel, offset=self.offset)
        for faces, slot in overrides:
            part.material_override(faces, slot)
        return part


Part = PartHandle


class SceneBuilder:
    """Build SceneDocument JSON in metres, e.g. Scene("Panel_01").

    The scene_id must match [A-Za-z_][A-Za-z0-9_.-]* (no spaces).
    Use node_only=True for cutters.
    """

    def __init__(self, scene_id, **options):
        self._doc = dict(schema_version=1, scene_id=scene_id, units="m", nodes={}, parts={}, **options)
        self._emitted = {}
        self._next_ids = {}

    def _put(self, section, id, data):
        entries = self._doc.setdefault(section, {})
        if id in entries:
            raise ValueError(f"duplicate {section} id {id}")
        entries[id] = _fields(**data)
        return self

    def material(self, name, base_color=(1, 1, 1, 1), metallic=0.0, roughness=0.5, emissive=None,
                 albedo=None, preview_projection=None, preview_tile_size=None, **options):
        if base_color is not None and len(base_color) == 3:
            base_color = [*base_color, 1]
        if albedo is not None:
            if not isinstance(albedo, dict):
                key = "resource" if albedo in self._doc.get("resources", {}) else "uri"
                albedo = {key: os.fspath(albedo)}
            options["textures"] = {**options.get("textures", {}), "albedo": albedo}
        return self._put("materials", name, dict(base_color=base_color, metallic=metallic,
                         roughness=roughness, emissive=emissive, preview_projection=preview_projection,
                         preview_tile_size=preview_tile_size, **options))

    def resource(self, id, uri, kind="texture", **options):
        return self._put("resources", id, dict(uri=os.fspath(uri), kind=kind, **options))

    def _available(self, stem, section="nodes"):
        entries = self._doc.get(section, {})
        n = self._next_ids.get((section, stem), 1)
        while f"{stem}.{n}" in entries:
            n += 1
        self._next_ids[section, stem] = n + 1
        return f"{stem}.{n}"

    def _emit(self, value, part, root=False, *, memo=None):
        """Resolve references in postorder, retaining one NodeId per expression object."""
        if memo is None:
            memo = self._emitted
        if isinstance(value, _Node):
            if value not in memo:
                params = self._emit(value.params, part, memo=memo)
                stem = "field" if isinstance(value, Sdf) else value.op
                name = f"{part}.geometry" if root else self._available(f"{part}.{stem}")
                memo[value] = self.node(name, value.op, **params)
            return memo[value]
        if isinstance(value, MappingProxyType):
            return {k: self._emit(v, part, memo=memo) for k, v in value.items()}
        if isinstance(value, tuple):
            return [self._emit(v, part, memo=memo) for v in value]
        return value

    def part(self, id, geo, material=None, tags=None, **options):
        """Emit a shared geometry DAG once, with a separate Part for each placement."""
        if not isinstance(geo, Geo):
            raise TypeError("s.part requires a Geo expression")
        if id in self._doc["parts"]:
            raise ValueError(f"duplicate parts id {id}")
        geometry = self._emit(geo, id, root=True)
        self._put("parts", id, dict(geometry=geometry, material=material,
                                    tags=[tags] if isinstance(tags, str) else tags, **options))
        return PartHandle(self, id)

    def node(self, id, op, **params):
        """Add a geometry-only node and return its id."""
        self._put("nodes", id, dict(op=op, **params))
        return id

    def _shape(self, id, op, *, node_only=False, material=None, tags=None,
               variant=None, variants=None, detail_tier=None, **params):
        node_id = self.node(id if node_only else f"{id}.geometry", op, **params)
        if node_only:
            return node_id
        self._put("parts", id, dict(geometry=node_id, material=material, tags=tags,
                                    variant=variant, variants=variants, detail_tier=detail_tier))
        return PartHandle(self, id)

    def box(self, id, size, min=(0, 0, 0), center=None, **options):
        size = _vec3(size)
        if center is not None:
            min = [c - s / 2 for c, s in zip(center, size)]
        return self._shape(id, "box", min=min, size=size, **options)

    def cylinder(self, id, radius, height, segments=32, center=(0, 0, 0), axis=(0, 1, 0), **options):
        return self._shape(id, "cylinder", center=center, axis=_axis(axis), radius=radius,
                           height=height, segments=segments, **options)

    def cone(self, id, bottom_radius, height, top_radius=0, segments=32, **options):
        return self._shape(id, "cone", bottom_radius=bottom_radius, top_radius=top_radius,
                           height=height, segments=segments, **options)

    def sphere(self, id, radius, center=(0, 0, 0), **options):
        return self._shape(id, "sphere", center=center, radius=radius, **options)

    def icosphere(self, id, radius, subdivisions=2, **options):
        return self._shape(id, "icosphere", radius=radius, subdivisions=subdivisions, **options)

    def capsule(self, id, radius, height, segments=32, rings=8, **options):
        return self._shape(id, "capsule", radius=radius, height=height, segments=segments,
                           rings=rings, **options)

    def torus(self, id, major_radius, minor_radius, major_segments=48, minor_segments=12, **options):
        return self._shape(id, "torus", major_radius=major_radius, minor_radius=minor_radius,
                           major_segments=major_segments, minor_segments=minor_segments, **options)

    def prism(self, id, radius, height, sides=6, **options):
        return self._shape(id, "prism", sides=sides, radius=radius, height=height, **options)

    def arch(self, id, width, height, depth, segments=32, **options):
        return self._shape(id, "arch", width=width, height=height, depth=depth,
                           segments=segments, **options)

    def disk(self, id, radius, normal=(0, 1, 0), segments=32, **options):
        return self._shape(id, "disk", radius=radius, normal=_axis(normal), segments=segments, **options)

    def plane(self, id, size, center=(0, 0, 0), **options):
        if "normal" in options:
            options["normal"] = _axis(options["normal"])
        return self._shape(id, "plane", size=size, center=center, **options)

    def grid(self, id, size, subdivisions_x=1, subdivisions_y=1, **options):
        if "normal" in options:
            options["normal"] = _axis(options["normal"])
        return self._shape(id, "grid", size=size, subdivisions_x=subdivisions_x,
                           subdivisions_y=subdivisions_y, **options)

    def profile(self, id, outer, holes=None, **options):
        return self.node(id, "profile", outer=outer, holes=holes, **options)

    def _profile(self, part, profile):
        if isinstance(profile, Profile):
            return self._emit(profile, part)
        if isinstance(profile, str):
            return profile
        params = profile if isinstance(profile, dict) else dict(outer=profile)
        return self.profile(self._available(f"{part}.profile"), **params)

    def extrude(self, id, profile, depth, **options):
        return self._shape(id, "extrude", profile=self._profile(id, profile), depth=depth, **options)

    def lathe(self, id, profile_rh, angle_deg=360, segments=32, mode="solid", **options):
        return self._shape(id, "lathe", profile_rh=profile_rh, angle_deg=angle_deg,
                           segments=segments, mode=mode, **options)

    def loft(self, id, sections, **options):
        """Sections are {profile, transform?} or (profile, translation) pairs along Z."""
        rings = []
        for section in sections:
            if isinstance(section, Section):
                ring = section._ring()
            elif isinstance(section, dict):
                ring = dict(section)
            elif isinstance(section, str):
                ring = dict(profile=section)
            else:
                profile, offset = section
                if isinstance(offset, (int, float)):
                    offset = [0, 0, offset]
                ring = dict(profile=profile, transform=dict(translation=offset))
            if "profile" in ring:
                ring["profile"] = self._profile(id, ring["profile"])
            rings.append(ring)
        return self._shape(id, "loft", sections=rings, **options)

    def sweep(self, id, profile, path, frame="bishop", **options):
        """Build geometry from a profile along a path. For swing clearance use checks."""
        return self._shape(id, "sweep", profile=self._profile(id, profile), path=_curve(path),
                           frame=frame, **options)

    def tube(self, id, path, outer_radius, inner_radius=None, segments=12, **options):
        return self._shape(id, "tube", path=_curve(path), outer_radius=outer_radius,
                           inner_radius=inner_radius, segments=segments, **options)

    def rope(self, id, path, radius, segments=12, **options):
        return self._shape(id, "rope", path=_curve(path), radius=radius, segments=segments, **options)

    def ribbon(self, id, path, width, **options):
        return self._shape(id, "ribbon", path=_curve(path), width=width, **options)

    def curve_wall(self, id, path, height, thickness, frame="upright", **options):
        return self._shape(id, "curve_wall", path=_curve(path), height=height, thickness=thickness,
                           frame=frame, **options)

    def curve_shell(self, id, path, profile, thickness, **options):
        return self._shape(id, "curve_shell", path=_curve(path), profile=self._profile(id, profile),
                           thickness=thickness, **options)

    def molding(self, id, path, profile, **options):
        return self._shape(id, "molding", path=_curve(path), profile=self._profile(id, profile), **options)

    def poly_build(self, id, vertices, faces, **options):
        return self._shape(id, "poly_build", vertices=vertices, faces=faces, **options)

    def sdf_surface(self, id, field, bounds, voxel_size=0.05, max_cells=2_000_000,
                    method="surface_nets", **options):
        if not isinstance(bounds, dict):
            lo, hi = bounds
            bounds = dict(min=lo, max=hi)
        if isinstance(field, Sdf):
            # Legacy recipes address part.field.N by postorder number per surface.
            field = self._emit(field, id, memo={})
        return self._shape(id, "field_surface", field=field, bounds=bounds, voxel_size=voxel_size,
                           max_cells=max_cells, method=method, **options)

    def instance(self, id, part, translation=None, rotation_xyzw=None, scale=None, **options):
        if isinstance(part, PartHandle):
            part = part.id
        options.setdefault("transform", _placement(translation, rotation_xyzw, scale))
        return self._put("instances", id, dict(part=part, **options))

    def relation(self, id, kind, **options):
        """Add a relation and return this builder. inside and keep_clear only validate."""
        return self._put("relations", id, dict(kind=kind, **options))

    def reference(self, id, resource, translation=None, rotation_xyzw=None, scale=None, **options):
        options.setdefault("transform", _placement(translation, rotation_xyzw, scale))
        return self._put("references", id, dict(resource=resource, **options))

    def layer(self, id, enabled=True, **options):
        return self._put("layers", id, dict(enabled=enabled, **options))

    def camera(self, id, position, target, **options):
        return self._put("cameras", id, dict(position=position, target=target, **options))

    def to_dict(self):
        # Normalize tuples and paths, and return an independent JSON snapshot.
        return json.loads(json.dumps(self._doc, allow_nan=False, default=os.fspath))

    def save(self, path):
        path = Path(path)
        path.write_text(json.dumps(self._doc, ensure_ascii=False, indent=2, allow_nan=False,
                                   default=os.fspath) + "\n", encoding="utf-8")
        return path


Scene = SceneBuilder


class Sdf(_Node):
    """Field expressions. Sampling and meshing are performed by Polykeel."""

    def __init__(self, inputs=(), **params):
        if len(inputs) == 1:
            super().__init__(params.pop("op"), input=inputs[0], **params)
        elif inputs:
            super().__init__("field_boolean", inputs=inputs, **params)
        else:
            super().__init__("field_primitive", **params)

    @staticmethod
    def sphere(center, radius):
        return Sdf(shape="sphere", center=center, radius=radius)

    @staticmethod
    def capsule(start, end, radius):
        return Sdf(shape="capsule", start=start, end=end, radius=radius)

    @staticmethod
    def torus(center, major_radius, minor_radius, axis=(0, 1, 0)):
        return Sdf(shape="torus", center=center, axis=_axis(axis),
                   major_radius=major_radius, minor_radius=minor_radius)

    @staticmethod
    def box(min, size):
        return Sdf(shape="box", min=min, size=_vec3(size))

    @staticmethod
    def rounded_box(center, size, radius):
        """Outer dimensions, with a circular fillet along each edge."""
        size = _vec3(size)
        if radius < 0 or 2 * radius > min(size):
            raise ValueError("radius must fit inside the box")
        low = [c - s / 2 for c, s in zip(center, size)]
        if radius == 0:
            return Sdf.box(low, size)
        return Sdf(shape="rounded_box", min=low, size=size, radius=radius)

    @staticmethod
    def ellipsoid(center, radii):
        return Sdf(shape="ellipsoid", center=center, radii=_vec3(radii))

    @staticmethod
    def cylinder(center, radius, height, axis=(0, 1, 0)):
        return Sdf(shape="cylinder", center=center, axis=_axis(axis), radius=radius, height=height)

    @staticmethod
    def cone(center, bottom_radius, top_radius, height, axis=(0, 1, 0)):
        return Sdf(shape="cone", center=center, axis=_axis(axis), bottom_radius=bottom_radius,
                   top_radius=top_radius, height=height)

    @staticmethod
    def plane(normal, offset=0):
        return Sdf(shape="plane", normal=_axis(normal), offset=offset)

    @staticmethod
    def height_noise(height, amplitude, frequency, octaves=4, seed=1):
        return Sdf(shape="height_noise", height=height, amplitude=amplitude,
                   frequency=frequency, octaves=octaves, seed=seed)

    def transform(self, translation=None, rotation_xyzw=None, scale=None):
        transform = _placement(translation, rotation_xyzw, scale)
        return Sdf((self,), op="field_transform", transform=transform or {"translation": [0, 0, 0]})

    def displace(self, amplitude, frequency, octaves=4, seed=1):
        return Sdf((self,), op="field_displace", amplitude=amplitude,
                   frequency=frequency, octaves=octaves, seed=seed)

    def union(self, other):
        return Sdf((self, other), mode="union")

    def diff(self, other):
        return Sdf((self, other), mode="difference")

    def intersect(self, other):
        return Sdf((self, other), mode="intersection")

    def smooth_union(self, other, k):
        return Sdf((self, other), mode="smooth_union", k=k)

    def smooth_diff(self, other, k):
        return Sdf((self, other), mode="smooth_difference", k=k)

    def smooth_intersect(self, other, k):
        return Sdf((self, other), mode="smooth_intersection", k=k)
