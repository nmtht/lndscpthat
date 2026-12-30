//! Site settings store references to stable project entities; TIN, surfaces and scatter are derived.
use crate::EntityId;
use geometry::{Point2, Shape};
use serde::{Deserialize, Serialize};
use terrain::{DrapedPath, PathDesign, TerrainSource, Tin, drape_path};
use vegetation::{PlantInstance, PlantKind, ScatterSettings, scatter};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathRef {
    pub entity: EntityId,
    pub width: f64,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteSettings {
    pub terrain: TerrainSource,
    pub boundary: EntityId,
    pub paths: Vec<PathRef>,
    pub trees: ScatterSettings,
    pub grass: ScatterSettings,
}
#[derive(Debug)]
pub struct SiteGeometry {
    pub tin: Tin,
    pub boundary: Vec<Point2>,
    pub paths: Vec<PathDesign>,
    pub draped_paths: Vec<DrapedPath>,
}
#[derive(Debug)]
pub struct SiteSnapshot {
    pub geometry: SiteGeometry,
    pub trees: Vec<PlantInstance>,
    pub grass: Vec<PlantInstance>,
}
impl SiteSettings {
    pub fn references(&self, id: EntityId) -> bool {
        self.boundary == id || self.paths.iter().any(|p| p.entity == id)
    }
    pub fn geometry<'a>(
        &self,
        lookup: impl Fn(EntityId) -> Option<&'a Shape>,
    ) -> Result<SiteGeometry, String> {
        let tin = self.terrain.build().map_err(|e| e.to_string())?;
        let Some(Shape::Polygon { vertices }) = lookup(self.boundary) else {
            return Err("site boundary must refer to a polygon".into());
        };
        if vertices.iter().any(|&p| tin.sample(p).is_none()) {
            return Err("boundary lies outside terrain extent".into());
        }
        self.trees.validate().map_err(|e| e.to_string())?;
        self.grass.validate().map_err(|e| e.to_string())?;
        if self.trees.kind != PlantKind::Tree || self.grass.kind != PlantKind::Grass {
            return Err("site planting kinds mismatch".into());
        }
        let mut paths = Vec::new();
        let mut draped_paths = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for p in &self.paths {
            if !seen.insert(p.entity) {
                return Err("duplicate path reference".into());
            }
            let Some(Shape::Polyline { vertices }) = lookup(p.entity) else {
                return Err("path must refer to a polyline".into());
            };
            let path = PathDesign {
                axis: vertices.clone(),
                width: p.width,
            };
            draped_paths.push(drape_path(&tin, &path, 0.75).map_err(|e| e.to_string())?);
            paths.push(path);
        }
        Ok(SiteGeometry {
            tin,
            boundary: vertices.clone(),
            paths,
            draped_paths,
        })
    }
    pub fn snapshot<'a>(
        &self,
        lookup: impl Fn(EntityId) -> Option<&'a Shape>,
        anchor: Point2,
    ) -> Result<SiteSnapshot, String> {
        let geometry = self.geometry(lookup)?;
        let trees = scatter(
            &geometry.tin,
            &geometry.boundary,
            anchor,
            &geometry.paths,
            &self.trees,
        )
        .map_err(|e| e.to_string())?;
        let grass = scatter(
            &geometry.tin,
            &geometry.boundary,
            anchor,
            &geometry.paths,
            &self.grass,
        )
        .map_err(|e| e.to_string())?;
        Ok(SiteSnapshot {
            geometry,
            trees,
            grass,
        })
    }
}

/// Reproducible 100 m square Stage 3 design fixture. Source records, not rendered assets.
pub fn reference_project() -> Result<crate::Project, crate::ProjectError> {
    use crate::{Command, Crs, Project};
    use terrain::Sample;
    let point = Point2::new;
    let mut p = Project::new(
        Crs::Local {
            name: "Reference site, metres".into(),
        },
        point(0.0, 0.0),
    )?;
    let boundary = p
        .execute(Command::Add(Shape::Polygon {
            vertices: vec![
                point(-50.0, -50.0),
                point(50.0, -50.0),
                point(50.0, 50.0),
                point(-50.0, 50.0),
            ],
        }))?
        .id;
    let path = p
        .execute(Command::Add(Shape::Polyline {
            vertices: vec![
                point(-42.0, -36.0),
                point(-21.0, -8.0),
                point(1.0, 1.0),
                point(18.0, 23.0),
                point(40.0, 38.0),
            ],
        }))?
        .id;
    let mut samples = Vec::new();
    for j in 0..=20 {
        for i in 0..=20 {
            let x = f64::from(i) * 5.0 - 50.0;
            let y = f64::from(j) * 5.0 - 50.0;
            let h = 1.8 * (x * 0.055).sin() * (y * 0.046).cos()
                + 0.026 * y
                + 2.8 * (-((x + 15.0).powi(2) + (y - 12.0).powi(2)) / 450.0).exp();
            samples.push(Sample {
                at: point(x, y),
                elevation: h,
            });
        }
    }
    let terrain = TerrainSource {
        samples,
        breaklines: vec![(10 * 21..11 * 21).collect()],
    };
    let trees = ScatterSettings {
        seed: 42,
        kind: PlantKind::Tree,
        spacing: 4.7,
        density: 0.72,
        max_slope: 45.0,
        patches: vec![],
    };
    let grass = ScatterSettings {
        seed: 123,
        kind: PlantKind::Grass,
        spacing: 0.78,
        density: 0.55,
        max_slope: 65.0,
        patches: vec![],
    };
    p.execute(Command::SetSite(Some(Box::new(SiteSettings {
        terrain,
        boundary,
        paths: vec![PathRef {
            entity: path,
            width: 3.2,
        }],
        trees,
        grass,
    }))))?;
    Ok(p)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Project};
    #[test]
    fn edit_site_undo_and_save_migrate() {
        let mut p = reference_project().unwrap();
        let before = p.site_snapshot().unwrap().unwrap();
        let mut settings = p.site().unwrap().clone();
        settings.terrain = settings.terrain.with_height(220, 7.5).unwrap();
        settings.trees.density = 0.25;
        p.execute(Command::SetSite(Some(Box::new(settings))))
            .unwrap();
        let after = p.site_snapshot().unwrap().unwrap();
        assert!(after.trees.len() < before.trees.len());
        assert_eq!(after.geometry.tin.samples[220].elevation, 7.5);
        p.undo().unwrap();
        assert_eq!(p.site_snapshot().unwrap().unwrap().trees, before.trees);
        p.redo().unwrap();
        let reopened = Project::from_json(&p.to_json().unwrap()).unwrap();
        assert_eq!(reopened.site(), p.site());
        assert!(
            p.execute(Command::Delete(p.site().unwrap().boundary))
                .is_err()
        );
        let mut old: serde_json::Value = serde_json::from_str(&p.to_json().unwrap()).unwrap();
        old["schema_version"] = 1.into();
        old.as_object_mut().unwrap().remove("site");
        let migrated = Project::from_json(&old.to_string()).unwrap();
        assert!(migrated.site().is_none());
        assert_eq!(migrated.entities().count(), 2);
    }
}
