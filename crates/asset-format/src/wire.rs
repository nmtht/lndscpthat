use super::*;
use sha2::{Digest, Sha256};
/// LTA1: magic/header, u32 LE canonical JSON length, JSON, then unique raw blobs
/// in lexicographic SHA-256 order. Sizes/hash are declared in the manifest. No
/// path extraction, compression, external URI, trailing bytes or native endian.
pub fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn canonical(m: &PackageManifestV1) -> Result<Vec<u8>> {
    let b = serde_json::to_vec(m).map_err(|e| err(e.to_string()))?;
    if b.len() > MAX_MANIFEST_BYTES {
        return Err(err("Манифест превышает лимит"));
    }
    Ok(b)
}
pub fn build_package(
    mut manifest: PackageManifestV1,
    resources: BTreeMap<String, Vec<u8>>,
) -> Result<ValidatedPackage> {
    if resources.len() != manifest.resources.len() || resources.len() > MAX_RESOURCES {
        return Err(err("Набор файлов не соответствует декларации"));
    }
    manifest.resources.sort_by(|a, b| a.name.cmp(&b.name));
    let mut unique = BTreeMap::new();
    for r in &mut manifest.resources {
        let b = resources
            .get(&r.name)
            .ok_or_else(|| err(format!("Нет файла {}", r.name)))?;
        if b.is_empty() || b.len() > MAX_RESOURCE_BYTES {
            return Err(err("Размер файла превышает лимит"));
        }
        r.sha256 = sha256(b);
        r.bytes = b.len() as u64;
        unique.insert(r.sha256.clone(), b.as_slice());
    }
    manifest.validate_metadata()?;
    let json = canonical(&manifest)?;
    let total = unique.values().try_fold(json.len() + 8, |a, b| {
        a.checked_add(b.len())
            .filter(|n| *n <= MAX_PACKAGE_BYTES)
            .ok_or_else(|| err("Пакет превышает лимит"))
    })?;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"LTA1");
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    for b in unique.values() {
        out.extend_from_slice(b)
    }
    validate_package(&out)
}
pub fn validate_package(bytes: &[u8]) -> Result<ValidatedPackage> {
    if bytes.len() > MAX_PACKAGE_BYTES || bytes.get(..4) != Some(b"LTA1") {
        return Err(err("Неизвестный формат или превышен размер LTA"));
    }
    let n = u32::from_le_bytes(
        bytes
            .get(4..8)
            .ok_or_else(|| err("Обрезанный заголовок"))?
            .try_into()
            .map_err(|_| err("Заголовок"))?,
    ) as usize;
    if n == 0 || n > MAX_MANIFEST_BYTES {
        return Err(err("Неверная длина манифеста"));
    }
    let j = bytes
        .get(8..8 + n)
        .ok_or_else(|| err("Обрезанный манифест"))?;
    let m: PackageManifestV1 =
        serde_json::from_slice(j).map_err(|e| err(format!("Манифест: {e}")))?;
    m.validate_metadata()?;
    if canonical(&m)? != j {
        return Err(err("Неканоническое представление манифеста"));
    }
    let mut sizes = BTreeMap::new();
    for r in &m.resources {
        if sizes
            .insert(r.sha256.as_str(), r.bytes)
            .is_some_and(|old| old != r.bytes)
        {
            return Err(err("Один хэш с разными размерами"));
        }
    }
    let mut offset = 8 + n;
    let mut by_hash = BTreeMap::new();
    for (hash, size) in sizes {
        let end = offset
            .checked_add(size as usize)
            .ok_or_else(|| err("Переполнение длины"))?;
        let b = bytes
            .get(offset..end)
            .ok_or_else(|| err("Обрезанные данные ресурса"))?;
        if sha256(b) != hash {
            return Err(err("SHA256 ресурса не совпадает"));
        }
        by_hash.insert(hash, b);
        offset = end;
    }
    if offset != bytes.len() {
        return Err(err("Лишние байты пакета"));
    }
    let resources: BTreeMap<&str, &[u8]> = m
        .resources
        .iter()
        .map(|r| (r.name.as_str(), by_hash[r.sha256.as_str()]))
        .collect();
    let mut textures = TextureCache::default();
    let mut models = vec![];
    let mut total_tri = 0usize;
    let mut total_vert = 0usize;
    if let Some(model) = &m.model {
        for (i, lod) in model.lods.iter().enumerate() {
            let decoded = decode_glb(
                resources[lod.resource.as_str()],
                model.pivot_m,
                lod.min_screen_fraction,
                &model.material_overrides,
                &resources,
                &mut textures,
            )?;
            let tri: usize = decoded.primitives.iter().map(|p| p.indices.len() / 3).sum();
            let vert: usize = decoded.primitives.iter().map(|p| p.positions.len()).sum();
            if i == 0 && (tri > 250_000 || vert > 500_000) {
                return Err(err("LOD0 превышает геометрический бюджет"));
            }
            total_tri += tri;
            total_vert += vert;
            if total_tri > 400_000 || total_vert > 800_000 {
                return Err(err("Превышен суммарный бюджет LOD"));
            }
            let measured = decoded.aabb.dimensions_m();
            let b = decoded.aabb;
            for k in 0..3 {
                let d = model.dimensions_m[k];
                let tol = if i == 0 {
                    (d * 0.001).max(0.001)
                } else {
                    (d * 0.05).max(0.02)
                };
                if (measured[k] - d).abs() > tol {
                    return Err(err(format!(
                        "LOD {i}: заявленные габариты не совпадают с измеренными"
                    )));
                }
            }
            let tol = if i == 0 {
                0.002
            } else {
                0.02_f64.max(model.dimensions_m.into_iter().fold(0., f64::max) * 0.05)
            };
            if (f64::from(b.min[0]) + f64::from(b.max[0])).abs() > tol * 2.
                || (f64::from(b.min[2]) + f64::from(b.max[2])).abs() > tol * 2.
                || f64::from(b.min[1]).abs() > tol
            {
                return Err(err(
                    "Pivot должен быть в центре основания измеренного объёма",
                ));
            }
            if let Some(prev) = models.last() {
                let prev: &DecodedModel = prev;
                let a: usize = prev.primitives.iter().map(|p| p.indices.len() / 3).sum();
                if tri >= a {
                    return Err(err("Следующий LOD должен иметь меньше треугольников"));
                }
            }
            models.push(decoded);
        }
    }
    let material = m
        .material
        .as_ref()
        .map(|s| textures.decode_spec(s, &resources))
        .transpose()?;
    let photometry = m
        .photometry
        .as_ref()
        .map(|p| parse_ies(resources[p.resource.as_str()]))
        .transpose()?;
    let identity = AssetVersionIdentity {
        asset_id: m.asset_id.clone(),
        variant_id: m.variant_id.clone(),
        version: m.version,
        package_sha256: sha256(bytes),
    };
    Ok(ValidatedPackage {
        manifest: m,
        identity,
        bytes: Arc::from(bytes),
        models,
        material,
        photometry,
    })
}
