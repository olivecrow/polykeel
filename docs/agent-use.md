# Calling PolyKeel from an agent

Use the executable for bounded work. Select a warm session when many operations share a scene. The working directory for these examples is the repository or local binary package root. See [getting started](../README.md#build-the-lamp) for the executable path.

Choose [modeling operations](operations.md) by intent. Only the job names below go after the executable in Keel v1.

## Compact JSON jobs

Start with the [short agent guide](../AGENTS.md#quick-start). Run `polykeel <op> --request job.json --json`. Use `-` for one UTF-8 document on stdin followed by EOF. Paths resolve from the job file or the working directory for stdin. Nested files own their paths. Inspect `polykeel describe <op> --schema --json` only when needed.

Use [asset review](asset-review.md) for `inputs.asset` with `check` or `inspect`. This path accepts static external meshes and requires no scene. Supply `inputs.scene` for scene jobs. The [file check](../examples/file-check/README.md) accepts `inputs.glb` alone or with a scene. Use a new `output_dir` for writes. Follow paths in `artifacts` relative to that directory. The complete list is in `keel_result.json`. If a process ends without a valid reply, check the manifest before retrying.

| Operation | Call details |
| --- | --- |
| `build` | Use `params:{}` for part, vertex and triangle counts. |
| `check` | Use `params.review` for `inputs.asset`. For a scene, omit `checks` for all declared checks. A new process evaluates the full scene. A scene alone with no checks returns `CHECK_INCOMPLETE`. With a GLB, file checks always run. Add `output_dir` to keep the full audit even on exit 3. |
| `inspect` | Use `params.preview` for `inputs.asset`. Use `params:{"target":"shade","direction":"iso_fr"}` for a lamp preview. A renderer is required. |
| `compile` | Choose `format` and `base_name`. Add `uv_handoff` with part IDs or `bake_handoff` with pair records for [file exchange](exchange.md). |
| `patch` | Supply `inputs.patch` with a scene patch or compact edit. Reserve review edits for the native session. |

Preview the wall repair from the repository root with `polykeel patch --request preview.json --json` and this `preview.json`.

```json
{"interface_version":1,"request_id":"move-1","inputs":{"scene":"examples/windowed-wall/scene.json","patch":"examples/windowed-wall/patch-move-post.json"},"params":{},"dry_run":true}
```

Check `would_apply`, `would_read` and `would_write`. The scene input includes its linked resources. Preview lists requested captures (`inspect` or compact `see`) without rendering them. Rejected edits list no writes.

To apply, set `dry_run` to false, copy `result.scene_sha256` to `params.scene_sha256` and add a fresh `output_dir`. The digest guards the scene file. References stay linked to their original resources. A failed requested capture blocks publication. Run `check` on the new `scene.json`. Session revisions apply only within their live session.

Reports show up to two diagnostic groups. Scene lists show up to eight items. File findings and cost rankings show up to five IDs or rows. Check `truncated`, `diagnostics_total` and list totals. A null verdict gives no quality guarantee. Use the [native commands](#discover-the-native-commands) below for more detail or direct session control.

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

For repeated changes to a large triangle mesh, [load one mesh, select a region and edit it in place](local-edit.md). Use `load_mesh` once, `pick` and `edit_mesh` as needed, then `save_mesh` for a compact geometry snapshot.

With Python 3.14 and the executable available on PATH, run the following from the same root. The SDK uses Python's standard library. In a checkout, `PolykeelSession()` looks for `target/release` then `target/debug`. Pass `exe_path` to select a specific executable. Check `pk.describe()["capabilities"]` before invoking optional session methods.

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

The Python SDK sends one request at a time. For [sequential stdio](features/stdio.md), read `session.sequential` from file discovery. Use the default supervisor for concurrent control messages. Wait for process exit after closing a session.

Each request needs a unique string or integer ID while it is in flight. To cancel a request, send `cancel` with a new ID and the target ID in `params.request_id`. The session protocol and scene schema have independent versions.

In Python, catch `PolykeelError` for handled failures. `code` is the session's numeric RPC code or the one-shot job's string code. `native_code` preserves an available engine diagnostic, e.g. `SELECTOR_GUARD_FAILED`. For a job, inspect `field` and `retryable`. A completed GLB check returns a dict even on exit 3.
