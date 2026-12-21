# Reconcile a session

Read live state before retrying a revisioned change.

Send `{"jsonrpc":"2.0","id":3,"method":"status","params":{}}` after negotiation. Compare the returned state with the expected revision. After a conflict, reload or reselect against the actual state before preparing a new patch.

[All features](../usage.md) · [Inspect selected elements](query.md) · [Cancel a pending call](cancel.md)
