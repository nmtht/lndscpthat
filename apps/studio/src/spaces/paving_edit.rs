//! Explicit illustrative paving edits; never change the conceptual source or outline here.
use project::{AssemblyLayer, DetailedPaving, PavingKind};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Page {
    #[default]
    Surface,
    Assembly,
    Quantities,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Field {
    Width,
    Length,
    Thickness,
    Layer(usize),
}
impl Field {
    pub fn label(self) -> String {
        match self {
            Self::Width => "Формат X".into(),
            Self::Length => "Формат Y".into(),
            Self::Thickness => "Толщина верхнего слоя".into(),
            Self::Layer(i) => format!("Толщина слоя {}", i + 1),
        }
    }
    pub fn get(self, p: &DetailedPaving) -> Option<f64> {
        match self {
            Self::Width => Some(p.format_mm[0]),
            Self::Length => Some(p.format_mm[1]),
            Self::Thickness => Some(p.thickness_mm),
            Self::Layer(i) => p.layers.get(i).map(|l| l.thickness_mm),
        }
    }
    pub fn set(self, p: &mut DetailedPaving, v: f64) -> Result<(), String> {
        let max = if matches!(self, Self::Width | Self::Length) {
            100_000.
        } else {
            10_000.
        };
        if !v.is_finite() || !(1. ..=max).contains(&v) {
            return Err(format!("Введите размер от 1 до {max:.0} мм"));
        }
        match self {
            Self::Width => p.format_mm[0] = v,
            Self::Length => p.format_mm[1] = v,
            Self::Thickness => p.thickness_mm = v,
            Self::Layer(i) => p.layers.get_mut(i).ok_or("Слой не найден")?.thickness_mm = v,
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Edit {
    Kind(PavingKind),
    MaterialNext,
    Format([f64; 2]),
    PatternNext,
    Set(Field, f64),
    Step(Field, f64),
    LayerMaterial(usize),
    LayerAdd,
    LayerRemove(usize),
}
pub(super) fn kinds() -> [PavingKind; 4] {
    [
        PavingKind::UnitPaving,
        PavingKind::Slab,
        PavingKind::LooseAggregate,
        PavingKind::Deck,
    ]
}
pub(super) fn kind_label(k: PavingKind) -> &'static str {
    match k {
        PavingKind::UnitPaving => "Брусчатка",
        PavingKind::Slab => "Плиты",
        PavingKind::LooseAggregate => "Гравий",
        PavingKind::Deck => "Настил",
    }
}
fn materials(k: PavingKind) -> &'static [&'static str] {
    match k {
        PavingKind::UnitPaving => &["Stone pavers", "Granite pavers", "Clay brick"],
        PavingKind::Slab => &["Granite slab", "Concrete slab", "Sandstone slab"],
        PavingKind::LooseAggregate => &["Gravel", "Sand", "Crushed stone"],
        PavingKind::Deck => &["Timber deck", "Thermowood", "Wood composite"],
    }
}
fn patterns(k: PavingKind) -> &'static [&'static str] {
    match k {
        PavingKind::UnitPaving | PavingKind::Slab => &["Running bond", "Stacked bond"],
        PavingKind::LooseAggregate => &["Loose scatter"],
        PavingKind::Deck => &["Parallel boards"],
    }
}
fn next(current: &str, set: &[&str]) -> String {
    set[set.iter().position(|v| *v == current).map_or(0, |i| i + 1) % set.len()].into()
}
pub(super) fn formats(k: PavingKind) -> [[f64; 2]; 3] {
    match k {
        PavingKind::UnitPaving => [[200., 100.], [300., 150.], [100., 100.]],
        PavingKind::Slab => [[600., 300.], [600., 600.], [900., 450.]],
        PavingKind::LooseAggregate => [[10., 10.], [20., 20.], [40., 40.]],
        PavingKind::Deck => [[2000., 140.], [3000., 145.], [4000., 120.]],
    }
}
pub(super) fn edit(p: &mut DetailedPaving, a: Edit) -> Result<(), String> {
    match a {
        Edit::Kind(k) => {
            if k != p.kind {
                p.kind = k;
                p.material = materials(k)[0].into();
                p.format_mm = formats(k)[0];
                p.pattern = patterns(k)[0].into();
                p.thickness_mm = match k {
                    PavingKind::UnitPaving => 60.,
                    PavingKind::Slab => 40.,
                    PavingKind::LooseAggregate => 50.,
                    PavingKind::Deck => 28.,
                };
            }
        }
        Edit::MaterialNext => p.material = next(&p.material, materials(p.kind)),
        Edit::Format(v) => {
            Field::Width.set(p, v[0])?;
            Field::Length.set(p, v[1])?;
        }
        Edit::PatternNext => p.pattern = next(&p.pattern, patterns(p.kind)),
        Edit::Set(f, v) => f.set(p, v)?,
        Edit::Step(f, d) => f.set(p, f.get(p).ok_or("Слой не найден")? + d)?,
        Edit::LayerMaterial(i) => {
            let l = p.layers.get_mut(i).ok_or("Слой не найден")?;
            l.material = next(
                &l.material,
                &[
                    "Bedding",
                    "Sand",
                    "Gravel base",
                    "Concrete base",
                    "Drainage aggregate",
                    "Subbase",
                ],
            );
        }
        Edit::LayerAdd => {
            if p.layers.len() >= 12 {
                return Err("В редакторе допускается до 12 слоёв".into());
            }
            p.layers.push(AssemblyLayer {
                material: "Subbase".into(),
                thickness_mm: 100.,
            });
        }
        Edit::LayerRemove(i) => {
            if p.layers.len() <= 1 {
                return Err("Оставьте хотя бы один слой конструкции".into());
            }
            if i >= p.layers.len() {
                return Err("Слой не найден".into());
            }
            p.layers.remove(i);
        }
    }
    Ok(())
}
/// Bare values mean millimetres. Explicit cm and m also accepted.
pub(super) fn parse_mm(s: &str) -> Result<f64, String> {
    let s = s
        .trim()
        .to_lowercase()
        .replace(',', ".")
        .replace("мм", "mm")
        .replace("см", "cm")
        .replace("м", "m");
    let (t, f) = if let Some(v) = s.strip_suffix("mm") {
        (v, 1.)
    } else if let Some(v) = s.strip_suffix("cm") {
        (v, 10.)
    } else if let Some(v) = s.strip_suffix('m') {
        (v, 1000.)
    } else {
        (s.as_str(), 1.)
    };
    let n = t
        .trim()
        .parse::<f64>()
        .map_err(|_| "Введите число в мм, см или м")?
        * f;
    if n.is_finite() {
        Ok(n)
    } else {
        Err("Введите конечный размер".into())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_units() {
        assert_eq!(parse_mm("23.5 cm").unwrap(), 235.);
        assert_eq!(parse_mm("23,5 см").unwrap(), 235.);
        assert_eq!(parse_mm("0,6 м").unwrap(), 600.);
        assert_eq!(parse_mm("0,6 m").unwrap(), 600.);
        assert!(parse_mm("NaN").is_err());
        assert!(parse_mm("100 kilometers").is_err());
    }
}
