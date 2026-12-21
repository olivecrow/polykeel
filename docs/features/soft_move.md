# Move a neighborhood

Apply proportional movement around selected vertices on scenes or indexed meshes.

After loading a mesh, use `pk.edit_mesh().soft_move("v:0", [0,0,.01], .02, falloff=.04, curve="smoothstep").commit()`. On a scene use the same method on the part. The full-strength radius and additional falloff width are in metres. The default width equals the radius. Use linear, smoothstep or constant. The compact tuple is `["soft_move","mesh/v:0",[0,0,.01],.02]`.

Use [geodesic distance](geodesic.md) to follow mesh edges. Distance is measured from the nearest seed. Connected restricts influence to the same island. Use `distance_metric="euclidean"` to cross gaps. For rotation or scale the pivot defaults to the mean of the seeds. Indexed meshes have identity placement and accept strength but no separate modifier mask, binding, preserve list or selector. Use the target itself. Check positions beyond the radius plus falloff and inspect the silhouette.

[Move along mesh edges](geodesic.md) · [All features](../usage.md) · [Height stamp](height_stamp.md) · [Indexed files](indexed_mesh.md)
