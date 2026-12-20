// Rgba8UnormSrgb handles the final transfer function, including MSAA resolve.
struct Settings {
    clip: mat4x4f,
    light_clip: mat4x4f,
    model: mat4x4f,
    normal: mat4x4f,
    model_view: mat4x4f,
    view: mat4x4f,
    base: vec4f,
    emissive_metal: vec4f,
    surface: vec4f,
    uv_transform: vec4f,
    tile_rotate: vec4f,
    wire: vec4f,
    params: vec4f,
    ground: vec4f,
    key_direction: vec4f,
    flags: vec4u,
}
@group(0) @binding(0) var<uniform> u: Settings;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var albedo: texture_2d<f32>;
@group(0) @binding(3) var normals: texture_2d<f32>;
@group(0) @binding(4) var roughness: texture_2d<f32>;
@group(0) @binding(5) var previous: texture_2d<f32>;
@group(0) @binding(6) var metallic: texture_2d<f32>;
@group(0) @binding(7) var occlusion: texture_2d<f32>;
@group(1) @binding(0) var shadow_map: texture_depth_2d;
@group(1) @binding(1) var shadow_sampler: sampler_comparison;

struct Vertex {
    @location(0) position: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: vec4f,
    @location(4) bary: vec3f,
    @location(5) edges: vec3f,
    @location(6) face: vec3f,
    @location(7) weight: f32,
}
struct Surface {
    @builtin(position) pos: vec4f,
    @location(0) local: vec3f,
    @location(1) normal: vec3f,
    @location(2) uv: vec2f,
    @location(3) color: vec4f,
    @location(4) @interpolate(linear) bary: vec3f,
    @location(5) @interpolate(flat) edges: vec3f,
    @location(6) @interpolate(flat) face: vec3f,
    @location(7) weight: f32,
    @location(8) eye_space: vec3f,
}

@vertex fn shadow_vs(v: Vertex) -> @builtin(position) vec4f {
    return u.light_clip * vec4f(v.position,1.);
}

@vertex fn vs(v: Vertex) -> Surface {
    var out: Surface;
    out.pos = u.clip * vec4f(v.position, 1.);
    if u.flags.x == 12u && u.flags.z == 1u { out.pos.z = 0.5 * out.pos.w; }
    out.local = v.position;
    out.normal = (u.normal * vec4f(v.normal,0.)).xyz;
    out.face = v.face;
    out.uv = v.uv;
    out.color = v.color;
    out.bary = v.bary;
    out.edges = v.edges;
    out.weight = v.weight;
    out.eye_space = (u.model_view * vec4f(v.position,1.)).xyz;
    return out;
}

fn linear_rgb(c: vec3f) -> vec3f {
    return select(pow((c + 0.055) / 1.055, vec3f(2.4)), c / 12.92, c <= vec3f(0.04045));
}

fn aces(x: vec3f) -> vec3f {
    return saturate((x * (2.51*x + 0.03)) / (x * (2.43*x + 0.59) + 0.14));
}

fn visibility(p: vec3f, bias: f32, radius: f32) -> f32 {
    let clip = u.light_clip * vec4f(p,1.);
    let uv = clip.xy * vec2f(0.5,-0.5) + 0.5;
    if any(abs(clip.xy) > vec2f(1.)) || clip.z > 1. { return 1.; }
    let texel = radius/vec2f(textureDimensions(shadow_map));
    var sum = 0.;
    for (var i = -2; i<=2; i++) {
        for (var j = -2; j<=2; j++) {
            let offset = vec2f(f32(i),f32(j))*texel;
            sum += textureSampleCompareLevel(shadow_map,shadow_sampler,uv+offset,clip.z-bias);
        }
    }
    return sum/25.;
}

