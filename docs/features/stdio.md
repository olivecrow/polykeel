# Start a local session

Reuse a loaded scene for multiple JSON-RPC requests.

Start `polykeel serve --stdio`. Send one line per request, beginning with `{"jsonrpc":"2.0","id":1,"method":"describe","params":{"protocol_versions":[1]}}`. Check the negotiated version and advertised methods. Use unique in-flight IDs. See [session examples](../agent-use.md#reuse-a-session).

For a client with one outstanding call, check `describe --json` for `session.sequential` and run `polykeel serve --stdio --sequential`. Negotiation, revision checks, EOF, idle timeout and `close` are unchanged. This mode executes one request through its reply before reading the next queued command. For status or cancellation during an active command, use the default mode. The synchronous Python client requests sequential execution from its child automatically. Set `POLYKEEL_STDIO_SEQUENTIAL=0` to opt out.

[All features](../usage.md) · [Load a session input](load.md) · [Reconcile a session](status.md) · [End a session](close.md)
