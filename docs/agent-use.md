# Calling PolyKeel from an agent

Use the executable for bounded work. Select a warm session when many operations share a scene. The working directory for these examples is the repository or local binary package root. See [getting started](../README.md#build-the-lamp) for the executable path.

## Discover the native commands

Start with `polykeel --version`, `polykeel describe` and `polykeel <command> --help`. Discovery lists capabilities, modes, styles, presets, macros and protocol versions. Some capabilities live in the session or SDK. The native CLI accepts positional scene and patch paths. Its output shape depends on the operation.

| Need | Native call | Read |
| --- | --- | --- |
| Evaluate a model | `build scene.json` | Revision, recomputed parts, triangle and vertex counts |
| Check it | `check scene.json` | `checks_run`, `passed`, diagnostic codes and affected parts |
| Inspect one selection | `capture scene.json shade iso_fr --out-dir views` | `paths`, camera and backend |
| Preview an edit | `patch scene.json edit.json --dry-run` | `would_apply`, diagnostics and unchanged scene |
| Write a new scene | `patch scene.json edit.json --out edited.json` | `applied` and the requested file |
| Export | `compile scene.json --out-dir out --name lamp` | `geometry_path`, `build_path`, output hashes and losses |

These examples omit the `polykeel` prefix in the table. Send large output to a local file and extract only fields needed for the next decision. Parse stdout and stderr separately. Keep the process exit code.

| Exit | Interpretation on this build |
| ---: | --- |
| 0 | Command completed. Read the operation fields. A dry run leaves `applied` false. |
| 1 | Execution error. A missing scene also follows this path. Inspect stderr. |
| 2 | CLI argument or parameter error. Inspect stderr. |
| 3 | Completed but a check failed or a non-preview edit was rejected. Read stdout. |

Handled errors typically carry a JSON `error` on stderr, including a numeric code and sometimes a diagnostic in `data.code`. If interrupted, reconcile the output manifest and revision before retrying. Use new destinations and keep an original. A dry run can still produce diagnostic artifacts.

## Preview a repair

The windowed wall includes a deliberate swing obstruction. Use an empty destination for each attempt. Run these commands individually. The first one should exit 3 with a `door_sweep` finding.

```sh
polykeel check examples/windowed-wall/scene.json
polykeel patch examples/windowed-wall/scene.json examples/windowed-wall/patch-move-post.json --dry-run
polykeel patch examples/windowed-wall/scene.json examples/windowed-wall/patch-move-post.json --out moved.json
polykeel check moved.json
```

The preview should report `would_apply: true`. The next call moves the post in a new file. Expect the final check to pass. The supplied patch requests an inspection, which may require a graphics adapter.

## Reuse a session

With Python 3.14 and the executable available on PATH, run the following from the same root. The SDK uses Python's standard library.

```python
from pathlib import Path
from shutil import which
import sys
sys.path.insert(0, str(Path("sdk/python").resolve()))
from polykeel import PolykeelSession

exe = which("polykeel")
assert exe, "Add PolyKeel to PATH first"
with PolykeelSession(exe_path=exe) as pk:
    pk.load_path(Path("examples/desk-lamp/scene.json").resolve())
    build = pk.build()
    audit = pk.check()
    print(build["total_triangles"], audit["passed"])
```

Expect `18308 True`. For a raw `polykeel serve --stdio` connection, exchange one JSON-RPC 2.0 object per line. Start with

```json
{"jsonrpc":"2.0","id":1,"method":"describe","params":{"protocol_versions":[1]}}
```

Match the reply by ID. Require protocol 1, then load a scene. Keep its revision with the next edit. On `REVISION_CONFLICT`, fetch status, reconcile the scene and prepare a new edit. Check `applied` before advancing the revision. End the owned process with `close` (scope `session`) or the SDK context manager.

The optional `mcp` command is a separate adapter. Direct CLI and stdio calls require no MCP setup. A session protocol number and a scene schema number each apply only to their own data.