fn floor_shadow(uv: vec2f) -> f32 {
    // Unproject the pixel ray relative to the target, then intersect the floor.
    let xy = (uv-0.5) * vec2f(2.,-2.);
    let a = u.model_view * vec4f(xy,0.,1.);
    let b = u.model_view * vec4f(xy,1.,1.);
    let start = a.xyz/a.w;
    let ray = b.xyz/b.w-start;
    if ray.y >= -0.00001 || start.y < u.base.x {return 0.;}
    let hit = start + ray*((u.base.x-start.y)/ray.y);
    // A broad, deterministic disk kernel softens the cast shadow. Keep a
    // narrower contact component so thin feet still meet the ground.
    let clip = u.light_clip * vec4f(hit,1.);
    if any(abs(clip.xy)>vec2f(1.)) || clip.z>1. {return 0.;}
    let center = clip.xy*vec2f(0.5,-0.5)+0.5;
    let angle = 6.283185 * fract(52.982 * fract(dot(uv,vec2f(129.12,6.31))));
    var dir = vec2f(cos(angle),sin(angle));
    var sum = 0.;
    for (var i=0; i<64; i++) {
        let tap = center+dir*(0.034*sqrt((f32(i)+0.5)/64.));
        sum += textureSampleCompareLevel(shadow_map,shadow_sampler,tap,clip.z-0.0004);
        dir = mat2x2f(-0.737369,0.67549,-0.67549,-0.737369)*dir;
    }
    return 1.-mix(sum/64.,visibility(hit,0.0004,3.),0.16);
}

fn background(uv: vec2f) -> vec3f {
    if u.flags.z == 7u || u.flags.z == 9u { return vec3f(0.); }
    if u.flags.z == 2u { return vec3f(0.80,0.84,0.88); }
    let p = uv - vec2f(0.5,0.48);
    let radial = exp(-3.6 * dot(p,p));
    if u.flags.y == 0u {
        return vec3f(0.026,0.035,0.055) + vec3f(0.045,0.057,0.075)*radial;
    }
    let grad = smoothstep(0.0,1.0,uv.y);
    let wall = mix(vec3f(0.035,0.052,0.087),vec3f(0.19,0.225,0.27),grad);
    let d = (uv-u.ground.xy)/max(u.ground.zw,vec2f(0.001));
    let contact = 0.32*exp(-dot(d,d)*1.7);
    var shade = 0.;
    if (u.flags.w & 8u) != 0u {shade = floor_shadow(uv);}
    return (wall + vec3f(0.11,0.12,0.135)*radial)*(1.-contact)*(1.-0.36*shade);
}

fn reference(f: Surface) -> vec4f {
    let image = textureSampleLevel(albedo,smp,f.uv,0.);
    var rgb = image.rgb;
    var alpha = image.a*u.surface.y;
    if u.flags.y == 1u {
        rgb = abs(textureLoad(previous,vec2i(f.pos.xy),0).rgb - rgb);
    } else if u.flags.y == 2u {
        let texel = 1.0 / vec2f(textureDimensions(albedo));
        let dx = vec2f(texel.x,0.);
        let dy = vec2f(0.,texel.y);
        let gx = textureSampleLevel(albedo,smp,f.uv+dx,0.) - textureSampleLevel(albedo,smp,f.uv-dx,0.);
        let gy = textureSampleLevel(albedo,smp,f.uv+dy,0.) - textureSampleLevel(albedo,smp,f.uv-dy,0.);
        alpha *= smoothstep(0.03,0.45,length(gx)+length(gy));
        rgb = vec3f(1.,0.47,0.04);
    }
    return vec4f(rgb,alpha);
}

fn box_uv(p: vec3f, face: vec3f) -> vec2f {
    let a = abs(face);
    if a.x > max(a.y,a.z) {return vec2f(-sign(face.x)*p.z,p.y);}
    if a.y > a.z {return vec2f(p.x,-sign(face.y)*p.z);}
    return vec2f(sign(face.z)*p.x,p.y);
}

fn coordinates(f: Surface, face: vec3f) -> vec2f {
    var uv = f.uv;
    if u.flags.z == 1u {uv = box_uv(f.local,f.face)/u.tile_rotate.xy;}
    if u.flags.z == 2u {uv = box_uv((u.model*vec4f(f.local,1.)).xyz,face)/u.tile_rotate.xy;}
    let t = (uv - 0.5)*u.uv_transform.xy;
    let c = u.tile_rotate.w;
    let s = u.tile_rotate.z;
    return vec2f(t.x*c-t.y*s,t.x*s+t.y*c)+0.5+u.uv_transform.zw;
}

