//! Native graphical workspace presentation. Each workspace renders its own scene and inspector.
use super::{
    Editor, Space,
    concept_pattern::{self, Pattern},
    detail_scene::DetailImage,
    paving_edit::{self, Edit as PavingEdit, Field as PavingField, Page as PavingPage},
    visual::{self, Action, Layout, PlantField, Selection, State, TextKind, Tool},
};
use bevy::{prelude::*, window::PrimaryWindow};
use geometry::Shape;
use project::{Artifact, ConceptKind, EntityId, Project};

const BG: Color = Color::srgb(0.055, 0.085, 0.085);
const PANEL: Color = Color::srgb(0.085, 0.135, 0.13);
const TILE: Color = Color::srgb(0.13, 0.205, 0.19);
const ACTIVE: Color = Color::srgb(0.28, 0.55, 0.36);
const LIGHT: Color = Color::srgb(0.92, 0.95, 0.89);
const MUTE: Color = Color::srgb(0.65, 0.76, 0.70);
const LIME: Color = Color::srgb(0.69, 0.90, 0.43);
const AMBER: Color = Color::srgb(1., 0.74, 0.38);
const TEAL: Color = Color::srgb(0.37, 0.83, 0.7);
#[derive(Component)]
pub(super) struct WorkspaceRoot;
#[derive(Resource)]
pub(super) struct StudioFont(Handle<Font>);
#[derive(Clone, PartialEq)]
pub(super) struct RenderKey {
    state: State,
    space: Space,
    revision: u64,
    status: String,
    size: Vec2,
}

