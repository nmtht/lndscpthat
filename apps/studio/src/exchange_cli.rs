use project::{
    Crs, Project,
    exchange::{ImportSpec, SourceUnits, import_site},
};
use std::path::Path;
fn crs(value: &str) -> Result<Crs, String> {
    if let Some(name) = value
        .strip_prefix("local:")
        .filter(|s| !s.trim().is_empty())
    {
        return Ok(Crs::Local { name: name.into() });
    }
    let Some((authority, code)) = value.split_once(':') else {
        return Err("CRS must be AUTHORITY:CODE or local:NAME".into());
    };
    if authority.trim().is_empty() || code.trim().is_empty() {
        return Err("invalid CRS".into());
    }
    Ok(Crs::Projected {
        authority: authority.into(),
        code: code.into(),
    })
}
pub fn run(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("--import-site") => {
            let [
                _,
                dxf,
                csv,
                dxf_units,
                survey_units,
                declared_crs,
                width,
                output,
            ] = args
            else {
                return Err("usage: --import-site PLAN.dxf SURVEY.csv m|mm m|mm EPSG:CODE|local:NAME PATH_WIDTH_M OUTPUT.json".into());
            };
            let names = |p: &str| {
                Path::new(p)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            };
            let model = import_site(
                &std::fs::read_to_string(dxf).map_err(|e| e.to_string())?,
                &std::fs::read_to_string(csv).map_err(|e| e.to_string())?,
                ImportSpec {
                    dxf_units: SourceUnits::parse(dxf_units)?,
                    survey_units: SourceUnits::parse(survey_units)?,
                    crs: crs(declared_crs)?,
                    path_width_m: width.parse().map_err(|_| "invalid path width")?,
                    dxf_name: names(dxf),
                    survey_name: names(csv),
                },
            )?;
            let json = model.to_json().map_err(|e| e.to_string())?;
            if let Some(parent) = Path::new(output)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
            {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(output, json).map_err(|e| e.to_string())?;
            println!(
                "Imported {} source entities to {}",
                model.entities().count(),
                output
            );
            if let Some(record) = model.site().and_then(|s| s.import.as_ref()) {
                for warning in &record.warnings {
                    eprintln!("Import warning: {warning}");
                }
            }
            Ok(())
        }
        Some("--export-site") => {
            let [_, path, directory] = args else {
                return Err("usage: --export-site PROJECT.json OUTPUT_DIRECTORY".into());
            };
            let model =
                Project::from_json(&std::fs::read_to_string(path).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            let q = documentation::export_bundle(&model, Path::new(directory))?;
            println!(
                "Exported: site {:.2} m2; paving {:.2} m2; {} trees, {} grass",
                q.site_m2, q.paving_m2, q.trees, q.grass
            );
            Ok(())
        }
        _ => Err("unknown exchange command".into()),
    }
}
