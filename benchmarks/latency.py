"""Time a fresh process, a serial session and completed PNG output.

Run python benchmarks/latency.py model.obj --preview views.json --output run.json.
Use an object accepted by inspect_asset for --preview. The default is four views.
The asset stays read-only. Every capture writes a new temporary directory.
Use --combined for an additional fresh load and first preview in one request.
"""
import argparse
import hashlib
import json
from pathlib import Path
import statistics
import subprocess
import sys
from tempfile import TemporaryDirectory
from time import perf_counter_ns

ROOT = Path(__file__).resolve().parents[1]


def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def measure(args):
    sys.path.insert(0, str(args.sdk.resolve()))
    import polykeel as pk

    exe = args.exe.resolve(strict=True)
    source = args.asset.resolve(strict=True)
    preview = (json.loads(args.preview.read_bytes()) if args.preview else
               dict(views=["front", "back", "right", "iso_fr"]))
    if preview.keys() & {"compare", "lights", "materials"}:
        raise ValueError("supply a camera list without comparisons, lights or maps")
    if not preview.get("views"):
        raise ValueError("expected at least one view")
    if any(isinstance(view, dict) and "reference" in view for view in preview["views"]):
        raise ValueError("reference overlays require separate external images")
    data = dict(exe=sha(exe), sdk=sha(pk.__file__), asset=sha(source), preview=preview,
                times_ms={}, png_hashes={}, reused_images={})

    def time(name, call, *a, **kw):
        t0 = perf_counter_ns()
        value = call(*a, **kw)
        data["times_ms"].setdefault(name, []).append((perf_counter_ns() - t0) / 1e6)
        return value

    def close(name, session):
        proc = session._proc
        time(name, session.close)
        if proc.returncode != 0:
            raise RuntimeError("session did not exit successfully")

    def record(name, paths, reused=None):
        values = [sha(path) for path in paths]
        if not values or data["png_hashes"].setdefault(name, values) != values:
            raise RuntimeError(f"inconsistent output for {name}")
        if reused is not None:
            data["reused_images"].setdefault(name, []).append(reused)

    for trial in range(args.runs):
        with TemporaryDirectory(prefix="polykeel-") as temp:
            root = Path(temp)
            time("describe", subprocess.check_output, [exe, "describe", "--json"])
            for _ in range(3):
                empty = pk.PolykeelSession(exe_path=exe, artifact_dir=root)
                time("startup", empty.__enter__)
                try:
                    for _ in range(3):
                        time("status", empty.status)
                finally:
                    close("exit", empty)
            session = pk.PolykeelSession(exe_path=exe, artifact_dir=root)
            time("ready", session.__enter__)
            try:
                time("load", session.load_asset, source)
                for label, options in [
                    ("first", preview),
                    ("repeat", preview),
                    ("changed", dict(preview, lights=[[.51, .86, .71]])),
                    ("one_changed", dict(preview, lights=[[.23, .82, .71]],
                                         views=preview["views"][:1])),
                    ("one_repeat", dict(preview, views=preview["views"][:1])),
                ]:
                    result = time(label, session.inspect_asset, root/label, **options)
                    data.update(adapter=result["adapter"], backend=result["backend"])
                    record(label, result["paths"], result.get("reused_images"))
            finally:
                close("gpu_exit", session)
            job = dict(interface_version=1, request_id=f"inspect-{trial}",
                       inputs=dict(asset=str(source)), params=dict(preview=preview),
                       output_dir=str(root/"job"))
            report = time("one_shot", subprocess.check_output,
                          [exe, "inspect", "--request", "-", "--json"], input=json.dumps(job).encode())
            if not json.loads(report)["ok"]:
                raise RuntimeError("one-shot inspection failed")
            # Use manifest order even when the list contains more than ten modes.
            manifest = next((root/"job").rglob("captures.json"))
            rows = json.loads(manifest.read_bytes())["captures"]
            record("one_shot", [manifest.parent / row["path"] for row in rows])
            hashes = data["png_hashes"]
            if not (hashes["first"] == hashes["repeat"] == hashes["one_shot"]):
                raise RuntimeError("capture changed across sessions")
            if args.combined:
                combined = pk.PolykeelSession(exe_path=exe, artifact_dir=root)
                time("combined_ready", combined.__enter__)
                try:
                    result = time("combined", combined.inspect_asset, root/"combined",
                                  source=source, **preview)
                    record("combined", result["paths"], result["reused_images"])
                    if result["reused_images"] or hashes["combined"] != hashes["first"]:
                        raise RuntimeError("combined load and inspection changed the result")
                finally:
                    close("combined_exit", combined)
    data["median_ms"] = {key: statistics.median(values) for key, values in data["times_ms"].items()}
    return data


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("asset", type=Path)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--preview", type=Path)
    parser.add_argument("--combined", action="store_true",
                        help="also time a single load_preview request on a fresh session")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--sdk", type=Path, default=ROOT/"sdk/python")
    parser.add_argument("--exe", type=Path,
                        default=ROOT/"target/release"/("polykeel.exe" if sys.platform == "win32" else "polykeel"))
    options = parser.parse_args()
    if options.runs < 1 or options.output.exists():
        parser.error("use at least one run and a new output path")
    result = measure(options)
    options.output.write_text(json.dumps(result, indent=2), encoding="utf-8")
    print(json.dumps(result["median_ms"], indent=2))
