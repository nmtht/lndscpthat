use super::*;
use serde_json::json;
fn make_glb(mut j: serde_json::Value, mut bin: Vec<u8>) -> Vec<u8> {
    j["buffers"] = json!([{"byteLength":bin.len()}]);
    let mut json = serde_json::to_vec(&j).unwrap();
    while !json.len().is_multiple_of(4) {
        json.push(b' ')
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0)
    }
    let mut b = b"glTF".to_vec();
    b.extend(2u32.to_le_bytes());
    b.extend(((28 + json.len() + bin.len()) as u32).to_le_bytes());
    b.extend((json.len() as u32).to_le_bytes());
    b.extend(0x4e4f534au32.to_le_bytes());
    b.extend(json);
    b.extend((bin.len() as u32).to_le_bytes());
    b.extend(0x004e4942u32.to_le_bytes());
    b.extend(bin);
    b
}
fn fixture() -> (serde_json::Value, Vec<u8>) {
    let mut b = vec![];
    for x in [
        -1f32, 0., -0.5, 1., 0., -0.5, 0., 1., 0.5, 0., 0., 1., 0., 0., 1., 0., 0., 1.,
    ] {
        b.extend(x.to_le_bytes())
    }
    for i in [0u16, 1, 2] {
        b.extend(i.to_le_bytes())
    }
    let j = json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1},"indices":2,"material":0}]}],"materials":[{"pbrMetallicRoughness":{"baseColorFactor":[0.2,0.4,0.6,1.0],"metallicFactor":0.1,"roughnessFactor":0.8}}],"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":36},{"buffer":0,"byteOffset":72,"byteLength":6}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[-1,0,-0.5],"max":[1,1,0.5]},{"bufferView":1,"componentType":5126,"count":3,"type":"VEC3"},{"bufferView":2,"componentType":5123,"count":3,"type":"SCALAR"}]});
    (j, b)
}
fn model_manifest() -> PackageManifestV1 {
    PackageManifestV1 {
        asset_id: "test-bench".into(),
        name: "Скамейка".into(),
        model: Some(ModelSpec {
            dimensions_m: [2., 1., 1.],
            pivot_m: [0.; 3],
            lods: vec![LodSpec {
                resource: "models/lod0.glb".into(),
                min_screen_fraction: 0.,
            }],
            material_overrides: BTreeMap::new(),
        }),
        resources: vec![ResourceRef {
            name: "models/lod0.glb".into(),
            role: ResourceRole::Model,
            sha256: String::new(),
            bytes: 0,
        }],
        ..Default::default()
    }
}
fn package(m: PackageManifestV1, glb: Vec<u8>) -> Result<ValidatedPackage> {
    build_package(m, BTreeMap::from([("models/lod0.glb".into(), glb)]))
}
#[test]
fn real_model_frame_roundtrip() {
    let (j, b) = fixture();
    let raw = make_glb(j, b);
    let p = package(model_manifest(), raw.clone()).unwrap();
    assert_eq!(p.models()[0].aabb.dimensions_m(), [2., 1., 1.]);
    assert_eq!(p.models()[0].primitives[0].indices, [0, 1, 2]);
    assert_eq!(p.models()[0].materials[0].base_color, [0.2, 0.4, 0.6, 1.]);
    assert_eq!(p.resource_bytes("models/lod0.glb"), Some(raw.as_slice()));
    assert_eq!(
        validate_package(p.bytes()).unwrap().identity(),
        p.identity()
    );
    assert_eq!(package(model_manifest(), raw).unwrap().bytes(), p.bytes());
    let mut corrupt = p.bytes().to_vec();
    *corrupt.last_mut().unwrap() ^= 1;
    assert!(validate_package(&corrupt).is_err());
    for n in [0, 4, 7, p.bytes().len() - 1] {
        assert!(validate_package(&p.bytes()[..n]).is_err());
    }
    let mut trailing = p.bytes().to_vec();
    trailing.push(0);
    assert!(validate_package(&trailing).is_err());
}
#[test]
fn real_ies_and_material() {
    let ies=b"IESNA:LM-63-2002\n[TEST] OWN FIXTURE\nTILT=NONE\n1 -1 2 3 2 1 2 .1 .2 .3\n1 1 5\n0 90 180\n0 90\n10 20 30\n20 40 60\n";
    let p = parse_ies(ies).unwrap();
    assert_eq!(p.sample_candela(45., 45.), Some(45.));
    assert_eq!(p.sample_candela(315., 45.), Some(45.));
    assert!(p.sample_candela(0., 181.).is_none());
    assert!(parse_ies(&ies[..ies.len() - 5]).is_err());
    assert!(
        parse_ies(
            &String::from_utf8_lossy(ies)
                .replace("TILT=NONE", "TILT=evil.ies")
                .into_bytes()
        )
        .is_err()
    );
    let mut png = vec![];
    use image::ImageEncoder;
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            &[12, 34, 56, 255, 65, 43, 21, 255],
            2,
            1,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    let m = PackageManifestV1 {
        kind: AssetKind::Material,
        asset_id: "test-paving".into(),
        name: "Покрытие".into(),
        material: Some(MaterialSpec {
            base_color_texture: Some("textures/a.png".into()),
            metallic_roughness_texture: Some("textures/b.png".into()),
            ..Default::default()
        }),
        resources: vec![
            ResourceRef {
                name: "textures/b.png".into(),
                role: ResourceRole::Texture,
                sha256: String::new(),
                bytes: 0,
            },
            ResourceRef {
                name: "textures/a.png".into(),
                role: ResourceRole::Texture,
                sha256: String::new(),
                bytes: 0,
            },
        ],
        ..Default::default()
    };
    let p = build_package(
        m,
        BTreeMap::from([
            ("textures/a.png".into(), png.clone()),
            ("textures/b.png".into(), png.clone()),
        ]),
    )
    .unwrap();
    let mat = p.material().unwrap();
    let a = mat.base_color_texture.as_ref().unwrap();
    let b = mat.metallic_roughness_texture.as_ref().unwrap();
    assert!(a.srgb && !b.srgb);
    assert!(Arc::ptr_eq(&a.rgba8, &b.rgba8));
    assert_eq!(&*a.rgba8, &[12, 34, 56, 255, 65, 43, 21, 255]);
    let n = u32::from_le_bytes(p.bytes()[4..8].try_into().unwrap()) as usize;
    assert_eq!(p.bytes().len(), 8 + n + png.len());
}
#[test]
fn reject_unsafe_manifest_and_geometry() {
    let (j, b) = fixture();
    for name in [
        "../evil.glb",
        "models/CON.glb",
        "models/con.glb",
        "/model.glb",
        "models/a\\b.glb",
        "models/a..b.glb",
        "models/Model.glb",
    ] {
        assert!(!resource_name_valid(name));
    }
    let mut m = model_manifest();
    m.model.as_mut().unwrap().dimensions_m[0] = 3.;
    assert!(package(m, make_glb(j.clone(), b.clone())).is_err());
    let mut a = j.clone();
    a["nodes"][0]["children"] = json!([0]);
    assert!(package(model_manifest(), make_glb(a, b.clone())).is_err());
    let mut a = j.clone();
    a["images"] = json!([{"uri":"file:///secret.png"}]);
    assert!(package(model_manifest(), make_glb(a, b.clone())).is_err());
    let mut a = j.clone();
    a["accessors"][0]["count"] = json!(500001);
    assert!(package(model_manifest(), make_glb(a, b.clone())).is_err());
    let mut c = b.clone();
    c[72..74].copy_from_slice(&99u16.to_le_bytes());
    assert!(package(model_manifest(), make_glb(j.clone(), c)).is_err());
    let mut c = b;
    c[0..4].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(package(model_manifest(), make_glb(j, c)).is_err());
}
#[test]
fn mirror_transform_winding() {
    let (mut j, b) = fixture();
    j["nodes"][0]["scale"] = json!([-1, 2, 1]);
    let mut m = model_manifest();
    m.model.as_mut().unwrap().dimensions_m = [2., 1., 2.];
    let p = package(m, make_glb(j, b)).unwrap();
    assert_eq!(p.models()[0].primitives[0].indices, [0, 2, 1]);
    assert_eq!(p.models()[0].primitives[0].positions[0], [1., 0., -0.5]);
    assert_eq!(p.models()[0].primitives[0].normals[0], [0., 0., 1.]);
}

#[test]
fn exact_jpeg_decode_and_header_rejection() {
    let bytes = include_bytes!("fixtures/flat-rgb.jpg");
    let mut cache = TextureCache::default();
    let tex = cache.decode(bytes, "image/jpeg", true).unwrap();
    assert_eq!((tex.width, tex.height), (8, 8));
    // Own constant-color test JPEG: independent Pillow decode (33,64,128)
    // may differ by one due to platform IDCT rounding. Alpha is exact.
    assert!(
        tex.rgba8
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0].abs_diff(33) <= 1
                && p[1].abs_diff(64) <= 1
                && p[2].abs_diff(128) <= 1
                && p[3] == 255)
    );
    assert!(
        cache
            .decode(&bytes[..bytes.len() - 2], "image/jpeg", false)
            .is_err()
    );
    let mut huge = bytes.to_vec();
    let sof = huge.windows(2).position(|p| p == [0xff, 0xc0]).unwrap();
    huge[sof + 7..sof + 9].copy_from_slice(&8192u16.to_be_bytes());
    assert!(cache.decode(&huge, "image/jpeg", true).is_err());
    assert!(cache.decode(bytes, "image/png", true).is_err());
}
