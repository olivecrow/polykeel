# Exchange UV corners

Export triangulated geometry and bind a returned channel.

Set `params.uv_handoff` on a compile job for the [door](../../examples/door/README.md). Keep the corner map and both source digests. Match every returned UV to a face corner once. Reopen the OBJ and check its actual texture indices, especially when both uv0 and a named channel exist. See [exchange](../exchange.md).

[All features](../usage.md) · [Export a model](compile.md) · [Prepare projection pairs](bake_handoff.md)
