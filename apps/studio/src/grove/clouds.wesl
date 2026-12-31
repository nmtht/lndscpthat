import bevy_pbr::render::forward_io::VertexOutput;
struct SkyParams {
    camera: vec4<f32>,
    cloud: vec4<f32>,
    sun: vec4<f32>,
    light: vec4<f32>,
}
@group(3) @binding(0) var<uniform> sky: SkyParams;
fn hash(p:vec2<f32>)->f32{
    var q=fract(vec3<f32>(p.x,p.y,p.x)*0.1031);
    q+=vec3<f32>(dot(q,q.yzx+vec3<f32>(33.33)));
    return fract((q.x+q.y)*q.z);
}
fn value_noise(p:vec2<f32>)->f32{
    let i=floor(p);var f=fract(p);f=f*f*(3.0-2.0*f);
    return mix(mix(hash(i),hash(i+vec2<f32>(1.0,0.0)),f.x),
        mix(hash(i+vec2<f32>(0.0,1.0)),hash(i+vec2<f32>(1.0,1.0)),f.x),f.y);
}
fn fbm(p:vec2<f32>,detail:f32)->f32{
    var v=value_noise(p)*0.54+value_noise(p*2.08+vec2<f32>(2.7,7.3))*0.25+
        value_noise(p*4.21+vec2<f32>(19.4,8.0))*0.13;
    if detail>1.5 {
        v+=value_noise(p*8.5+vec2<f32>(8.0,3.8))*0.055+
           value_noise(p*16.3)*0.025;
    }else{
        v+=value_noise(p*7.9)*0.08;
    }
    return v;
}
fn coverage(n:f32,cover:f32)->f32{
    let threshold=mix(0.84,0.36,pow(cover,0.86));
    return smoothstep(threshold-0.055,threshold+0.14,n);
}
@fragment
fn fragment(vtx:VertexOutput)->@location(0) vec4<f32>{
    let ray=normalize(vtx.world_position.xyz-sky.camera.xyz);
    if ray.y < -0.035 {discard;}
    let y=max(ray.y,0.0);
    let day=sky.light.x;
    let cover=clamp(sky.cloud.z,0.0,1.0);
    let warm=sky.sun.w;
    let horizon=mix(vec3<f32>(0.82,0.93,1.0),vec3<f32>(1.3,0.57,0.26),warm);
    let glow=max(dot(ray,sky.sun.xyz),0.0);
    let clear=mix(horizon,vec3<f32>(0.09,0.29,0.66),sqrt(y))+
        vec3<f32>(1.0,0.78,0.5)*(pow(glow,18.0)*0.65+pow(glow,750.0)*9.0);
    let p=ray.xz*1.78/(y+0.125)+sky.cloud.xy;
    let n=fbm(p,sky.cloud.w);
    var a=coverage(n,cover)*smoothstep(0.005,0.09,y)*smoothstep(0.01,0.12,cover);
    let sun_xy=normalize(sky.sun.xz+vec2<f32>(0.0001,0.0001));
    let towards=fbm(p+sun_xy*0.19,sky.cloud.w);
    let shape=clamp(0.78+(n-towards)*2.7-0.38*a,0.15,1.0);
    let cloud_rgb=mix(vec3<f32>(0.35,0.44,0.57),vec3<f32>(1.42,1.38,1.25),shape)
        *mix(1.0,0.66,cover*cover);
    var color=mix(clear,cloud_rgb,a);
    // Higher, thinner cirrus move at a different speed; enabled only at high.
    if sky.cloud.w>1.5{
        let h=fbm(ray.xz*3.4/(y+0.16)+sky.cloud.xy*1.65+vec2<f32>(22.0,9.0),1.0);
        let b=smoothstep(0.61,0.89,h)*0.28*smoothstep(0.07,0.3,y)*cover;
        color=mix(color,vec3<f32>(1.1,1.13,1.2),b*(1.0-a));
        a=max(a,b);
    }
    let night=mix(vec3<f32>(0.055,0.090,0.19),vec3<f32>(0.012,0.025,0.071),sqrt(y));
    let night_cloud=mix(night,vec3<f32>(0.055,0.064,0.09),a*0.85);
    return vec4<f32>(mix(night_cloud,color,day)*sky.light.y,1.0);
}
