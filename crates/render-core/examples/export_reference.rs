//! Export exactly the same geometry used by the Bevy scene for independent UE5 import.
use render_core::{CAMERA_POSES, FIXTURE_REVISION, mesh::reference_surfaces};
use std::{fs, path::PathBuf};

fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn normalized(v: [f32; 3]) -> [f32; 3] {
    let l = v[0].hypot(v[1]).hypot(v[2]);
    v.map(|x| x / l)
}
fn camera_matrix(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [f32; 16] {
    let z = normalized(std::array::from_fn(|i| eye[i] - target[i]));
    let x = normalized(cross(up, z));
    let y = cross(z, x);
    [
        x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, eye[0], eye[1],
        eye[2], 1.0,
    ]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "benchmarks/output/reference".into()),
    );
    fs::create_dir_all(&output)?;
    let (mut binary, mut views, mut accessors, mut meshes, mut materials, mut nodes) = (
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        Vec::new(),
    );
    for (i, s) in reference_surfaces().into_iter().enumerate() {
        let m = s.mesh;
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        let start = binary.len();
        for p in &m.positions {
            for (j, v) in p.iter().enumerate() {
                min[j] = min[j].min(*v);
                max[j] = max[j].max(*v);
                binary.extend(v.to_le_bytes());
            }
        }
        views.push(format!(
            "{{\"buffer\":0,\"byteOffset\":{start},\"byteLength\":{},\"target\":34962}}",
            binary.len() - start
        ));
        accessors.push(format!("{{\"bufferView\":{},\"componentType\":5126,\"count\":{},\"type\":\"VEC3\",\"min\":{min:?},\"max\":{max:?}}}",i*3,m.positions.len()));
        let start = binary.len();
        for n in &m.normals {
            for v in n {
                binary.extend(v.to_le_bytes());
            }
        }
        views.push(format!(
            "{{\"buffer\":0,\"byteOffset\":{start},\"byteLength\":{},\"target\":34962}}",
            binary.len() - start
        ));
        accessors.push(format!(
            "{{\"bufferView\":{},\"componentType\":5126,\"count\":{},\"type\":\"VEC3\"}}",
            i * 3 + 1,
            m.normals.len()
        ));
        let start = binary.len();
        for j in &m.indices {
            binary.extend(j.to_le_bytes());
        }
        views.push(format!(
            "{{\"buffer\":0,\"byteOffset\":{start},\"byteLength\":{},\"target\":34963}}",
            binary.len() - start
        ));
        accessors.push(format!(
            "{{\"bufferView\":{},\"componentType\":5125,\"count\":{},\"type\":\"SCALAR\"}}",
            i * 3 + 2,
            m.indices.len()
        ));
        let name = s.material.name;
        let [r, g, b] = s.material.srgb.map(srgb_to_linear);
        materials.push(format!("{{\"name\":\"{name}\",\"doubleSided\":{},\"pbrMetallicRoughness\":{{\"baseColorFactor\":[{r},{g},{b},1.0],\"metallicFactor\":0.0,\"roughnessFactor\":{}}}}}",name=="grass",s.material.roughness));
        meshes.push(format!("{{\"name\":\"{name}\",\"primitives\":[{{\"attributes\":{{\"POSITION\":{},\"NORMAL\":{}}},\"indices\":{},\"material\":{i}}}]}}",i*3,i*3+1,i*3+2));
        nodes.push(format!("{{\"name\":\"{name}\",\"mesh\":{i}}}"));
    }
    let mut gltf_cameras = Vec::new();
    for (i, p) in CAMERA_POSES.iter().enumerate() {
        let transform = camera_matrix(p.eye, p.target, p.up);
        nodes.push(format!(
            "{{\"name\":\"camera-{}\",\"camera\":{i},\"matrix\":{transform:?}}}",
            i + 1
        ));
        if i == 2 {
            gltf_cameras.push(format!("{{\"type\":\"orthographic\",\"orthographic\":{{\"xmag\":{},\"ymag\":57.5,\"znear\":0.1,\"zfar\":500.0}}}}",57.5*16.0/9.0));
        } else {
            gltf_cameras.push(format!("{{\"type\":\"perspective\",\"perspective\":{{\"aspectRatio\":{},\"yfov\":{},\"znear\":0.1,\"zfar\":1000.0}}}}",16.0/9.0,50_f32.to_radians()));
        }
    }
    let ids = (0..nodes.len()).collect::<Vec<_>>();
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0","generator":"LNDSCPTHAT render lab fixture {FIXTURE_REVISION}"}},"scene":0,"scenes":[{{"nodes":{ids:?}}}],"nodes":[{}],"cameras":[{}],"meshes":[{}],"materials":[{}],"buffers":[{{"uri":"reference.bin","byteLength":{}}}],"bufferViews":[{}],"accessors":[{}]}}"#,
        nodes.join(","),
        gltf_cameras.join(","),
        meshes.join(","),
        materials.join(","),
        binary.len(),
        views.join(","),
        accessors.join(",")
    );
    fs::write(output.join("reference.gltf"), gltf)?;
    fs::write(output.join("reference.bin"), binary)?;
    let cameras=CAMERA_POSES.iter().enumerate().map(|(i,p)|format!("{{\"id\":{},\"eye_m\":{:?},\"target_m\":{:?},\"up\":{:?},\"projection\":\"{}\",\"vertical_fov_degrees\":50,\"orthographic_vertical_m\":115}}",i+1,p.eye,p.target,p.up,if i==2{"orthographic"}else{"perspective"})).collect::<Vec<_>>();
    fs::write(
        output.join("benchmark.json"),
        format!(
            r#"{{"fixture_revision":{FIXTURE_REVISION},"unit":"metre","y_up":true,"resolution":[1920,1080],"sun_direction_to_source":[-0.75,0.8,0.55],"ev100":13,"cameras":[{}]}}"#,
            cameras.join(",")
        ),
    )?;
    println!(
        "Exported deterministic glTF + benchmark camera manifest to {}",
        output.display()
    );
    Ok(())
}
