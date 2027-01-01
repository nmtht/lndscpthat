//! Developer-only read-only QA adapter. Input is independent oracle fixture
//! JSON, not a native project. No hidden model data or production code path.
//! Usage: cargo run -p geometry --example p2_geometry_qa -- reference.json
use geometry::{Point2, v2::*};
use serde_json::{Value, json};
use std::io::{self, Write};

fn point(v: &Value) -> Result<Point2, String> {
    if let Some(a) = v.as_array()
        && a.len() == 2
    {
        return Ok(Point2::new(
            a[0].as_f64().ok_or("point x")?,
            a[1].as_f64().ok_or("point y")?,
        ));
    }
    serde_json::from_value(v.clone()).map_err(|e| e.to_string())
}
fn points(v: &Value) -> Result<Vec<Point2>, String> {
    v.as_array()
        .ok_or("expected point list")?
        .iter()
        .map(point)
        .collect()
}
fn region(v: &Value) -> Result<Region2, String> {
    let outer = points(&v["outer"])?;
    let holes = v["holes"]
        .as_array()
        .into_iter()
        .flatten()
        .map(points)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Region2 { outer, holes })
}
fn explicit_curve(v: &Value, closed: bool) -> Result<CurvePath, String> {
    let start = point(&v["start"])?;
    let segments = v["segments"]
        .as_array()
        .ok_or("curve segments")?
        .iter()
        .map(|row| {
            let obj = row.as_object().ok_or("curve segment object")?;
            let (kind, p) = obj.iter().next().ok_or("curve segment variant")?;
            let end = point(&p["end"])?;
            match kind.as_str() {
                "Line" => Ok(CurveSegment::Line { end }),
                "Arc" => Ok(CurveSegment::Arc {
                    end,
                    center: point(&p["center"])?,
                    sweep_rad: p["sweep_rad"].as_f64().ok_or("arc sweep")?,
                }),
                "Cubic" => Ok(CurveSegment::Cubic {
                    end,
                    c1: point(&p["c1"])?,
                    c2: point(&p["c2"])?,
                }),
                _ => Err("unknown curve segment".to_string()),
            }
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(CurvePath {
        start,
        segments,
        closed,
    })
}
fn case(v: &Value) -> Result<Value, String> {
    let policy = GeometryPolicy::default();
    let name = v["name"].as_str().ok_or("case name")?;
    let site = if !v["site"].is_null() {
        let r = region(&v["site"])?;
        r.validate().map_err(|e| e.to_string())?;
        Some(MultiRegion2 { regions: vec![r] })
    } else {
        None
    };
    let mut results = Vec::new();
    let mut regions = Vec::new();
    for x in v["paths"].as_array().ok_or("case paths")? {
        let closed = x["closed"].as_bool().unwrap_or(false);
        let c = if !v["curve"].is_null() {
            explicit_curve(&v["curve"], closed)?
        } else {
            // Oracle author inputs are explicitly closed, unlike legacy
            // conversion. Do not repair a fixture tagged closed with missing
            // closing endpoint: that invalid input must be rejected.
            let p = points(&x["points"])?;
            let start = *p.first().ok_or("path start")?;
            CurvePath {
                start,
                segments: p[1..]
                    .iter()
                    .map(|&end| CurveSegment::Line { end })
                    .collect(),
                closed,
            }
        };
        let width = WidthProfile {
            knots: x["width_knots"]
                .as_array()
                .ok_or("width knots")?
                .iter()
                .map(|p| {
                    Ok(WidthKnot {
                        station: p[0].as_f64().ok_or("station")?,
                        width_m: p[1].as_f64().ok_or("width")?,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?,
        };
        let f = flatten(&c, &policy).map_err(|e| e.to_string())?;
        let footprint = path_footprint(&c, &width, &policy).map_err(|e| e.to_string())?;
        let clipped = if let Some(site) = &site {
            intersection(&footprint.regions, site).map_err(|e| e.to_string())?
        } else {
            footprint.regions.clone()
        };
        regions.push(clipped);
        results.push(json!({"object_id":x["object_id"],"flattened":f,"footprint":footprint}));
    }
    let united = union(&regions).map_err(|e| e.to_string())?;
    let triangles = triangulate(&united).map_err(|e| e.to_string())?;
    Ok(
        json!({"case":name,"paths":results,"pure_union":{"area_m2":united.area_m2(),"regions":united,"triangles":triangles}}),
    )
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::args_os()
        .nth(1)
        .ok_or("specify independent reference JSON")?;
    let d: Value = serde_json::from_slice(&std::fs::read(file)?)?;
    let mut out = Vec::new();
    for input in d["cases"].as_array().ok_or("reference cases")? {
        let result = case(input).unwrap_or_else(|e| json!({"case":input["name"],"error":e}));
        out.push(result);
    }
    for input in d["invalid_cases"].as_array().ok_or("invalid cases")? {
        let result = case(&input["input"]);
        out.push(match result {
            Ok(_) => json!({"case":input["name"],"rejected":false}),
            Err(e) => json!({"case":input["name"],"rejected":true,"error":e}),
        });
    }
    serde_json::to_writer(io::stdout().lock(), &json!({"cases":out}))?;
    io::stdout().write_all(b"\n")?;
    Ok(())
}
