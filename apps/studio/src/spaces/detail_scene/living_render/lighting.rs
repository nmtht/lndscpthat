//! Optical preview and direct-only sampled report remain deliberately
//! distinct. Native spots are explicitly approximate; measured IES samples
//! and the independent f64 study are never inferred from rendered pixels.
use super::{AssetRuntime, DetailProjection, LAYER, LivingView, Runtime, mesh};
use bevy::{camera::visibility::RenderLayers, prelude::*};
use project::Project;
use vegetation::PhotometricFrame;
fn local_dir(x: [f64; 3]) -> Vec3 {
    Vec3::new(x[0] as f32, x[2] as f32, -x[1] as f32)
}
fn origin(frame: &PhotometricFrame, p: &DetailProjection) -> Vec3 {
    Vec3::new(
        (frame.origin_xyz[0] - p.anchor.x) as f32,
        (frame.origin_xyz[2] - p.terrain.datum) as f32,
        -(frame.origin_xyz[1] - p.anchor.y) as f32,
    )
}
fn approximate_cone(profile: &asset_format::PhotometryProfile) -> Option<(f32, f32)> {
    let samples = (0..360)
        .step_by(15)
        .flat_map(|h| {
            (0..=88)
                .step_by(2)
                .filter_map(move |v| profile.sample_candela(h as f64, v as f64).map(|c| (v, c)))
        })
        .collect::<Vec<_>>();
    let peak = samples.iter().map(|(_, c)| *c).fold(0., f64::max);
    if !peak.is_finite() || peak <= 0. {
        return None;
    }
    let outer = samples
        .iter()
        .filter(|(_, c)| *c >= peak * 0.08)
        .map(|(v, _)| *v as f64)
        .fold(0., f64::max);
    let outer = outer.to_radians().clamp(0.10, 1.48);
    // Visual cone only, not actual flux or arbitrary relative-Ies scaling.
    let intensity = (peak * std::f64::consts::TAU * (1. - outer.cos())).clamp(0., 2_000_000.);
    Some((intensity as f32, outer as f32))
}
/// Actual Type C angular distribution lobe, normalized for presentation.
fn lobe(
    profile: &asset_format::PhotometryProfile,
    frame: &PhotometricFrame,
    root: Vec3,
) -> Option<Mesh> {
    let peak = profile.candela.iter().copied().fold(0., f64::max) * profile.multiplier;
    if peak <= 0. {
        return None;
    }
    let a = local_dir(frame.c0);
    let b = local_dir(frame.c90);
    let down = local_dir(frame.down);
    let at = |h: f64, v: f64| -> Option<Vec3> {
        let radius = (profile.sample_candela(h, v)? / peak) as f32 * 0.75;
        let h = h.to_radians() as f32;
        let v = v.to_radians() as f32;
        Some(root + (a * h.cos() * v.sin() + b * h.sin() * v.sin() + down * v.cos()) * radius)
    };
    let mut batch = mesh::Batch::default();
    for h in (0..360).step_by(15) {
        for v in (0..180).step_by(10) {
            let (h, v) = (h as f64, v as f64);
            let pts = [
                at(h, v),
                at(h + 15., v),
                at(h + 15., v + 10.),
                at(h, v + 10.),
            ];
            if let [Some(a), Some(b), Some(c), Some(d)] = pts {
                if (b - a).cross(c - a).length_squared() > 1e-12 {
                    batch.triangle([a, b, c], [1., 0.73, 0.12, 1.]);
                }
                if (c - a).cross(d - a).length_squared() > 1e-12 {
                    batch.triangle([a, c, d], [1., 0.73, 0.12, 1.]);
                }
            }
        }
    }
    batch.into_mesh()
}
#[allow(clippy::too_many_arguments)]
pub(super) fn install_lights(
    commands: &mut Commands,
    cache: &mut Runtime,
    project: &Project,
    p: &DetailProjection,
    resources: &AssetRuntime,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    view: LivingView,
) -> Result<(bool, Option<String>), String> {
    let Some(living) = project.living_view() else {
        return Ok((true, None));
    };
    // Resolve all exact immutable package inputs before installing any light.
    let mut actual = vec![];
    let mut missing = vec![];
    for light in &living.lights {
        if !light.enabled || light.dimmer <= 0. {
            continue;
        }
        if project.light_spec_needs_review(light.object_id) {
            missing.push(format!("#{} — положение требует проверки", light.object_id));
            continue;
        }
        let package = match resources.living_package(&light.identity) {
            Ok(Some(p)) => p,
            Ok(None) => return Ok((false, None)),
            Err(problem) => {
                missing.push(format!("#{} — {problem}", light.object_id));
                continue;
            }
        };
        if package.photometry().is_none() {
            missing.push(format!("#{} — нет проверенной КСС", light.object_id));
            continue;
        }
        let Some(frame) = project.light_frame(light.object_id) else {
            missing.push(format!("#{} — нет фактической позиции", light.object_id));
            continue;
        };
        actual.push((light, package.clone(), frame));
    }
    for (light, package, frame) in actual {
        let profile = package.photometry().expect("checked");
        let root = origin(&frame, p);
        let down = local_dir(frame.down).normalize_or(-Vec3::Y);
        let up = local_dir(frame.c90).normalize_or(Vec3::Z);
        if let Some((intensity, angle)) = approximate_cone(profile) {
            let color = light.cct_kelvin.map_or(Color::srgb(1., 0.95, 0.87), |k| {
                let t = ((k - 2700.) / 4300.).clamp(0., 1.) as f32;
                Color::srgb(1. - 0.18 * t, 0.83 + 0.13 * t, 0.62 + 0.38 * t)
            });
            let luminous = commands
                .spawn((
                    Name::new(format!(
                        "P6 IES optical-axis approximate spot #{}",
                        light.object_id
                    )),
                    SpotLight {
                        color,
                        intensity: intensity * light.dimmer as f32,
                        range: (intensity.sqrt() * 0.65).clamp(3., 45.),
                        inner_angle: angle * 0.40,
                        outer_angle: angle,
                        shadow_maps_enabled: cache.light_entities.len() < 6,
                        ..default()
                    },
                    Transform::from_translation(root).looking_to(down, up),
                    RenderLayers::layer(LAYER),
                ))
                .id();
            cache.light_entities.push(luminous);
        }
        // In direct-study mode display the sampled angular distribution at the
        // actual emitter; it is not the extent of illuminated ground.
        if view == LivingView::DirectLux
            && let Some(mesh) = lobe(profile, &frame, root)
        {
            cache.light_entities.push(
                commands
                    .spawn((
                        Name::new("P6 actual normalized IES lobe"),
                        Mesh3d(meshes.add(mesh)),
                        MeshMaterial3d(materials.add(StandardMaterial {
                            base_color: Color::srgb(1., 0.8, 0.2),
                            unlit: true,
                            double_sided: true,
                            cull_mode: None,
                            ..default()
                        })),
                        Transform::IDENTITY,
                        RenderLayers::layer(LAYER),
                    ))
                    .id(),
            );
        }
        info!(
            "P6_NATIVE_LIGHT id={} ies={:?} optical_origin={:?} dimmer={} native_light=approximate_spot study=separate",
            light.object_id, light.ies_sha256, frame.origin_xyz, light.dimmer
        );
    }
    Ok((
        true,
        (!missing.is_empty()).then(|| format!("Нет визуального света: {}", missing.join("; "))),
    ))
}
pub(super) fn study_overlay(
    commands: &mut Commands,
    cache: &mut Runtime,
    project: &Project,
    p: &DetailProjection,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    visible: bool,
) -> Result<Option<String>, String> {
    if !visible {
        return Ok(None);
    }
    let Some(study) = project.living_view().and_then(|v| v.studies.last()) else {
        return Ok(Some("Прямая освещённость: нет сохранённого расчёта".into()));
    };
    if project.stale_lighting_study_ids().contains(&study.id) {
        return Ok(Some(
            "Освещённость: расчёт устарел, исходные значения сохранены; обновите расчёт".into(),
        ));
    }
    let mut batch = mesh::Batch::default();
    let max = study.result.max_lux.unwrap_or(1.).max(1.);
    let r = (study.spacing_m * 0.20).clamp(0.04, 0.8) as f32;
    let mut drawn = 0usize;
    for sample in &study.result.samples {
        let Some(base) = p
            .terrain
            .position(sample.position, p.anchor)
            .map(|x| x.as_vec3())
        else {
            continue;
        };
        let c = match sample.lux {
            Some(lux) => {
                let t = (lux / max).clamp(0., 1.).sqrt() as f32;
                [t, 0.25 + 0.65 * t, 1. - t, 1.]
            }
            None => [0.55, 0.55, 0.55, 1.],
        };
        // Discrete actual sample markers, not interpolated heatmap coverage.
        let center = base + Vec3::Y * 0.20;
        for i in 0..8 {
            let a = std::f32::consts::TAU * i as f32 / 8.;
            let b = std::f32::consts::TAU * (i + 1) as f32 / 8.;
            batch.triangle(
                [
                    center,
                    center + Vec3::new(a.cos() * r, 0., a.sin() * r),
                    center + Vec3::new(b.cos() * r, 0., b.sin() * r),
                ],
                c,
            );
        }
        drawn += 1;
    }
    if let Some(mesh) = batch.into_mesh() {
        cache.overlay_entities.push(
            commands
                .spawn((
                    Name::new("P6 actual direct-only lux sampled points"),
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(materials.add(StandardMaterial {
                        base_color: Color::WHITE,
                        unlit: true,
                        cull_mode: None,
                        double_sided: true,
                        ..default()
                    })),
                    Transform::IDENTITY,
                    RenderLayers::layer(LAYER),
                ))
                .id(),
        );
    }
    info!(
        "P6_NATIVE_STUDY id={:?} actual_discrete_points={} complete={} incomplete={} max_lux={:?}",
        study.id,
        drawn,
        study.result.complete_count,
        study.result.incomplete_count,
        study.result.max_lux
    );
    Ok(Some(format!(
        "Прямой свет: {} известных / {} неполных точек; синий 0, жёлтый {:.2} лк, серый — нет данных. Без отражений, не проверка норм.",
        study.result.complete_count, study.result.incomplete_count, max
    )))
}
