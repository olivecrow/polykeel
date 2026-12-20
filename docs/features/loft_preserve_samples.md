# Preserve loft samples

Retain authored ring samples when adjacent sections differ.

Call `scene.loft("rim", sections, preserve_samples=True)`. Compare the section vertices against the original rings and inspect connecting faces. Omitting the option retains the older resampling behavior. See [sampling](../asset-review.md#sampling).

[All features](../usage.md) · [Render an inspection](inspect.md) · [Edit an indexed mesh](indexed_mesh.md)
