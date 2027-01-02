use asset_format::{
    MAX_MANIFEST_BYTES, MAX_PACKAGE_BYTES, MAX_RESOURCE_BYTES, MAX_RESOURCES, PackageManifestV1,
    build_package, inspect_glb, resource_name_valid, validate_package,
};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::Path,
};
fn read(p: &Path, max: usize) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let meta = std::fs::symlink_metadata(p)?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > max as u64 {
        return Err("Недопустимый файл".into());
    }
    let mut b = vec![];
    std::fs::File::open(p)?
        .take(max as u64 + 1)
        .read_to_end(&mut b)?;
    if b.len() > max {
        return Err("Размер превышает лимит".into());
    }
    Ok(b)
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice(){[op,p] if op=="validate"=>{let a=validate_package(&read(Path::new(p),MAX_PACKAGE_BYTES)?)?;println!("{}\n{}",a.identity().package_sha256,serde_json::to_string_pretty(a.manifest())?);},[op,p] if op=="inspect-glb"=>{let b=inspect_glb(&read(Path::new(p),MAX_RESOURCE_BYTES)?)?;println!("Габариты (ширина, глубина, высота м): {:?}\nPivot: {:?}",b.dimensions_m(),b.base_pivot_m());},[op,manifest,root,out] if op=="pack"=>{let m:PackageManifestV1=serde_json::from_slice(&read(Path::new(manifest),MAX_MANIFEST_BYTES)?)?;let root=std::fs::canonicalize(root)?;let mut resources=BTreeMap::new();let mut total=0usize;if m.resources.len()>MAX_RESOURCES{return Err("Слишком много ресурсов".into())}for r in &m.resources{if !resource_name_valid(&r.name){return Err("Недопустимое имя ресурса".into())}let rel=Path::new(&r.name);if rel.is_absolute()||rel.components().any(|c|!matches!(c,std::path::Component::Normal(_))){return Err("Недопустимое имя ресурса".into())}let mut p=root.clone();for c in rel.components(){p.push(c);if std::fs::symlink_metadata(&p)?.file_type().is_symlink(){return Err("Символические ссылки не поддерживаются".into())}}if !std::fs::canonicalize(&p)?.starts_with(&root){return Err("Ресурс вне папки".into())}let b=read(&p,MAX_RESOURCE_BYTES.min(MAX_PACKAGE_BYTES-total))?;total+=b.len();if resources.insert(r.name.clone(),b).is_some(){return Err("Повтор ресурса".into())}}let a=build_package(m,resources)?;let mut f=std::fs::OpenOptions::new().create_new(true).write(true).open(out)?;f.write_all(a.bytes())?;f.sync_all()?;println!("{}",a.identity().package_sha256);},_=>return Err("Usage: lta validate FILE | lta inspect-glb FILE | lta pack MANIFEST RESOURCE_ROOT OUTPUT".into())}
    Ok(())
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1)
    }
}
