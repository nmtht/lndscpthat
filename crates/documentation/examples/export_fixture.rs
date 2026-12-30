use geometry::Similarity2;
use project::{Command, Project, exchange::fixture_project};
use std::path::PathBuf;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut model = fixture_project()?;
    let id = model.site().unwrap().paths[0].entity;
    let before = model.to_json()?;
    model.execute(Command::Transform {
        id,
        transform: Similarity2::translation(5., 0.),
    })?;
    let after = model.to_json()?;
    model.undo()?;
    assert_eq!(model.to_json()?, before);
    model.redo()?;
    assert_eq!(model.to_json()?, after);
    let reopened = Project::from_json(&after)?;
    let dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "benchmarks/output/integrated-documentation".into()),
    );
    let q = documentation::export_bundle(&reopened, &dir)?;
    std::fs::write(dir.join("project.json"), after)?;
    println!("{q:?}");
    Ok(())
}
