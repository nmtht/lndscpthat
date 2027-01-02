//! Small, actionable graphics settings. The native session remembers settings;
//! headless validation is deliberately independent of the user's config.
use super::*;
use bevy::{
    anti_alias::{fxaa::Fxaa, taa::TemporalAntiAliasing},
    camera::visibility::VisibilityRange,
    core_pipeline::prepass::{DepthPrepass, MotionVectorPrepass, NormalPrepass},
    render::camera::{MipBias, TemporalJitter},
};
use std::collections::HashMap;

#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct GraphicsSettings {
    pub shadow: u8,
    pub aa: u8,
    pub distance: u8,
    pub clouds: u8,
    pub detail: u8,
    pub ao: u8,
}
impl Default for GraphicsSettings {
    fn default() -> Self {
        Self::preset(1)
    }
}
impl GraphicsSettings {
    pub fn preset(level: u8) -> Self {
        match level {
            0 => Self {
                shadow: 1,
                aa: 1,
                distance: 0,
                clouds: 0,
                detail: 0,
                ao: 0,
            },
            2 => Self {
                shadow: 3,
                aa: 2,
                distance: 2,
                clouds: 2,
                detail: 2,
                ao: 1,
            },
            _ => Self {
                shadow: 2,
                aa: 2,
                distance: 1,
                clouds: 1,
                detail: 1,
                ao: 1,
            },
        }
    }
    pub fn preset_index(&self) -> Option<u8> {
        (0..=2).find(|i| *self == Self::preset(*i))
    }
    pub fn value(&self, field: usize) -> u8 {
        [
            self.shadow,
            self.aa,
            self.distance,
            self.clouds,
            self.detail,
            self.ao,
        ]
        .get(field)
        .copied()
        .unwrap_or(0)
    }
    pub fn set(&mut self, field: usize, level: u8) {
        match field {
            0 => self.shadow = level.min(3),
            1 => self.aa = level.min(2),
            2 => self.distance = level.min(2),
            3 => self.clouds = level.min(2),
            4 => self.detail = level.min(2),
            5 => self.ao = level.min(1),
            _ => {}
        }
    }
    pub fn draw_distance(&self) -> f32 {
        [60., 100., 180.][self.distance as usize]
    }
    pub fn lod_scale(&self) -> f32 {
        [0.68, 1., 1.22][self.detail as usize]
    }
    pub fn shadow_size(&self) -> usize {
        [1024, 1024, 2048, 4096][self.shadow as usize]
    }
    pub fn encode(&self) -> String {
        format!(
            "grove-graphics-v1\n{} {} {} {} {} {}\n",
            self.shadow, self.aa, self.distance, self.clouds, self.detail, self.ao
        )
    }
    pub fn decode(text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        if words.next()? != "grove-graphics-v1" {
            return None;
        }
        let mut s = Self::default();
        for field in 0..6 {
            let v = words.next()?.parse::<u8>().ok()?;
            s.set(field, v);
        }
        if words.next().is_some() {
            return None;
        }
        Some(s)
    }
}
#[derive(Resource)]
pub(super) struct SettingsStorage {
    path: Option<PathBuf>,
}
fn config_path() -> Option<PathBuf> {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }?;
    Some(base.join("landscapethat").join("grove-graphics.cfg"))
}
pub(super) fn initial(headless: bool) -> (GraphicsSettings, SettingsStorage) {
    let forced = match std::env::var("GROVE_QUALITY").as_deref() {
        Ok("low") => Some(0),
        Ok("medium") => Some(1),
        Ok("high") => Some(2),
        _ => None,
    };
    let path = if headless || forced.is_some() {
        None
    } else {
        config_path()
    };
    let settings = forced
        .map(GraphicsSettings::preset)
        .or_else(|| {
            path.as_ref()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|s| GraphicsSettings::decode(&s))
        })
        .unwrap_or_default();
    (settings, SettingsStorage { path })
}
pub(super) fn save(s: Res<GraphicsSettings>, storage: Res<SettingsStorage>) {
    if !s.is_changed() {
        return;
    }
    let Some(path) = storage.path.as_ref() else {
        return;
    };
    let Some(parent) = path.parent() else { return };
    if let Err(e) = std::fs::create_dir_all(parent).and_then(|_| std::fs::write(path, s.encode())) {
        warn!("Grove graphics settings could not be saved: {e}");
    }
}
fn scaled_range(base: &VisibilityRange, s: &GraphicsSettings) -> VisibilityRange {
    let max = s.draw_distance();
    let factor = s.lod_scale();
    let scale = |v: f32| (v * factor).min(max);
    VisibilityRange {
        start_margin: scale(base.start_margin.start)..scale(base.start_margin.end),
        end_margin: scale(base.end_margin.start)..scale(base.end_margin.end),
        use_aabb: base.use_aabb,
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) fn apply(
    mut cmd: Commands,
    s: Res<GraphicsSettings>,
    weather: Res<Weather>,
    camera: Single<Entity, (With<Camera3d>, Without<NonProjectCamera>)>,
    sun: Single<Entity, With<DirectionalLight>>,
    mut shadow_map: ResMut<DirectionalLightShadowMap>,
    mut ranges: Query<(Entity, &mut VisibilityRange)>,
    mut original: Local<HashMap<Entity, VisibilityRange>>,
) {
    if !s.is_changed() {
        return;
    }
    shadow_map.size = s.shadow_size();
    let cascades = if s.shadow >= 3 {
        4
    } else if s.shadow == 1 {
        2
    } else {
        3
    };
    cmd.entity(*sun).insert(
        CascadeShadowConfigBuilder {
            num_cascades: cascades,
            first_cascade_far_bound: if s.shadow >= 3 { 11. } else { 9. },
            maximum_distance: s.draw_distance().min(if s.shadow >= 3 {
                85.
            } else if s.shadow == 1 {
                38.
            } else {
                55.
            }),
            ..default()
        }
        .build(),
    );
    let mut cam = cmd.entity(*camera);
    cam.remove::<(
        Fxaa,
        TemporalAntiAliasing,
        TemporalJitter,
        MipBias,
        MotionVectorPrepass,
    )>();
    if s.ao == 0 || weather.ao == 0 {
        cam.remove::<NormalPrepass>();
        if s.aa != 2 {
            cam.remove::<DepthPrepass>();
        }
    }
    match s.aa {
        1 => {
            cam.insert(Fxaa::default());
        }
        2 => {
            cam.insert(TemporalAntiAliasing::default());
        }
        _ => {}
    }
    // Preserve the artist-authored source distances. Switching presets back
    // restores exact LOD thresholds; repeated switches never compound scaling.
    for (e, mut range) in &mut ranges {
        let base = original.entry(e).or_insert_with(|| range.clone());
        *range = scaled_range(base, &s);
    }
    info!(
        "Grove graphics: {:?}, {}m draw distance, {}px shadow maps",
        *s,
        s.draw_distance(),
        s.shadow_size()
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_round_trip_and_bad_input() {
        let mut s = GraphicsSettings::preset(2);
        s.set(0, 0);
        s.set(3, 1);
        assert_eq!(GraphicsSettings::decode(&s.encode()), Some(s));
        assert_eq!(s.preset_index(), None);
        assert!(GraphicsSettings::decode("unknown 1 1 1 1 1 1").is_none());
        assert!(GraphicsSettings::decode("grove-graphics-v1 1 1").is_none());
        assert_eq!(
            GraphicsSettings::decode("grove-graphics-v1 255 255 255 255 255 255").unwrap(),
            GraphicsSettings::preset(2)
        );
    }
    #[test]
    fn draw_range_is_bounded_and_reversible() {
        let base = VisibilityRange::abrupt(16., 33.);
        let low = scaled_range(&base, &GraphicsSettings::preset(0));
        assert!(low.start_margin.start < 16. && low.end_margin.end < 33.);
        assert!(scaled_range(&base, &GraphicsSettings::preset(1)) == base);
        let far = scaled_range(
            &VisibilityRange::abrupt(33., 100.),
            &GraphicsSettings::preset(0),
        );
        assert!(far.end_margin.end <= 60.);
    }
}
