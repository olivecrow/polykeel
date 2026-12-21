// Convert one static BufferGeometry in its own coordinate system. No imports.
// Pass explicit, stable names for the geometry's draw groups when available.
export function indexedAsset(geometry, {part, pivot, groups = [], joinSeams = false} = {}) {
  const rows = attribute => attribute && Array.from({length: attribute.count}, (_, i) =>
    attribute.itemSize === 2 ? [attribute.getX(i), attribute.getY(i)]
      : [attribute.getX(i), attribute.getY(i), attribute.getZ(i)]);
  const positions = rows(geometry.getAttribute("position"));
  const index = geometry.getIndex();
  const count = index ? index.count : positions.length;
  if (count % 3) throw new Error("Expected triangle geometry");
  const id = i => index ? index.getX(i) : i;
  const triangles = Array.from({length: count / 3}, (_, k) =>
    [id(3*k), id(3*k+1), id(3*k+2)]);
  const surfaces = geometry.groups.map(({start, count, materialIndex}, i) => ({
    first: start / 3, triangles: count / 3, group: groups[i] ?? String(i),
    material_index: materialIndex
  }));
  return {part: part ?? (geometry.name || "asset"), pivot, positions, triangles,
    uvs: rows(geometry.getAttribute("uv")), normals: rows(geometry.getAttribute("normal")),
    surfaces, join_seams: joinSeams};
}