fn fresnel(f0: vec3f, cosine: f32) -> vec3f {
    return f0 + (1.-f0)*pow(1.-saturate(cosine),5.);
}

// Cook-Torrance with GGX distribution and height-correlated Smith visibility.
fn light(n: vec3f, v: vec3f, l: vec3f, radiance: vec3f, base: vec3f, metal: f32, rough: f32) -> vec3f {
    let h = normalize(v+l);
    let nv = max(dot(n,v),0.001);
    let nl = saturate(dot(n,l));
    let nh = saturate(dot(n,h));
    let alpha = rough*rough;
    let a2 = alpha*alpha;
    let d = nh*nh*(a2-1.)+1.;
    let distribution = a2/(3.141593*d*d);
    let gv = nl*sqrt(nv*nv*(1.-a2)+a2);
    let gl = nv*sqrt(nl*nl*(1.-a2)+a2);
    let visibility = 0.5/max(gv+gl,0.0001);
    let f = fresnel(mix(vec3f(0.04),base,metal),dot(v,h));
    let diffuse = (1.-f)*(1.-metal)*base/3.141593;
    return radiance*nl*(diffuse+distribution*visibility*f);
}

fn studio(n: vec3f, v: vec3f, base: vec3f, metal: f32, rough: f32, key: f32, ao: f32) -> vec3f {
    let sky = mix(vec3f(0.065,0.055,0.052),vec3f(0.38,0.44,0.55),saturate(n.y*0.5+0.5));
    let reflection = reflect(-v,n);
    let env = mix(vec3f(0.07,0.08,0.11),vec3f(0.67,0.78,0.94),smoothstep(-0.2,0.6,reflection.y));
    var result = base*sky*(1.-metal) + env*fresnel(mix(vec3f(0.04),base,metal),dot(v,n))*(1.-0.65*rough);
    result *= ao;
    result += key*light(n,v,u.key_direction.xyz,vec3f(3.65,3.32,2.96),base,metal,rough);
    result += light(n,v,normalize(vec3f(0.85,0.07,0.44)),vec3f(0.78,0.98,1.35),base,metal,rough);
    result += light(n,v,normalize(vec3f(0.40,0.66,-0.83)),vec3f(3.5,4.25,5.1),base,metal,rough);
    return result;
}

