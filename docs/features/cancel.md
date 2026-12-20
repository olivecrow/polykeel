# Cancel a pending call

Target a request by its in-flight ID.

Send `{"jsonrpc":"2.0","id":5,"method":"cancel","params":{"request_id":4}}`. Read both replies. A call may already have finished or committed. Inspect revision and output files before repeating a write.

[All features](../usage.md) · [Reconcile a session](status.md) · [End a session](close.md)
