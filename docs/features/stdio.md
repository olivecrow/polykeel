# Start a local session

Reuse a loaded scene for multiple JSON-RPC requests.

Start `polykeel serve --stdio`. Send one line per request, beginning with `{"jsonrpc":"2.0","id":1,"method":"describe","params":{"protocol_versions":[1]}}`. Check the negotiated version and advertised methods. Use unique in-flight IDs. See [session examples](../agent-use.md#reuse-a-session).

[All features](../usage.md) · [Load a session input](load.md) · [Reconcile a session](status.md) · [End a session](close.md)
