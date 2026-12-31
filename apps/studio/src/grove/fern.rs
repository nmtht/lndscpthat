//! Four compact CC0 scanned fern clumps from Poly Haven fern_02.
//! Local mesh data are packed as little-endian lengths, POSITION/NORMAL/UV
//! float arrays and u32 triangle indices. See assets/grove/LICENSE.md.
use super::*;
use bevy::{asset::RenderAssetUsages, mesh::Indices, render::render_resource::PrimitiveTopology};
fn read_u32(bytes: &mut &[u8]) -> u32 {
    let (a, b) = bytes.split_at(4);
    *bytes = b;
    u32::from_le_bytes(a.try_into().expect("embedded fern integer"))
}
fn vectors<const N: usize>(bytes: &mut &[u8], count: usize) -> Vec<[f32; N]> {
    (0..count)
        .map(|_| std::array::from_fn(|_| f32::from_bits(read_u32(bytes))))
        .collect()
}
pub(super) fn meshes() -> Vec<Mesh> {
    let packed = include_bytes!("../../../../assets/grove/fern.meshbin");
    assert_eq!(&packed[..4], b"FERN");
    let mut bytes = &packed[4..];
    let count = read_u32(&mut bytes);
    let mut result = Vec::with_capacity(count as usize);
    for _ in 0..count {
        let n = read_u32(&mut bytes) as usize;
        let ni = read_u32(&mut bytes) as usize;
        let pos = vectors::<3>(&mut bytes, n);
        let normals = vectors::<3>(&mut bytes, n);
        let uv = vectors::<2>(&mut bytes, n);
        let idx = (0..ni).map(|_| read_u32(&mut bytes)).collect::<Vec<_>>();
        assert!(idx.iter().all(|i| (*i as usize) < n));
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx));
        mesh.generate_tangents().expect("original fern UV layout");
        result.push(mesh);
    }
    assert!(bytes.is_empty());
    result
}
#[cfg(test)]
mod tests {
    #[test]
    fn four_scan_variants() {
        let m = super::meshes();
        assert_eq!(m.len(), 4);
        assert!(m.iter().all(|m| m.count_vertices() > 300));
        assert!(
            m.iter()
                .map(|m| m.indices().unwrap().len() / 3)
                .sum::<usize>()
                > 4000
        );
    }
}
