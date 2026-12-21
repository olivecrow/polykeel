// Usage: node three.mjs /path/to/three.module.js grid_dir n result.json [samples]
// CPU BufferGeometry edits. Index capacity, adjacency and spatial queries are
// application code. No GPU upload, scene rebuild or serialization per sample.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { strict as assert } from "node:assert";
import { hrtime } from "node:process";

const [threePath, folder, size, output, reps = "100"] = process.argv.slice(2);
const THREE = await import(pathToFileURL(threePath));
const n = Number(size), samples = Number(reps), base = (n+1)**2, tris = 2*n*n+1;
let vertices = base + 8, triangles = tris, wires = 0;
const us = {};
function timed(name, fn) {
    const t = hrtime.bigint();
    const r = fn();
    (us[name] ??= []).push(Number(hrtime.bigint()-t)/1000);
    return r;
}

function load() {
    const mesh = new THREE.BufferGeometry(), wire = new THREE.BufferGeometry();
    const pos = new THREE.BufferAttribute(new Float32Array(3*(vertices+4*samples+1)),3);
    const idx = new THREE.BufferAttribute(new Uint32Array(3*(triangles+8*samples+1)),1);
    const line = new THREE.BufferAttribute(new Uint32Array(2*samples),1);
    const source = readFileSync(join(folder,"positions.f64"));
    const indices = readFileSync(join(folder,"triangles.u32"));
    assert.equal(source.length, vertices*24);
    assert.equal(indices.length, triangles*12);
    pos.array.set(new Float64Array(source.buffer, source.byteOffset, vertices*3));
    idx.array.set(new Uint32Array(indices.buffer, indices.byteOffset, triangles*3));
    for (const a of [pos,idx,line]) a.setUsage(THREE.DynamicDrawUsage);
    mesh.setAttribute("position",pos).setIndex(idx);
    wire.setAttribute("position",pos).setIndex(line);
    mesh.setDrawRange(0,triangles*3);
    wire.setDrawRange(0,0);

    // Immutable vertex -> incident triangles CSR for the disjoint patches.
    // Base labels are used only for the pre-edit query (as in BMesh).
    const parent = new Uint32Array(vertices);
    for (let i=0;i<vertices;i++) parent[i] = i;
    function root(a) {
        while (parent[a]!==a) {parent[a]=parent[parent[a]]; a=parent[a];}
        return a;
    }
    function merge(a,b) {
        a=root(a); b=root(b);
        parent[Math.max(a,b)] = Math.min(a,b);
    }
    const offsets = new Uint32Array(vertices+1), faces = new Uint32Array(3*tris);
    const leaves = new Float32Array(6*Math.ceil(tris/64));
    for (let i=0;i<leaves.length;i+=6) {
        leaves.fill(Infinity,i,i+3);
        leaves.fill(-Infinity,i+3,i+6);
    }
    for (let f=0;f<tris;f++) {
        const first=idx.getX(f*3), k=6*(f>>6);
        for (let j=0;j<3;j++) {
            const v=idx.getX(f*3+j);
            if (j>0) merge(first,v);
            offsets[v]++;
            const x=pos.getX(v), y=pos.getY(v), z=pos.getZ(v);
            if (x<leaves[k]) leaves[k]=x;
            if (y<leaves[k+1]) leaves[k+1]=y;
            if (z<leaves[k+2]) leaves[k+2]=z;
            if (x>leaves[k+3]) leaves[k+3]=x;
            if (y>leaves[k+4]) leaves[k+4]=y;
            if (z>leaves[k+5]) leaves[k+5]=z;
        }
    }
    let total=0;
    for (let i=0;i<offsets.length;i++) {total+=offsets[i]; offsets[i]=total;}
    for (let i=tris*3-1;i>=0;i--) {
        faces[--offsets[idx.getX(i)]]=Math.floor(i/3);
    }
    for (let i=0;i<vertices;i++) parent[i]=root(i);
    const levels=[leaves];
    while (levels.at(-1).length>6) {
        const from=levels.at(-1), to=new Float32Array(6*Math.ceil(from.length/96));
        for (let i=0;i<from.length;i+=6) {
            const k=6*Math.floor(i/96);
            if (!(i%96)) {to.set(from.subarray(i,i+6),k); continue;}
            for (let j=0;j<3;j++) {
                to[k+j]=Math.min(to[k+j],from[i+j]);
                to[k+j+3]=Math.max(to[k+j+3],from[i+j+3]);
            }
        }
        levels.push(to);
    }
    return {mesh,wire,pos,idx,line,parent,levels,offsets,faces};
}
const {mesh,wire,pos,idx,line,parent,levels,offsets,faces}=timed("prepare",load);
const box=new THREE.Box3(new THREE.Vector3(0,0,-0.1),new THREE.Vector3(1,1,0.1));
const tmp=new THREE.Box3(), tri=new THREE.Triangle(), normal=new THREE.Vector3();
function region() {
    const hits=[];
    function visit(l,i) {
        const a=levels[l];
        tmp.min.fromArray(a,i*6);
        tmp.max.fromArray(a,i*6+3);
        if (!box.intersectsBox(tmp)) return;
        if (l>0) {
            for (let j=i*16;j<Math.min((i+1)*16,levels[l-1].length/6);j++) visit(l-1,j);
            return;
        }
        for (let f=i*64;f<Math.min((i+1)*64,tris);f++) {
            const v=idx.getX(f*3);
            if (parent[v]!==parent[idx.getX(0)]) continue;
            tri.a.fromBufferAttribute(pos,v);
            tri.b.fromBufferAttribute(pos,idx.getX(f*3+1));
            tri.c.fromBufferAttribute(pos,idx.getX(f*3+2));
            if (!box.containsPoint(tri.a) || !box.containsPoint(tri.b) || !box.containsPoint(tri.c)) continue;
            const area=tri.getArea();
            if (area>=.49 && area<=.51 && tri.getNormal(normal).z>=Math.cos(Math.PI/36)) hits.push(f);
        }
    }
    visit(levels.length-1,0);
    assert.deepEqual(hits,[0,1]);
}
function dirty(attr, start, count) {
    attr.addUpdateRange(start,count);
    attr.needsUpdate=true;
}
function vertex(x,y,z) {
    pos.setXYZ(vertices,x,y,z);
    dirty(pos,vertices*3,3);
    return vertices++;
}
function addWire(a,b) {
    const i=2*wires++;
    line.setX(i,a).setX(i+1,b);
    dirty(line,i,2);
    wire.setDrawRange(0,2*wires);
}
function put(f,a,b,c) {
    const i=3*f;
    idx.setX(i,a).setX(i+1,b).setX(i+2,c);
    dirty(idx,i,3);
}
function append(a,b,c) {
    put(triangles++,a,b,c);
    mesh.setDrawRange(0,3*triangles);
}
function readFace(f) {return [idx.getX(3*f),idx.getX(3*f+1),idx.getX(3*f+2)];}
function split(a,b,skip=-1) {
    const m=vertex((pos.getX(a)+pos.getX(b))/2,(pos.getY(a)+pos.getY(b))/2,(pos.getZ(a)+pos.getZ(b))/2);
    let count=0;
    for (let i=offsets[a];i<offsets[a+1];i++) {
        const f=faces[i];
        if (f===skip) continue;
        const vs=readFace(f);
        const j=vs.indexOf(a);
        if (j===-1 || !vs.includes(b)) continue;
        const [u,v]=vs[(j+1)%3]===b?[a,b]:[b,a];
        const w=vs[(vs.indexOf(v)+1)%3];
        put(f,u,m,w);
        append(m,v,w);
        count++;
    }
    assert.equal(count,skip===-1?2:1);
    return m;
}
function splitFace(f) {
    const [a,b,c]=readFace(f);
    const x=split(a,b,f), y=split(b,c,f), z=split(c,a,f);
    put(f,a,x,z);
    append(x,b,y);
    append(z,y,c);
    append(x,y,z);
}
for (let i=0;i<samples;i++) timed("island_box",region);
for (let i=0;i<samples;i++) {
    timed("add_vertex",()=>vertex(0,0,4));
    timed("add_edge",()=>addWire(base+3,base+4));
    timed("add_face",()=>append(base+5,base+6,base+7));
    assert.deepEqual(readFace(triangles-1),[base+5,base+6,base+7]);
    timed("delete_face",()=>mesh.setDrawRange(0,3*--triangles));
    timed("delete_edge",()=>wire.setDrawRange(0,2*--wires));
    timed("delete_vertex",()=>--vertices);
}
for (let i=0;i<samples;i++) {
    const x=4+(i%10)*5, y=4+Math.floor(i/10)*5, a=(n+1)*y+x;
    timed("subdivide_edge",()=>split(a,a+n+2));
    timed("subdivide_face",()=>splitFace(2*(n*y+x+2)));
}
assert.equal(vertices,base+8+4*samples);
assert.equal(triangles,tris+8*samples);
assert.equal(mesh.drawRange.count,triangles*3);
assert.equal(wire.drawRange.count,0);
for (let f=tris;f<triangles;f++) {
    const [a,b,c]=readFace(f);
    assert.ok(Math.max(a,b,c)<vertices);
    tri.a.fromBufferAttribute(pos,a);
    tri.b.fromBufferAttribute(pos,b);
    tri.c.fromBufferAttribute(pos,c);
    assert.ok(tri.getArea()>0 && tri.getNormal(normal).z>0);
}
// Remove original, nonoverlapping interior elements. Tail triangles fill
// holes. Their IDs may change. Original CSR remains valid for every untouched
// neighborhood because the tail stays far from all preselected neighborhoods.
function removeFace(f) {
    const last=--triangles;
    if (last!==f) put(f,...readFace(last));
    mesh.setDrawRange(0,3*triangles);
}
function removeStar(a,b) {
    const ids=[];
    for (let i=offsets[a];i<offsets[a+1];i++) {
        const f=faces[i], vs=readFace(f);
        if (vs.includes(a) && (b===undefined || vs.includes(b))) ids.push(f);
    }
    assert.equal(ids.length,b===undefined?6:2);
    for (const f of ids) removeFace(f);
}
const dead=new Set();
if (n>=128) {
    for (let i=0;i<samples;i++) {
        const x=4+(i%10)*5, y=64+Math.floor(i/10)*5;
        const a=(n+1)*y+x+2, v=(n+1)*(y+2)+x+4;
        timed("delete_interior_face",()=>removeFace(2*(n*y+x)));
        timed("delete_interior_edge",()=>removeStar(a,a+n+2));
        timed("delete_interior_vertex",()=>{removeStar(v); dead.add(v);});
    }
    assert.equal(dead.size,samples);
    assert.equal(triangles,tris-samples);
    for (let i=0;i<triangles*3;i++) assert.ok(!dead.has(idx.getX(i)));
}
writeFileSync(output,JSON.stringify({revision:THREE.REVISION,node:process.version,size:n,triangles:tris,final:{vertices:vertices-dead.size,triangles},us},null,1));
for (const [key,values] of Object.entries(us)) {
    const sorted=values.slice().sort((a,b)=>a-b);
    console.log(key,values.length,...[.50,.95,1].map(p=>sorted[Math.ceil(p*values.length)-1]));
}
mesh.dispose();
wire.dispose();