@fragment fn fs(f: Surface) -> @location(0) vec4f {
    let mode = u.flags.x;
    if mode == 11u {return vec4f(background(f.uv),1.);}
    if mode >= 12u {return reference(f);}

    let face = normalize((u.normal*vec4f(f.face,0.)).xyz);
    let uv = coordinates(f,face);
    let dx = dpdx(f.eye_space);
    let dy = dpdy(f.eye_space);
    let du = dpdx(uv);
    let dv = dpdy(uv);
    let gradient = sqrt(dpdx(f.bary)*dpdx(f.bary) + dpdy(f.bary)*dpdy(f.bary));
    let dist = f.bary/max(gradient,vec3f(1e-7));
    let mask = select(f.edges,vec3f(1.),u.flags.y == 1u);
    let d = select(vec3f(1e6),dist,mask>vec3f(0.5));
    let width = u.params.x*0.5;
    let coverage = 1.-smoothstep(width-0.55,width+0.55,min(d.x,min(d.y,d.z)));
    let line = coverage*u.params.y*u.wire.a;
    let wire = linear_rgb(u.wire.rgb);
    let opacity = u.surface.y;
    if mode == 2u {return vec4f(wire,line*opacity);}
    if mode == 3u {
        let corner = min(length(dist.xy),min(length(dist.yz),length(dist.xz)));
        let point = 1.-smoothstep(2.,3.,corner);
        return vec4f(mix(vec3f(0.02,0.32,0.51),vec3f(1.,0.54,0.06),point),max(point,line)*opacity);
    }
    if mode == 4u {
        let display = select(face, normalize(f.normal), (u.flags.w & 128u) != 0u);
        return vec4f(linear_rgb(display*0.5+0.5),opacity);
    }
    if mode == 7u {return vec4f(linear_rgb(u.base.rgb),1.);}
    if mode == 9u {
        let linear_depth = (-f.eye_space.z-u.params.z)/(u.params.w-u.params.z);
        return vec4f(linear_rgb(vec3f(saturate(1.-linear_depth))),1.);
    }
    if mode == 6u {
        let heat = mix(vec3f(0.015,0.075,0.29),vec3f(0.04,0.83,0.70),smoothstep(0.,0.5,f.weight));
        let rgb = mix(heat,vec3f(1.,0.18,0.015),smoothstep(0.5,1.,f.weight));
        return vec4f(select(vec3f(0.24),rgb,f.weight>=0.),opacity);
    }

    let v = select(normalize(-f.eye_space),vec3f(0.,0.,1.),u.surface.z>0.);
    var n = normalize((u.view*vec4f(f.normal,0.)).xyz);
    if dot(n,v)<0. {n = -n;}
    if mode == 10u {
        let rim = pow(1.-saturate(dot(n,v)),2.);
        return vec4f(mix(vec3f(0.12,0.68,0.91),wire,line),opacity*(0.23+0.53*rim+0.22*coverage));
    }
    var base = vec3f(0.48,0.515,0.56);
    var alpha = opacity;
    var rough = u.surface.x;
    var metal = u.emissive_metal.w;
    var ao = 1.;
    if mode == 1u {
        base = u.base.rgb*f.color.rgb;
        alpha *= u.base.a*f.color.a;
        if (u.flags.w & 1u) != 0u {
            let sample_color = textureSampleGrad(albedo,smp,uv,du,dv);
            base *= sample_color.rgb;
            alpha *= sample_color.a;
        } else if u.flags.z != 0u {
            let cell = (floor(uv.x)+floor(uv.y))*0.5;
            base *= select(0.52,1.,fract(cell)>0.25);
        }
        if (u.flags.w & 2u) != 0u {
            let tangent = dx*dv.y-dy*du.y;
            let determinant = du.x*dv.y-du.y*dv.x;
            if abs(determinant) > 1e-12 && length(tangent)>1e-10 {
                let t = normalize(tangent - n*dot(n,tangent))*sign(determinant);
                let b = normalize(cross(n,t))*sign(determinant*dot(cross(dx,dy),n));
                var normal_map = textureSampleGrad(normals,smp,uv,du,dv).xyz*2.-1.;
                if (u.flags.w & 512u) != 0u {normal_map.y = -normal_map.y;}
                n = normalize(mat3x3f(t,b,n)*normal_map);
            }
        }
        if (u.flags.w & 4u) != 0u {
            let r = textureSampleGrad(roughness,smp,uv,du,dv)[(u.flags.w >> 10u) & 3u];
            rough *= select(r, 1.-r, (u.flags.w & 64u) != 0u);
        }
        if (u.flags.w & 16u) != 0u {metal *= textureSampleGrad(metallic,smp,uv,du,dv)[(u.flags.w >> 12u) & 3u];}
        if (u.flags.w & 32u) != 0u {ao = textureSampleGrad(occlusion,smp,uv,du,dv)[(u.flags.w >> 14u) & 3u];}
    }
    if alpha < 0.001 {discard;}
    var key = 1.;
    if (u.flags.w & 8u) != 0u {
        let nl = saturate(dot(n,u.key_direction.xyz));
        key = visibility(f.local,0.00018+0.0009*(1.-nl),1.);
    }
    let hdr = studio(n,v,base,metal,clamp(rough,0.14,1.),key,ao) + u.emissive_metal.xyz;
    var rgb = aces(hdr);
    if (u.flags.w & 256u) != 0u {rgb = vec3f(dot(rgb, vec3f(0.2126, 0.7152, 0.0722)));}
    if mode == 5u {return vec4f(mix(rgb*0.55,vec3f(1.,0.24,0.025),line),alpha);}
    if u.surface.w > 0. {rgb = mix(rgb,vec3f(0.12,0.42,0.7),0.55);}
    return vec4f(mix(rgb,wire,line),alpha);
}
