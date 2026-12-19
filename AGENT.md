# PolyKeel · agent quick start

Run `polykeel describe --json` once per build. For unfamiliar options use `polykeel describe check --schema --json`.

Save `lamp.json` at the package root.

```json
{"interface_version":1,"request_id":"lamp-1","inputs":{"scene":"examples/desk-lamp/scene.json"},"params":{}}
```

Run `polykeel check --request lamp.json --json`. Require exit 0 and `passed:true`. Exit 3 means failed checks or a rejected edit, 2 means fix the request, 1 means execution or validation could not finish. Read `error.code` or `diagnostics`.

Preview `patch` with `dry_run:true`. Check `would_apply`. Use fresh output directories for writes. See [operations and sessions](docs/agent-use.md) as needed.
