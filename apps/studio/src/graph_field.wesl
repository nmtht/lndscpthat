import bevy_pbr::render::forward_io::VertexOutput;
struct FieldParams {
    settings: vec4<f32>,
    segments: array<vec4<f32>,32>,
    widths: array<vec4<f32>,32>,
    boundary: array<vec4<f32>,32>,
}
@group(3) @binding(0) var<uniform> field: FieldParams;
fn segment_distance(p:vec2<f32>,a:vec2<f32>,b:vec2<f32>)->f32{
    let ab=b-a;
    return distance(p,a+ab*clamp(dot(p-a,ab)/max(dot(ab,ab),0.00001),0.0,1.0));
}
@fragment
fn fragment(vtx: VertexOutput) -> @location(0) vec4<f32> {
    let p=vtx.world_position.xz;
    var inside=false;
    for(var i=0u;i<u32(field.settings.z);i+=1u){
        let e=field.boundary[i];
        if ((e.y>p.y)!=(e.w>p.y)) {
            let at=e.x+(p.y-e.y)*(e.z-e.x)/(e.w-e.y);
            if p.x<at {inside=!inside;}
        }
    }
    if !inside {discard;}
    var influence=100000.0;
    for(var i=0u;i<u32(field.settings.y);i+=1u){
        let e=field.segments[i];
        influence=min(influence,segment_distance(p,e.xy,e.zw)-field.widths[i].x);
    }
    let mask=smoothstep(0.0,1.7,influence);
    let density=clamp(field.settings.x*0.65+field.settings.w*0.35,0.0,1.0)*mask;
    let field_color=mix(vec3<f32>(0.13,0.22,0.17),vec3<f32>(0.09,0.80,0.36),density);
    let path_color=vec3<f32>(0.72,0.52,0.22);
    let c=mix(path_color,field_color,mask);
    return vec4<f32>(c,1.0);
}
