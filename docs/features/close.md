# End a session

Release a caller-owned process when work is complete.

Exit the Python context manager or send `{"jsonrpc":"2.0","id":8,"method":"close","params":{"scope":"session"}}`. Consume the reply and close the input stream. Reopen and load saved files for a later session.

[All features](../usage.md) · [Start a local session](stdio.md) · [Reconcile a session](status.md)