pub(super) fn setup_font(commands: &mut Commands, fonts: &mut Assets<Font>) {
    let font = [
        "/System/Library/Fonts/Supplemental/Arial.ttf",
        "C:/Windows/Fonts/segoeui.ttf",
        "/usr/share/fonts/truetype/liberation2/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ]
    .iter()
    .find_map(|p| std::fs::read(p).ok())
    .map(|b| fonts.add(Font::from_bytes(b)))
    .unwrap_or_default();
    commands.insert_resource(StudioFont(font));
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> Node {
    Node {
        position_type: PositionType::Absolute,
        left: px(x),
        top: px(y),
        width: px(w.max(1.)),
        height: px(h.max(1.)),
        ..default()
    }
}
struct Painter<'a, 'b, 'c> {
    cmd: &'a mut Commands<'b, 'c>,
    font: Handle<Font>,
}
impl Painter<'_, '_, '_> {
    fn panel(&mut self, parent: Entity, r: Rect, color: Color, clip: bool) -> Entity {
        self.cmd
            .spawn((
                ChildOf(parent),
                Node {
                    border_radius: BorderRadius::all(px(8.)),
                    overflow: if clip {
                        Overflow::clip()
                    } else {
                        Overflow::visible()
                    },
                    ..rect(r.min.x, r.min.y, r.width(), r.height())
                },
                BackgroundColor(color),
            ))
            .id()
    }
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        parent: Entity,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        text: impl Into<String>,
        size: f32,
        color: Color,
    ) {
        self.cmd.spawn((
            ChildOf(parent),
            rect(x, y, w, h),
            Text::new(text),
            TextFont {
                font: self.font.clone().into(),
                font_size: FontSize::Px(size),
                ..default()
            },
            TextColor(color),
        ));
    }
    #[allow(clippy::too_many_arguments)]
    fn button(
        &mut self,
        parent: Entity,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        action: Action,
        on: bool,
    ) {
        let p = self
            .cmd
            .spawn((
                ChildOf(parent),
                Node {
                    border_radius: BorderRadius::all(px(6.)),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..rect(x, y, w, h)
                },
                BackgroundColor(if on { ACTIVE } else { TILE }),
                action,
            ))
            .id();
        self.cmd.spawn((
            ChildOf(p),
            Text::new(label),
            TextFont {
                font: self.font.clone().into(),
                font_size: FontSize::Px(14.),
                ..default()
            },
            TextColor(LIGHT),
        ));
    }
    fn block(&mut self, parent: Entity, x: f32, y: f32, w: f32, h: f32, color: Color) {
        self.cmd
            .spawn((ChildOf(parent), rect(x, y, w, h), BackgroundColor(color)));
    }
    fn line(&mut self, parent: Entity, a: Vec2, b: Vec2, width: f32, color: Color) {
        let d = b - a;
        let len = d.length();
        if !len.is_finite() || len < 0.2 {
            return;
        }
        let c = (a + b) * 0.5;
        self.cmd.spawn((
            ChildOf(parent),
            rect(c.x - len / 2., c.y - width / 2., len, width),
            UiTransform::from_rotation(Rot2::radians(d.y.atan2(d.x))),
            BackgroundColor(color),
        ));
    }
    fn circle(
        &mut self,
        parent: Entity,
        center: Vec2,
        r: f32,
        fill: Color,
        border: Color,
        width: f32,
    ) {
        if !r.is_finite() || r < 0.5 {
            return;
        }
        self.cmd.spawn((
            ChildOf(parent),
            Node {
                border_radius: BorderRadius::MAX,
                border: UiRect::all(px(width)),
                ..rect(center.x - r, center.y - r, r * 2., r * 2.)
            },
            BackgroundColor(fill),
            BorderColor::all(border),
        ));
    }
    fn wire(&mut self, parent: Entity, a: Vec2, b: Vec2, width: f32, color: Color) {
        let c1 = a + Vec2::new(65., 0.);
        let c2 = b - Vec2::new(65., 0.);
        let mut prev = a;
        for i in 1..=16 {
            let t = i as f32 / 16.;
            let u = 1. - t;
            let q = a * u * u * u + c1 * 3. * u * u * t + c2 * 3. * u * t * t + b * t * t * t;
            self.line(parent, prev, q, width, color);
            prev = q;
        }
    }
    fn grid(&mut self, parent: Entity, size: Vec2, pan: Vec2, step: f32) {
        let step = step.max(14.);
        let color = Color::srgb(0.10, 0.17, 0.16);
        let mut x = pan.x.rem_euclid(step);
        while x < size.x {
            self.block(parent, x, 0., 0.7, size.y, color);
            x += step;
        }
        let mut y = pan.y.rem_euclid(step);
        while y < size.y {
            self.block(parent, 0., y, size.x, 0.7, color);
            y += step;
        }
    }
    fn fill_polygon(&mut self, parent: Entity, points: &[Vec2], size: Vec2, color: Color) {
        if points.len() < 3 {
            return;
        }
        let low = points
            .iter()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min)
            .clamp(0., size.y);
        let high = points
            .iter()
            .map(|p| p.y)
            .fold(f32::NEG_INFINITY, f32::max)
            .clamp(0., size.y);
        let mut y = low;
        while y < high {
            let h = (high - y).min(5.);
            let cy = y + h / 2.;
            let mut xs = vec![];
            let mut a = points[points.len() - 1];
            for &b in points {
                if (a.y > cy) != (b.y > cy) {
                    xs.push(a.x + (b.x - a.x) * (cy - a.y) / (b.y - a.y));
                }
                a = b;
            }
            xs.sort_by(f32::total_cmp);
            for pair in xs.as_chunks::<2>().0 {
                let x = pair[0].clamp(0., size.x);
                let end = pair[1].clamp(0., size.x);
                if end > x {
                    self.block(parent, x, y, end - x, h + 0.15, color);
                }
            }
            y += 5.;
        }
    }
    fn outline(&mut self, parent: Entity, p: &[Vec2], closed: bool, width: f32, color: Color) {
        for q in p.windows(2) {
            self.line(parent, q[0], q[1], width, color);
        }
        if closed && let (Some(a), Some(b)) = (p.last(), p.first()) {
            self.line(parent, *a, *b, width, color);
        }
    }
}
fn bounds(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::from_corners(Vec2::new(x, y), Vec2::new(x + w, y + h))
}
fn short(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn rgb(t: [u8; 3], a: f32) -> Color {
    Color::srgba(
        f32::from(t[0]) / 255.,
        f32::from(t[1]) / 255.,
        f32::from(t[2]) / 255.,
        a,
    )
}

fn header(p: &mut Painter, root: Entity, e: &Editor, s: &State, size: Vec2) {
    p.block(root, 0., 0., size.x, 82., PANEL);
    p.text(root, 18., 12., 205., 25., "landscapethat!", 21., LIGHT);
    let mut x = 217.;
    for (name, space) in [
        ("Vision", Space::Vision),
        ("Concept", Space::Concept),
        ("Detail", Space::Detail),
    ] {
        p.button(
            root,
            x,
            7.,
            100.,
            34.,
            name,
            Action::Tab(space),
            e.doc.active == space,
        );
        x += 106.;
    }
    let x = (size.x - 328.).max(550.);
    for (i, (label, action)) in [
        ("Undo", Action::Undo),
        ("Redo", Action::Redo),
        ("Save", Action::Save),
        ("Open", Action::Open),
    ]
    .into_iter()
    .enumerate()
    {
        p.button(root, x + i as f32 * 77., 7., 70., 34., label, action, false);
    }
    let tools: Vec<(&str, Action, bool)> = match e.doc.active {
        Space::Vision => vec![
            ("Select", Action::Tool(Tool::Pick), s.tool == Tool::Pick),
            ("Add note", Action::NewNote, false),
            ("Add sheet", Action::NewSheet, false),
            (
                "Connect",
                Action::Tool(Tool::Connect),
                s.tool == Tool::Connect,
            ),
            ("Fit board", Action::Fit, false),
            ("Previous", Action::Previous, false),
            ("Next", Action::Next, false),
        ],
        Space::Concept => vec![
            ("Select", Action::Tool(Tool::Pick), s.tool == Tool::Pick),
            ("Tree", Action::Tool(Tool::Tree), s.tool == Tool::Tree),
            ("Shrub", Action::Tool(Tool::Shrub), s.tool == Tool::Shrub),
            (
                "Planting mass",
                Action::Tool(Tool::Mass),
                s.tool == Tool::Mass,
            ),
            ("Sketch", Action::Tool(Tool::Sketch), s.tool == Tool::Sketch),
            ("Draw area", Action::Tool(Tool::Area), s.tool == Tool::Area),
            ("Finish", Action::Finish, false),
            ("Fit site", Action::Fit, false),
        ],
        Space::Detail => vec![
            ("Select", Action::Tool(Tool::Pick), !s.detail_3d),
            ("Add birch", Action::DetailBirch, false),
            ("Detail paving", Action::DetailPaving, false),
            ("Show source", Action::GoSource, false),
            ("Fit site", Action::Fit, false),
            ("Plan", Action::DetailView(false), !s.detail_3d),
            ("3D", Action::DetailView(true), s.detail_3d),
        ],
    };
    let mut x = 16.;
    for (label, a, on) in tools {
        let w = (label.len() as f32 * 7.0 + 25.).max(77.);
        p.button(root, x, 47., w, 30., label, a, on);
        x += w + 6.;
    }
    p.text(
        root,
        size.x - 290.,
        51.,
        276.,
        24.,
        match e.doc.active {
            Space::Vision => "IDEAS  /  LINKS  /  ALBUM",
            Space::Concept => "SKETCH  /  PLACE  /  INTENT",
            Space::Detail => "SELECT  /  DEVELOP  /  SPECIFY",
        },
        12.,
        MUTE,
    );
}
fn draw_vision(p: &mut Painter, parent: Entity, e: &Editor, s: &State, size: Vec2) {
    let model = &e.doc.model;
    let v = s.view(Space::Vision);
    p.grid(parent, size, v.pan, 48. * v.zoom);
    let cs = s.card_size();
    for &l in &model.vision().links {
        let a = s.card_position(model, l.from) + Vec2::new(cs.x, cs.y * 0.5);
        let b = s.card_position(model, l.to) + Vec2::new(0., cs.y * 0.5);
        let active =
            matches!(s.selected(Space::Vision),Some(Selection::Record(id))if id==l.from||id==l.to);
        p.wire(
            parent,
            a,
            b,
            if active { 2.8 } else { 2. },
            if active { LIME } else { TEAL },
        );
    }
    for (id, a) in model.records() {
        if let Artifact::Sheet { note, .. } = a {
            let a = s.card_position(model, *note) + Vec2::new(cs.x, cs.y * 0.5);
            let b = s.card_position(model, *id) + Vec2::new(0., cs.y * 0.5);
            p.wire(parent, a, b, 1.8, AMBER);
        }
    }
    if let Some(from) = s.wire
        && let Some(cursor) = s.cursor
    {
        p.wire(
            parent,
            s.card_position(model, from) + Vec2::new(cs.x, cs.y * 0.5),
            cursor,
            2.5,
            AMBER,
        );
    }
    for id in visual::vision_ids(model) {
        let pos = s.card_position(model, id);
        let selected = s.selected(Space::Vision) == Some(Selection::Record(id));
        let sheet = matches!(model.record(id), Some(Artifact::Sheet { .. }));
        let border = if selected {
            LIME
        } else if sheet {
            AMBER
        } else {
            Color::srgb(0.25, 0.39, 0.31)
        };
        let card = p
            .cmd
            .spawn((
                ChildOf(parent),
                Node {
                    border_radius: BorderRadius::all(px(9.)),
                    border: UiRect::all(px(if selected { 2. } else { 1. })),
                    overflow: Overflow::clip(),
                    ..rect(pos.x, pos.y, cs.x, cs.y)
                },
                BackgroundColor(if selected {
                    Color::srgb(0.15, 0.26, 0.2)
                } else {
                    PANEL
                }),
                BorderColor::all(border),
            ))
            .id();
        let z = v.zoom;
        let title = visual::note_title(model, id);
        p.text(
            card,
            12. * z,
            9. * z,
            cs.x - 24. * z,
            20. * z,
            if sheet { "ALBUM SHEET" } else { "IDEA" },
            (10. * z).clamp(8., 18.),
            if sheet { AMBER } else { LIME },
        );
        p.text(
            card,
            12. * z,
            31. * z,
            cs.x - 24. * z,
            37. * z,
            short(&title, 42),
            (18. * z).clamp(11., 27.),
            LIGHT,
        );
        let body = match model.record(id) {
            Some(Artifact::Note { text }) => {
                let rest = text.lines().skip(1).collect::<Vec<_>>().join(" ");
                if rest.is_empty() {
                    short(text, 80)
                } else {
                    short(&rest, 100)
                }
            }
            Some(Artifact::Sheet { note, .. }) => {
                format!("From: {}", visual::note_title(model, *note))
            }
            _ => String::new(),
        };
        p.text(
            card,
            12. * z,
            68. * z,
            cs.x - 24. * z,
            42. * z,
            body,
            (12. * z).clamp(8., 18.),
            MUTE,
        );
        if !sheet {
            p.circle(
                parent,
                pos + Vec2::new(0., cs.y / 2.),
                6. * z.max(0.7),
                PANEL,
                TEAL,
                1.5,
            );
            p.circle(
                parent,
                pos + Vec2::new(cs.x, cs.y / 2.),
                6.5 * z.max(0.7),
                if selected { LIME } else { TEAL },
                LIGHT,
                1.,
            );
        }
    }
    if visual::vision_ids(model).is_empty() {
        p.text(
            parent,
            32.,
            55.,
            size.x - 64.,
            80.,
            "Start with an idea. Add a note, then connect it to another idea.",
            23.,
            MUTE,
        );
    }
}
fn shape_record(p: &Project, space: Space, id: EntityId) -> Option<EntityId> {
    if space == Space::Detail
        && let Some((r, _)) = p
            .records()
            .iter()
            .find(|(_, a)| matches!(a,Artifact::Paving{paving}if paving.boundary==id))
    {
        return Some(*r);
    }
    p.records().iter().find_map(|(r, a)| {
        matches!(a,Artifact::Surface{surface}if surface.boundary==id).then_some(*r)
    })
}
fn draw_plan(p: &mut Painter, parent: Entity, e: &Editor, s: &State, size: Vec2) {
    let model = &e.doc.model;
    let space = e.doc.active;
    let v = s.view(space);
    p.grid(
        parent,
        size,
        v.pan,
        if v.zoom < 12. { v.zoom * 5. } else { v.zoom },
    );
    for (id, shape) in model.shapes() {
        if space == Space::Concept
            && model
                .records()
                .iter()
                .any(|(_, a)| matches!(a,Artifact::Paving{paving}if paving.boundary==id))
        {
            continue;
        }
        let target =
            shape_record(model, space, id).map_or(Selection::Geometry(id), Selection::Record);
        let chosen = s.selected(space) == Some(target);
        let color = if chosen { AMBER } else { TEAL };
        let project = |q| s.local_position(model, space, s.preview_world(q, target, space));
        match shape {
            Shape::Point { at } => {
                let q = project(*at);
                p.circle(parent, q, 5., if chosen { AMBER } else { TEAL }, LIGHT, 1.);
            }
            Shape::Polygon { vertices } => {
                let points = vertices.iter().copied().map(project).collect::<Vec<_>>();
                let appearance = match target {
                    Selection::Record(r) => match model.record(r) {
                        Some(Artifact::Surface { surface }) => {
                            if space == Space::Detail {
                                Color::srgba(0.38, 0.52, 0.39, 0.12)
                            } else {
                                rgb(surface.tint, 0.55)
                            }
                        }
                        Some(Artifact::Paving { .. }) => Color::srgba(0.70, 0.73, 0.68, 0.72),
                        _ => Color::srgba(0.20, 0.44, 0.35, 0.30),
                    },
                    _ => Color::srgba(0.20, 0.44, 0.35, 0.30),
                };
                p.fill_polygon(parent, &points, size, appearance);
                if space == Space::Concept
                    && let Selection::Record(r) = target
                    && let Some(Artifact::Surface { surface }) = model.record(r)
                {
                    let pattern = Pattern::from_key(surface.texture_ref.as_deref());
                    for (a, b) in concept_pattern::strokes(
                        pattern,
                        &points,
                        size,
                        v.pan + s.preview_delta(target, space),
                        v.zoom,
                    ) {
                        p.line(parent, a, b, 1.3, Color::srgba(0.94, 0.96, 0.76, 0.48));
                    }
                }
                p.outline(parent, &points, true, if chosen { 3. } else { 1.8 }, color);
            }
            _ => {
                if let Ok(points) = shape.contour(0.05) {
                    let pts = points.into_iter().map(project).collect::<Vec<_>>();
                    p.outline(parent, &pts, false, if chosen { 3. } else { 2. }, color);
                }
            }
        }
    }
    for (id, a) in model.records() {
        if let Artifact::Symbol { symbol } = a {
            let target = Selection::Record(*id);
            let q = s.local_position(
                model,
                space,
                s.preview_world(symbol.position, target, space),
            );
            let radius = (symbol.diameter_m as f32 * v.zoom / 2.).max(7.);
            let selected = s.selected(space) == Some(target);
            let fill = if space == Space::Detail {
                Color::srgba(0.35, 0.59, 0.35, 0.08)
            } else {
                match symbol.kind {
                    ConceptKind::Tree => Color::srgba(0.30, 0.67, 0.33, 0.70),
                    ConceptKind::Shrub => Color::srgba(0.52, 0.70, 0.28, 0.72),
                    ConceptKind::PlantingMass => Color::srgba(0.38, 0.58, 0.42, 0.50),
                }
            };
            p.circle(
                parent,
                q,
                radius,
                fill,
                if selected { AMBER } else { LIME },
                if selected { 3. } else { 1.5 },
            );
            if space == Space::Concept {
                // Sketch canopy glyphs are visual intentions, not detailed model geometry.
                // A fixed radial layout keeps them stable under pan/zoom and cheap to repaint.
                let (lobes, offset, lobe) = match symbol.kind {
                    ConceptKind::Tree => (7,0.43,0.40),
                    ConceptKind::Shrub => (5,0.34,0.43),
                    ConceptKind::PlantingMass => (10,0.52,0.26),
                };
                if radius>13. {
                    for i in 0..lobes {
                        let angle=(i as f32/lobes as f32)*std::f32::consts::TAU + *id as f32*0.17;
                        let center=q+Vec2::from_angle(angle)*radius*offset;
                        let green=if i%3==0 {Color::srgba(0.75,0.83,0.37,0.30)} else {Color::srgba(0.13,0.38,0.22,0.33)};
                        p.circle(parent,center,radius*lobe,green,Color::srgba(0.75,0.91,0.62,0.25),1.);
                    }
                }
                if symbol.kind!=ConceptKind::PlantingMass {p.circle(parent, q, (radius * 0.11).max(2.), PANEL, TEAL, 1.);}
                p.text(
                    parent,
                    q.x - 65.,
                    q.y + radius + 2.,
                    130.,
                    24.,
                    symbol.label.clone(),
                    13.,
                    if selected { AMBER } else { LIGHT },
                );
            } else if !model.records().iter().any(|(_,a)|matches!(a,Artifact::Plant{plant}if plant.source_concept==*id&&plant.position.distance(symbol.position)<0.1)) {
                p.text(
                    parent,
                    q.x - 75.,
                    q.y + radius + 1.,
                    144.,
                    22.,
                    format!("Idea: {}", symbol.label),
                    12.,
                    MUTE,
                );
            }
        }
    }
    if space == Space::Detail {
        for (id, a) in model.records() {
            if let Artifact::Plant { plant } = a {
                let target = Selection::Record(*id);
                let q =
                    s.local_position(model, space, s.preview_world(plant.position, target, space));
                let mature = (plant.mature_crown_m as f32 * v.zoom / 2.).max(5.);
                let planting = (plant.planting_crown_m as f32 * v.zoom / 2.).max(3.);
                let selected = s.selected(space) == Some(target);
                p.circle(
                    parent,
                    q,
                    mature,
                    Color::srgba(0.30, 0.66, 0.35, 0.20),
                    if selected { AMBER } else { LIME },
                    if selected { 3. } else { 1.5 },
                );
                p.circle(
                    parent,
                    q,
                    planting,
                    Color::srgb(0.23, 0.66, 0.34),
                    TEAL,
                    1.5,
                );
                p.circle(parent, q, 3., LIGHT, TEAL, 1.);
                p.text(
                    parent,
                    q.x - 75.,
                    q.y + mature + 3.,
                    160.,
                    38.,
                    short(&plant.species, 35),
                    13.,
                    if selected { AMBER } else { LIGHT },
                );
            }
        }
    }
    if !s.draft.is_empty() {
        let mut points = s
            .draft
            .iter()
            .map(|p| s.local_position(model, space, *p))
            .collect::<Vec<_>>();
        if s.tool == Tool::Area
            && let Some(cursor) = s.cursor
        {
            points.push(cursor);
        }
        p.outline(
            parent,
            &points,
            s.tool == Tool::Area && points.len() > 2,
            2.5,
            AMBER,
        );
        for q in points {
            p.circle(parent, q, 3., AMBER, LIGHT, 1.);
        }
    }
    let scale = if v.zoom >= 12. { 5. } else { 10. };
    let x = 18.;
    let y = size.y - 24.;
    p.line(
        parent,
        Vec2::new(x, y),
        Vec2::new(x + v.zoom * scale, y),
        2.5,
        LIGHT,
    );
    p.text(
        parent,
        x,
        y - 20.,
        80.,
        20.,
        format!("{scale:.0} m"),
        12.,
        LIGHT,
    );
}
fn label(p: &mut Painter, parent: Entity, w: f32, y: f32, text: impl Into<String>) {
    p.text(parent, 14., y, w - 28., 20., text, 13., MUTE);
}
fn full(p: &mut Painter, parent: Entity, w: f32, y: f32, name: &str, a: Action) {
    p.button(parent, 14., y, w - 28., 34., name, a, false);
}
fn vision_inspector(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32, h: f32) {
    let m = &e.doc.model;
    p.text(parent, 14., 12., w - 28., 28., "Idea card", 20., LIGHT);
    if let Some(edit) = &s.editing {
        let title = match edit.kind {
            TextKind::NewNote => "New idea",
            TextKind::NewSheet(_) => "New album sheet",
            TextKind::Edit(_) => "Edit card",
            TextKind::PavingNumber(..) => "Edit paving dimension",
        };
        label(p, parent, w, 43., title);
        let box_h = (h - 210.).clamp(130., 310.);
        let field = p.panel(parent, bounds(14., 70., w - 28., box_h), BG, true);
        p.text(
            field,
            10.,
            10.,
            w - 48.,
            box_h - 20.,
            if edit.select_all {
                format!("[selected] {}", edit.buffer)
            } else {
                format!("{}_", edit.buffer)
            },
            16.,
            LIGHT,
        );
        p.button(
            parent,
            14.,
            80. + box_h,
            (w - 34.) / 2.,
            34.,
            "Apply",
            Action::ApplyText,
            true,
        );
        p.button(
            parent,
            20. + (w - 34.) / 2.,
            80. + box_h,
            (w - 34.) / 2.,
            34.,
            "Cancel",
            Action::CancelText,
            false,
        );
        label(
            p,
            parent,
            w,
            123. + box_h,
            "Enter: apply | Shift+Enter: line",
        );
        return;
    }
    if let Some(id) = s.choice_record(Space::Vision) {
        match m.record(id) {
            Some(Artifact::Note { text }) => {
                p.text(
                    parent,
                    14.,
                    48.,
                    w - 28.,
                    62.,
                    visual::note_title(m, id),
                    22.,
                    LIGHT,
                );
                p.text(
                    parent,
                    14.,
                    118.,
                    w - 28.,
                    107.,
                    short(text, 500),
                    15.,
                    MUTE,
                );
                full(p, parent, w, 232., "Edit note", Action::EditText);
                full(p, parent, w, 272., "Add album sheet", Action::NewSheet);
                label(p, parent, w, 318., "Connected ideas");
                let mut y = 342.;
                for l in m
                    .vision()
                    .links
                    .iter()
                    .filter(|l| l.from == id || l.to == id)
                    .take(4)
                {
                    let other = if l.from == id { l.to } else { l.from };
                    p.button(
                        parent,
                        14.,
                        y,
                        w - 78.,
                        27.,
                        &short(&visual::note_title(m, other), 24),
                        Action::GoRecord(other),
                        false,
                    );
                    p.button(
                        parent,
                        w - 58.,
                        y,
                        44.,
                        27.,
                        "x",
                        Action::LinkRemove(*l),
                        false,
                    );
                    y += 32.;
                }
            }
            Some(Artifact::Sheet { note, title }) => {
                p.text(parent, 14., 48., w - 28., 65., title, 22., LIGHT);
                label(
                    p,
                    parent,
                    w,
                    125.,
                    format!("From: {}", visual::note_title(m, *note)),
                );
                full(
                    p,
                    parent,
                    w,
                    155.,
                    "Open source idea",
                    Action::GoNote(*note),
                );
                full(p, parent, w, 195., "Edit title", Action::EditText);
            }
            _ => {}
        }
    } else {
        p.text(parent,14.,55.,w-28.,95.,"Create a note and connect its right port to another idea. Drag cards to arrange your board.",16.,MUTE);
        full(p, parent, w, 165., "Add an idea", Action::NewNote);
    }
    let y = (h - 124.).max(435.);
    if y < h - 30. {
        label(p, parent, w, y, "Album sheets");
        let mut at = y + 23.;
        for (id, a) in m
            .records()
            .iter()
            .filter(|(_, r)| matches!(r, Artifact::Sheet { .. }))
            .take(2)
        {
            if at + 25. > h {
                break;
            }
            if let Artifact::Sheet { title, .. } = a {
                p.button(
                    parent,
                    14.,
                    at,
                    w - 28.,
                    26.,
                    &short(title, 30),
                    Action::GoRecord(*id),
                    false,
                );
                at += 30.;
            }
        }
    }
}
#[allow(clippy::too_many_arguments)]
fn adjust_row(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    name: &str,
    val: String,
    f: PlantField,
    step: f64,
) {
    p.text(
        parent,
        14.,
        y + 4.,
        w - 115.,
        23.,
        format!("{name}  {val}"),
        14.,
        LIGHT,
    );
    p.button(
        parent,
        w - 98.,
        y,
        38.,
        30.,
        "-",
        Action::AdjustPlant(f, -step),
        false,
    );
    p.button(
        parent,
        w - 54.,
        y,
        38.,
        30.,
        "+",
        Action::AdjustPlant(f, step),
        false,
    );
}
/// Numeric stepping is optional; the value itself is editable with mm/cm/m input.
#[allow(clippy::too_many_arguments)]
fn paving_number(
    p: &mut Painter,
    parent: Entity,
    w: f32,
    y: f32,
    name: &str,
    field: PavingField,
    val: f64,
    step: f64,
) {
    p.button(
        parent,
        14.,
        y,
        w - 116.,
        30.,
        &format!("{name}  {val:.1} mm"),
        Action::EditPavingNumber(field),
        false,
    );
    p.button(
        parent,
        w - 98.,
        y,
        38.,
        30.,
        "-",
        Action::Paving(PavingEdit::Step(field, -step)),
        false,
    );
    p.button(
        parent,
        w - 54.,
        y,
        38.,
        30.,
        "+",
        Action::Paving(PavingEdit::Step(field, step)),
        false,
    );
}
fn paving_inspector(
    p: &mut Painter,
    parent: Entity,
    s: &State,
    w: f32,
    paving: &project::DetailedPaving,
) {
    p.text(
        parent,
        14.,
        48.,
        w - 28.,
        43.,
        paving.material.clone(),
        22.,
        LIGHT,
    );
    for (i, (name, page)) in [
        ("Surface", PavingPage::Surface),
        ("Assembly", PavingPage::Assembly),
    ]
    .into_iter()
    .enumerate()
    {
        p.button(
            parent,
            14. + i as f32 * ((w - 28.) / 2.),
            92.,
            (w - 34.) / 2.,
            30.,
            name,
            Action::PavingPage(page),
            s.paving_page == page,
        );
    }
    match s.paving_page {
        PavingPage::Surface => {
            label(p, parent, w, 128., "Surface type preset");
            for (i, k) in paving_edit::kinds().into_iter().enumerate() {
                p.button(
                    parent,
                    14. + i as f32 * ((w - 28.) / 4.),
                    148.,
                    (w - 44.) / 4.,
                    30.,
                    paving_edit::kind_label(k),
                    Action::Paving(PavingEdit::Kind(k)),
                    paving.kind == k,
                );
            }
            full(
                p,
                parent,
                w,
                184.,
                &format!("Material: {}  ›", paving.material),
                Action::Paving(PavingEdit::MaterialNext),
            );
            for (i, f) in paving_edit::formats(paving.kind).into_iter().enumerate() {
                p.button(
                    parent,
                    14. + i as f32 * ((w - 28.) / 3.),
                    224.,
                    (w - 40.) / 3.,
                    30.,
                    &format!("{}×{}", f[0], f[1]),
                    Action::Paving(PavingEdit::Format(f)),
                    paving.format_mm == f,
                );
            }
            paving_number(
                p,
                parent,
                w,
                260.,
                "Format X",
                PavingField::Width,
                paving.format_mm[0],
                10.,
            );
            paving_number(
                p,
                parent,
                w,
                294.,
                "Format Y",
                PavingField::Length,
                paving.format_mm[1],
                10.,
            );
            full(
                p,
                parent,
                w,
                330.,
                &format!("Pattern: {}  ›", paving.pattern),
                Action::Paving(PavingEdit::PatternNext),
            );
            paving_number(
                p,
                parent,
                w,
                370.,
                "Top",
                PavingField::Thickness,
                paving.thickness_mm,
                5.,
            );
            label(
                p,
                parent,
                w,
                406.,
                "Click a value to enter exact millimetres",
            );
            full(p, parent, w, 430., "Open concept outline", Action::GoSource);
        }
        PavingPage::Assembly => {
            let total =
                paving.thickness_mm + paving.layers.iter().map(|l| l.thickness_mm).sum::<f64>();
            label(
                p,
                parent,
                w,
                129.,
                format!("Total {total:.1} mm | top {:.1} mm", paving.thickness_mm),
            );
            let start = s
                .paving_layer_start
                .min(paving.layers.len().saturating_sub(3));
            for (i, l) in paving.layers.iter().enumerate().skip(start).take(3) {
                let y = 155. + (i - start) as f32 * 68.;
                p.button(
                    parent,
                    14.,
                    y,
                    w - 78.,
                    27.,
                    &format!("{}. {}  ›", i + 1, l.material),
                    Action::Paving(PavingEdit::LayerMaterial(i)),
                    false,
                );
                p.button(
                    parent,
                    w - 56.,
                    y,
                    40.,
                    27.,
                    "×",
                    Action::Paving(PavingEdit::LayerRemove(i)),
                    false,
                );
                paving_number(
                    p,
                    parent,
                    w,
                    y + 30.,
                    "Layer",
                    PavingField::Layer(i),
                    l.thickness_mm,
                    10.,
                );
            }
            p.button(
                parent,
                14.,
                368.,
                50.,
                30.,
                "‹",
                Action::PavingLayerScroll(-3),
                false,
            );
            p.button(
                parent,
                68.,
                368.,
                w - 136.,
                30.,
                "Add layer",
                Action::Paving(PavingEdit::LayerAdd),
                false,
            );
            p.button(
                parent,
                w - 64.,
                368.,
                50.,
                30.,
                "›",
                Action::PavingLayerScroll(3),
                false,
            );
            label(p, parent, w, 406., "Illustrative assembly | not engineered");
            full(p, parent, w, 430., "Open concept outline", Action::GoSource);
        }
    }
}
fn plan_inspector(p: &mut Painter, parent: Entity, e: &Editor, s: &State, w: f32, _h: f32) {
    let space = e.doc.active;
    let m = &e.doc.model;
    p.text(
        parent,
        14.,
        12.,
        w - 28.,
        30.,
        if space == Space::Concept {
            "Design intention"
        } else {
            "Developed object"
        },
        20.,
        LIGHT,
    );
    if let Some(edit) = &s.editing
        && let TextKind::PavingNumber(_, field) = edit.kind
    {
        label(p, parent, w, 52., field.label());
        let box_ = p.panel(parent, bounds(14., 82., w - 28., 64.), BG, true);
        p.text(
            box_,
            10.,
            14.,
            w - 48.,
            43.,
            if edit.select_all {
                format!("[selected] {}", edit.buffer)
            } else {
                format!("{}_", edit.buffer)
            },
            22.,
            LIGHT,
        );
        p.button(
            parent,
            14.,
            158.,
            (w - 34.) / 2.,
            34.,
            "Apply",
            Action::ApplyText,
            true,
        );
        p.button(
            parent,
            20. + (w - 34.) / 2.,
            158.,
            (w - 34.) / 2.,
            34.,
            "Cancel",
            Action::CancelText,
            false,
        );
        label(p, parent, w, 204., "mm, cm or m | Enter to apply");
        return;
    }
    let item = s
        .choice_record(space)
        .and_then(|id| m.record(id).map(|a| (id, a)));
    if let Some((_id, a)) = item {
        match a {
            Artifact::Symbol { symbol } => {
                p.text(
                    parent,
                    14.,
                    48.,
                    w - 28.,
                    34.,
                    symbol.label.clone(),
                    24.,
                    LIGHT,
                );
                label(p, parent, w, 90., "Approximate canopy / envelope");
                p.text(
                    parent,
                    14.,
                    117.,
                    w - 116.,
                    27.,
                    format!("{:.1} m", symbol.diameter_m),
                    20.,
                    LIGHT,
                );
                if space == Space::Concept {
                    p.button(
                        parent,
                        w - 98.,
                        112.,
                        38.,
                        33.,
                        "-",
                        Action::Resize(-0.5),
                        false,
                    );
                    p.button(
                        parent,
                        w - 54.,
                        112.,
                        38.,
                        33.,
                        "+",
                        Action::Resize(0.5),
                        false,
                    );
                }
                p.text(
                    parent,
                    14.,
                    160.,
                    w - 28.,
                    62.,
                    "A symbol is an idea, not a nursery specification. Develop it only when ready.",
                    14.,
                    MUTE,
                );
                if let Some(note) = symbol.note {
                    label(
                        p,
                        parent,
                        w,
                        234.,
                        format!("Idea: {}", visual::note_title(m, note)),
                    );
                    full(p, parent, w, 258., "Open idea", Action::GoNote(note));
                }
                if symbol.kind != ConceptKind::Shrub {
                    full(p, parent, w, 310., "Develop as birch", Action::DetailBirch);
                } else {
                    label(p, parent, w, 310., "Shrub catalog is a later slice");
                }
            }
            Artifact::Plant { plant } => {
                p.text(
                    parent,
                    14.,
                    48.,
                    w - 28.,
                    35.,
                    plant.species.clone(),
                    22.,
                    LIGHT,
                );
                label(p, parent, w, 87., "Independent planting instance");
                label(
                    p,
                    parent,
                    w,
                    109.,
                    if !super::detail_scene::model_resolved(plant) {
                        "Model unavailable | schematic bounds"
                    } else if s.detail_3d {
                        "Grove birch | live design size"
                    } else {
                        "Grove birch | switch to 3D preview"
                    },
                );
                adjust_row(
                    p,
                    parent,
                    w,
                    141.,
                    "Planting H",
                    format!("{:.1} m", plant.planting_height_m),
                    PlantField::PlantingHeight,
                    0.5,
                );
                adjust_row(
                    p,
                    parent,
                    w,
                    176.,
                    "Planting W",
                    format!("{:.1} m", plant.planting_crown_m),
                    PlantField::PlantingCrown,
                    0.2,
                );
                adjust_row(
                    p,
                    parent,
                    w,
                    211.,
                    "Mature H",
                    format!("{:.1} m", plant.mature_height_m),
                    PlantField::MatureHeight,
                    1.,
                );
                adjust_row(
                    p,
                    parent,
                    w,
                    246.,
                    "Mature W",
                    format!("{:.1} m", plant.mature_crown_m),
                    PlantField::MatureCrown,
                    0.5,
                );
                adjust_row(
                    p,
                    parent,
                    w,
                    281.,
                    "Growth",
                    format!("{} y", plant.growth_years),
                    PlantField::Growth,
                    1.,
                );
                p.text(
                    parent,
                    14.,
                    328.,
                    w - 28.,
                    54.,
                    plant.specification.clone(),
                    13.,
                    MUTE,
                );
                full(p, parent, w, 390., "Open concept source", Action::GoSource);
                full(p, parent, w, 430., "Add another birch", Action::DetailBirch);
            }
            Artifact::Surface { surface } => {
                p.text(
                    parent,
                    14.,
                    48.,
                    w - 28.,
                    45.,
                    surface.label.clone(),
                    22.,
                    LIGHT,
                );
                let area = m
                    .get(surface.boundary)
                    .and_then(|x| x.shape.area())
                    .unwrap_or_default();
                label(
                    p,
                    parent,
                    w,
                    102.,
                    format!("Freeform outline  |  {:.2} m2", area),
                );
                p.text(
                    parent,
                    14.,
                    132.,
                    w - 28.,
                    78.,
                    "Choose a sketch look and generative texture. Exact material and construction belong to Detail.",
                    15.,
                    MUTE,
                );
                if space == Space::Concept {
                    for (i, (name, t)) in [
                        ("Sand", [165, 150, 115]),
                        ("Moss", [80, 135, 86]),
                        ("Stone", [155, 166, 171]),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        p.button(
                            parent,
                            14. + i as f32 * ((w - 28.) / 3.),
                            225.,
                            (w - 34.) / 3.,
                            32.,
                            name,
                            Action::Tint(t),
                            surface.tint == t,
                        );
                    }
                }
                if space == Space::Concept {
                    label(p, parent, w, 270., "Concept pattern (visual only)");
                    for (i, pattern) in Pattern::ALL.into_iter().enumerate() {
                        p.button(
                            parent,
                            14. + i as f32 * ((w - 28.) / 4.),
                            292.,
                            (w - 44.) / 4.,
                            32.,
                            pattern.label(),
                            Action::SurfacePattern(pattern),
                            pattern == Pattern::from_key(surface.texture_ref.as_deref()),
                        );
                    }
                }
                full(p, parent, w, 340., "Develop paving", Action::DetailPaving);
            }
            Artifact::Paving { paving } => paving_inspector(p, parent, s, w, paving),
            _ => {}
        }
    } else if let Some(Selection::Geometry(id)) = s.selected(space) {
        let text = m.get(id).map_or("Sketch".into(), |x| match &x.shape {
            Shape::Point { at } => format!("Point\nX {:.3} m\nY {:.3} m", at.x, at.y),
            Shape::Polygon { .. } => format!("Area {:.3} m2", x.shape.area().unwrap_or_default()),
            Shape::Polyline { vertices } => format!("Sketch line • {} vertices", vertices.len()),
            Shape::Arc { radius, .. } => format!("Arc radius {:.3} m", radius),
        });
        p.text(parent, 14., 50., w - 28., 96., text, 19., LIGHT);
        if let Some((concept, note)) = m.records().iter().find_map(|(r, a)| {
            if let Artifact::Concept { note, geometry } = a
                && *geometry == id
            {
                Some((*r, *note))
            } else {
                None
            }
        }) {
            label(
                p,
                parent,
                w,
                155.,
                format!("Idea: {}", visual::note_title(m, note)),
            );
            full(p, parent, w, 181., "Open idea", Action::GoNote(note));
            if let Some(material) = m.records().iter().rev().find_map(|(_, a)| {
                if let Artifact::Detail {
                    concept: c,
                    material,
                } = a
                    && *c == concept
                {
                    Some(material)
                } else {
                    None
                }
            }) {
                label(p, parent, w, 230., format!("Material: {material}"));
            }
        }
        p.text(parent,14.,275.,w-28.,82.,"Existing linked geometry remains editable. For numerical CAD, the separate precision workspace reads the same project.",14.,MUTE);
    } else {
        p.text(parent,14.,55.,w-28.,160.,if space==Space::Concept{"Place a tree or draw an area directly on the site. Select and drag any intention; decide how to build it later."}else{"Choose a concept symbol or a developed object. Add one specified plant or surface explicitly; the original idea stays intact."},17.,MUTE);
        if space == Space::Concept
            && let Some(note) = s.note(m)
        {
            label(
                p,
                parent,
                w,
                218.,
                format!("Working idea: {}", visual::note_title(m, note)),
            );
        }
    }
}

/// Native scene viewport. Image is aspect-fit to its fixed render target, never stretched.
fn draw_detail_preview(
    p: &mut Painter,
    parent: Entity,
    e: &Editor,
    s: &State,
    size: Vec2,
    image: Handle<Image>,
) {
    let viewport = visual::detail_image_rect(size);
    let width = viewport.width();
    let height = viewport.height();
    let x = viewport.min.x;
    p.cmd.spawn((
        ChildOf(parent),
        rect(x, 0., width, height),
        ImageNode::new(image),
    ));
    let badge = p.panel(
        parent,
        bounds(10., 7., (size.x - 20.).min(480.), 30.),
        Color::srgba(0.055, 0.085, 0.085, 0.90),
        true,
    );
    p.text(
        badge,
        8.,
        6.,
        (size.x - 36.).min(460.),
        24.,
        "3D DETAIL  /  drag objects  ·  right-drag orbit  ·  wheel zoom",
        13.,
        LIGHT,
    );
    let y = size.y - 58.;
    p.block(parent, 0., y - 6., size.x, 66., PANEL);
    let selected = e
        .doc
        .model
        .record(s.choice_record(Space::Detail).unwrap_or_default());
    let heading = match selected {
        Some(Artifact::Plant { plant }) => format!(
            "{} | growth preview: {:.0} years",
            plant.species,
            plant.growth_years as f32 * s.detail_age
        ),
        Some(Artifact::Paving { paving }) => {
            let total =
                paving.thickness_mm + paving.layers.iter().map(|l| l.thickness_mm).sum::<f64>();
            let area = e
                .doc
                .model
                .get(paving.boundary)
                .and_then(|b| b.shape.area())
                .unwrap_or_default();
            format!(
                "{} | {:.2} m² · total assembly {:.1} mm",
                paving.material, area, total
            )
        }
        _ => "Select a developed tree or surface directly in 3D".into(),
    };
    p.text(parent, 12., y, size.x - 24., 20., heading, 13., MUTE);
    if matches!(selected, Some(Artifact::Paving { .. })) {
        p.button(
            parent,
            12.,
            y + 20.,
            136.,
            30.,
            "Surface",
            Action::PavingPage(PavingPage::Surface),
            s.paving_page == PavingPage::Surface,
        );
        p.button(
            parent,
            154.,
            y + 20.,
            136.,
            30.,
            "Assembly",
            Action::PavingPage(PavingPage::Assembly),
            s.paving_page == PavingPage::Assembly,
        );
        return;
    }
    if !matches!(selected, Some(Artifact::Plant { .. })) {
        return;
    }
    let w = ((size.x - 40.) / 5.).min(150.);
    for (i, (name, age)) in [
        ("Planting", 0.),
        ("25%", 0.25),
        ("50%", 0.5),
        ("75%", 0.75),
        ("Mature", 1.),
    ]
    .into_iter()
    .enumerate()
    {
        p.button(
            parent,
            12. + i as f32 * (w + 3.),
            y + 20.,
            w,
            30.,
            name,
            Action::DetailAge(age),
            (s.detail_age - age).abs() < 0.001,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    mut commands: Commands,
    e: Res<Editor>,
    mut state: ResMut<State>,
    font: Res<StudioFont>,
    detail_image: Res<DetailImage>,
    window: Option<Single<&Window, With<PrimaryWindow>>>,
    camera: Single<Entity, With<Camera2d>>,
    old: Query<Entity, With<WorkspaceRoot>>,
    mut previous: Local<Option<RenderKey>>,
) {
    let size = window.map_or(Vec2::new(1280., 800.), |w| Vec2::new(w.width(), w.height()));
    let layout = Layout::new(size);
    if !state.views[e.doc.active as usize].initialized {
        state.fit(&e.doc.model, e.doc.active, layout.canvas.size());
    }
    let mut render_state = state.clone();
    // Orbit/distance belong to the offscreen camera; keep the UI tree stable during drag.
    render_state.detail_orbit = Vec2::ZERO;
    render_state.detail_distance = 0.;
    render_state.detail_preview_world = None;
    render_state.detail_focus_epoch = 0;
    let key = RenderKey {
        state: render_state,
        space: e.doc.active,
        revision: e.doc.model.revision(),
        status: e.status.clone(),
        size,
    };
    if previous.as_ref() == Some(&key) {
        return;
    }
    *previous = Some(key);
    for root in &old {
        commands.entity(root).despawn();
    }
    let root = commands
        .spawn((
            WorkspaceRoot,
            UiTargetCamera(*camera),
            Node {
                width: px(size.x),
                height: px(size.y),
                position_type: PositionType::Absolute,
                ..default()
            },
            BackgroundColor(BG),
        ))
        .id();
    let mut p = Painter {
        cmd: &mut commands,
        font: font.0.clone(),
    };
    header(&mut p, root, &e, &state, size);
    let canvas = p.panel(root, layout.canvas, Color::srgb(0.045, 0.075, 0.073), true);
    let inspector = p.panel(root, layout.inspector, PANEL, true);
    if e.doc.active == Space::Vision {
        draw_vision(&mut p, canvas, &e, &state, layout.canvas.size());
        vision_inspector(
            &mut p,
            inspector,
            &e,
            &state,
            layout.inspector.width(),
            layout.inspector.height(),
        );
    } else {
        if e.doc.active == Space::Detail && state.detail_3d {
            draw_detail_preview(
                &mut p,
                canvas,
                &e,
                &state,
                layout.canvas.size(),
                detail_image.0.clone(),
            );
        } else {
            draw_plan(&mut p, canvas, &e, &state, layout.canvas.size());
        }
        plan_inspector(
            &mut p,
            inspector,
            &e,
            &state,
            layout.inspector.width(),
            layout.inspector.height(),
        );
    }
    p.block(root, 0., size.y - 35., size.x, 35., PANEL);
    p.text(
        root,
        16.,
        size.y - 27.,
        size.x * 0.68,
        26.,
        e.status.clone(),
        14.,
        LIGHT,
    );
    p.text(
        root,
        size.x * 0.70,
        size.y - 28.,
        size.x * 0.29,
        25.,
        format!(
            "{} | rev {}{}",
            e.path.file_name().unwrap_or_default().to_string_lossy(),
            e.doc.model.revision(),
            if e.doc.model.revision() != state.saved_revision {
                " *"
            } else {
                ""
            }
        ),
        13.,
        MUTE,
    );
}
