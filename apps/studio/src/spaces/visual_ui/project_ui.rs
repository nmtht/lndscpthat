//! First-run lifecycle and actual file operations, deliberately independent of
//! the project's three authored workspaces.
use super::*;
use crate::spaces::project_session::{Action as P, Modal, Purpose};
fn act(a: P) -> Action {
    Action::Project(a)
}
fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_owned()
    } else {
        format!(
            "{}…",
            s.chars().take(n.saturating_sub(1)).collect::<String>()
        )
    }
}
fn path_name(p: &std::path::Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .trim_end_matches(".lndscp.json")
        .trim_end_matches(".json")
        .to_owned()
}
pub(super) fn home(p: &mut Painter, root: Entity, e: &Editor, s: &State, size: Vec2) {
    p.block(root, 0., 0., size.x, size.y, BG);
    let w = size.x.min(860.) - 56.;
    let x = (size.x - w) * 0.5;
    p.text(root, x, 54., w, 48., "landscapethat!", 38., LIGHT);
    p.text(
        root,
        x,
        110.,
        w,
        34.,
        "Создайте участок или продолжите свой проект",
        19.,
        MUTE,
    );
    let cw = (w - 16.) * 0.5;
    for (i, (title, caption, a)) in [
        ("Новый проект", "Пустой участок · начать с ДНК", P::New),
        (
            "Открыть проект",
            "Выбрать существующий файл .lndscp.json",
            P::Open,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let cx = x + i as f32 * (cw + 16.);
        let card = p.panel(root, bounds(cx, 164., cw, 142.), PANEL, true);
        p.text(card, 18., 16., cw - 36., 34., title, 22., LIGHT);
        p.text(card, 18., 55., cw - 36., 44., caption, 13., MUTE);
        p.button(
            card,
            18.,
            103.,
            cw - 36.,
            30.,
            if i == 0 {
                "Создать"
            } else {
                "Открыть…"
            },
            act(a),
            i == 0,
        );
    }
    p.button(
        root,
        x,
        319.,
        cw,
        36.,
        "Студия ассетов",
        Action::AssetStudio(crate::spaces::visual::asset_studio::Edit::Open),
        false,
    );
    p.button(
        root,
        x + cw + 16.,
        319.,
        cw,
        36.,
        "Открыть полный комплект…",
        act(P::OpenBundle),
        false,
    );
    p.text(root, x, 375., w, 34., "Недавние проекты", 19., LIGHT);
    if s.session.recents.is_empty() {
        p.text(
            root,
            x,
            418.,
            w,
            52.,
            "Здесь появятся проекты после первого сохранения или открытия.",
            14.,
            MUTE,
        );
    }
    let max = ((size.y - 459.) / 58.).floor().max(1.) as usize;
    for (i, path) in s.session.recents.iter().take(max.min(8)).enumerate() {
        let y = 410. + i as f32 * 58.;
        let row = p.panel(root, bounds(x, y, w, 50.), PANEL, true);
        p.text(
            row,
            16.,
            4.,
            w - 148.,
            22.,
            truncate(&path_name(path), 52),
            16.,
            LIGHT,
        );
        p.text(
            row,
            16.,
            27.,
            w - 148.,
            19.,
            truncate(&path.to_string_lossy(), 82),
            11.5,
            MUTE,
        );
        p.button(
            row,
            w - 121.,
            8.,
            105.,
            34.,
            "Открыть",
            act(P::Recent(i)),
            false,
        );
    }
    p.text(root, x, size.y - 44., w, 36., e.status.clone(), 13., MUTE);
}
pub(super) fn modal(p: &mut Painter, root: Entity, e: &Editor, s: &State, size: Vec2) {
    if matches!(s.session.modal, Modal::None) {
        return;
    }
    // The actual modal is an independent z-layer. The input router only
    // accepts actions allowed by the current modal, never underlying tools.
    let overlay = p.panel(
        root,
        bounds(0., 0., size.x, size.y),
        Color::srgba(0., 0., 0., 0.78),
        true,
    );
    p.cmd.entity(overlay).insert(GlobalZIndex(1000));
    let (w, h): (f32, f32) = match s.session.modal {
        Modal::Menu => (520., 528.),
        Modal::Path { .. } => (720., 276.),
        Modal::Dirty(_) => (600., 246.),
        Modal::Migration { .. } => (740., 355.),
        Modal::Overwrite { .. } => (620., 246.),
        Modal::BundleBusy { .. } => (620., 190.),
        Modal::None => unreachable!(),
    };
    let w = w.min(size.x - 40.);
    let x = (size.x - w) * 0.5;
    let y = (size.y - h) * 0.46;
    let panel = p.panel(
        overlay,
        bounds(x, y, w, h),
        Color::srgb(0.09, 0.09, 0.09),
        true,
    );
    if !matches!(s.session.modal, Modal::BundleBusy { .. }) {
        p.button(panel, w - 48., 10., 34., 32., "×", act(P::Cancel), false);
    }
    match &s.session.modal {
        Modal::Menu => {
            p.text(panel, 22., 12., w - 90., 38., "Файл проекта", 23., LIGHT);
            let mut list = vec![
                ("Новый проект", "Ctrl/⌘ N", P::New),
                ("Открыть…", "Ctrl/⌘ O", P::Open),
                ("Открыть полный комплект…", ".ltp", P::OpenBundle),
                ("Сохранить", "Ctrl/⌘ S", P::Save),
                ("Сохранить как…", "Ctrl/⌘ ⇧ S", P::SaveAs),
                ("Перечитать с диска", "Текущий файл", P::Reload),
                ("На главный экран", "Недавние проекты", P::Home),
                ("Закрыть приложение", "", P::Close),
            ];
            if e.doc.model.living_view().is_none() {
                let label = if e.doc.model.geometry_v2_view().is_none() {
                    "Создать копию Geometry 2.0"
                } else if e.doc.model.composition_view().is_none() {
                    "Создать копию Композиция 3D"
                } else if e.doc.model.asset_catalog_view().is_none() {
                    "Создать копию Студия ассетов"
                } else if e.doc.model.detail_view().is_none() {
                    "Создать копию Детализация 3D"
                } else {
                    "Создать копию Озеленение и свет"
                };
                list.insert(5, (label, "Новый формат", P::Migrate));
            }
            if e.doc.model.asset_catalog_view().is_some() {
                list.insert(5, ("Экспорт полного комплекта…", ".ltp", P::ExportBundle));
            }
            for (i, (name, shortcut, action)) in list.into_iter().enumerate() {
                let y = 65. + i as f32 * 46.;
                p.button(
                    panel,
                    20.,
                    y,
                    w - 40.,
                    39.,
                    &format!("{name}     {shortcut}"),
                    act(action),
                    action == P::Save && s.dirty(e),
                );
            }
        }
        Modal::Dirty(after) => {
            p.text(
                panel,
                22.,
                14.,
                w - 90.,
                38.,
                "Сохранить изменения?",
                23.,
                LIGHT,
            );
            let next = match after {
                crate::spaces::project_session::After::New => "созданием нового проекта",
                crate::spaces::project_session::After::Open
                | crate::spaces::project_session::After::OpenBundle
                | crate::spaces::project_session::After::Recent(_) => "открытием другого проекта",
                crate::spaces::project_session::After::Home => "выходом на главный экран",
                crate::spaces::project_session::After::Reload => "перечитыванием с диска",
                crate::spaces::project_session::After::Close => "закрытием приложения",
            };
            p.text(
                panel,
                22.,
                65.,
                w - 44.,
                64.,
                format!("В текущем проекте есть несохранённые изменения. Сохранить перед {next}?"),
                16.,
                LIGHT,
            );
            let col = (w - 58.) / 3.;
            p.button(panel, 20., 151., col, 44., "Отмена", act(P::Cancel), false);
            p.button(
                panel,
                29. + col,
                151.,
                col,
                44.,
                "Не сохранять",
                act(P::Discard),
                false,
            );
            p.button(
                panel,
                38. + 2. * col,
                151.,
                col,
                44.,
                "Сохранить",
                act(P::SaveThen),
                true,
            );
        }
        Modal::Migration {
            kind,
            summary,
            source_digest,
        } => {
            p.text(
                panel,
                22.,
                14.,
                w - 90.,
                38.,
                format!("Копия {}", kind.title()),
                23.,
                LIGHT,
            );
            p.text(panel, 22., 58., w - 44., 50., "Исходный файл останется неизменным; потребуется новое имя. Существующая геометрия и записи сохраняются.", 15., LIGHT);
            p.text(panel, 22., 112., w - 44., 126., summary.clone(), 14., LIGHT);
            p.text(
                panel,
                22.,
                243.,
                w - 44.,
                38.,
                format!("SHA-256 исходника: {source_digest}"),
                11.,
                MUTE,
            );
            let bw = (w - 56.) * 0.5;
            p.button(panel, 22., 290., bw, 44., "Отмена", act(P::Cancel), false);
            p.button(
                panel,
                34. + bw,
                290.,
                bw,
                44.,
                "Выбрать новый файл…",
                act(P::ConfirmMigration),
                true,
            );
        }
        Modal::Path {
            purpose,
            text,
            select_all,
            browsing,
        } => {
            let opening = matches!(*purpose, Purpose::Open | Purpose::BundleSource);
            let exclusive = matches!(
                *purpose,
                Purpose::Migrate | Purpose::BundleExport | Purpose::BundleDestination
            );
            p.text(
                panel,
                22.,
                12.,
                w - 90.,
                38.,
                match purpose {
                    Purpose::Open => "Открыть проект",
                    Purpose::Migrate => "Сохранить новую копию проекта",
                    Purpose::BundleSource => "Открыть полный комплект .ltp",
                    Purpose::BundleDestination => "Восстановить в новый проект",
                    Purpose::BundleExport => "Сохранить полный комплект .ltp",
                    Purpose::Save(_) => "Сохранить проект как",
                },
                23.,
                LIGHT,
            );
            p.text(
                panel,
                22.,
                59.,
                w - 44.,
                34.,
                if *browsing {
                    "Открывается системное окно выбора файла…"
                } else if exclusive {
                    "Укажите новый файл. Перезапись любого существующего файла запрещена."
                } else {
                    "Выберите файл или введите полный путь вручную"
                },
                15.,
                MUTE,
            );
            let input = p.panel(
                panel,
                bounds(22., 104., w - 44., 54.),
                Color::srgb(0.02, 0.02, 0.02),
                true,
            );
            if *select_all && !text.is_empty() {
                p.block(input, 7., 7., w - 58., 39., Color::srgb(0.30, 0.30, 0.30));
            }
            let shown = if text.is_empty() {
                if matches!(*purpose, Purpose::BundleSource | Purpose::BundleExport) {
                    "C:/Проекты/Участок.ltp   или   /…/Участок.ltp".to_owned()
                } else {
                    "C:/Проекты/Участок.lndscp.json   или   /…/Участок.lndscp.json".to_owned()
                }
            } else {
                let n = ((w - 66.) / 7.5) as usize;
                if text.chars().count() > n {
                    format!(
                        "…{}",
                        text.chars()
                            .rev()
                            .take(n.saturating_sub(1))
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                            .collect::<String>()
                    )
                } else {
                    text.clone()
                }
            };
            p.text(
                input,
                12.,
                13.,
                w - 68.,
                34.,
                shown,
                14.5,
                if text.is_empty() { MUTE } else { LIGHT },
            );
            p.text(
                panel,
                23.,
                169.,
                w - 44.,
                27.,
                if *browsing {
                    "Закройте системный диалог, чтобы продолжить."
                } else {
                    "Ctrl/⌘ A — выделить путь · Ctrl/⌘ V — вставить · Enter — подтвердить"
                },
                12.,
                MUTE,
            );
            let bw = (w - 64.) / 3.;
            p.button(panel, 22., 207., bw, 43., "Отмена", act(P::Cancel), false);
            if !browsing {
                p.button(
                    panel,
                    32. + bw,
                    207.,
                    bw,
                    43.,
                    "Выбрать файл…",
                    act(P::Browse),
                    false,
                );
                p.button(
                    panel,
                    42. + 2. * bw,
                    207.,
                    bw,
                    43.,
                    if opening {
                        "Открыть"
                    } else {
                        "Сохранить"
                    },
                    act(P::SubmitPath),
                    true,
                );
            }
        }
        Modal::Overwrite { path, .. } => {
            p.text(panel, 22., 14., w - 90., 40., "Заменить файл?", 23., LIGHT);
            p.text(
                panel,
                22.,
                65.,
                w - 44.,
                75.,
                format!(
                    "Файл существует или изменился на диске. Явно подтвердите замену:\n{}",
                    truncate(&path.to_string_lossy(), 118)
                ),
                15.,
                LIGHT,
            );
            p.button(
                panel,
                22.,
                166.,
                (w - 56.) / 2.,
                44.,
                "Отмена",
                act(P::Cancel),
                false,
            );
            p.button(
                panel,
                w / 2. + 6.,
                166.,
                (w - 56.) / 2.,
                44.,
                "Заменить",
                act(P::Overwrite),
                true,
            );
        }
        Modal::BundleBusy { label } => {
            p.text(
                panel,
                22.,
                20.,
                w - 44.,
                42.,
                "Полный комплект проекта",
                22.,
                LIGHT,
            );
            p.text(panel, 22., 74., w - 44., 64., label.clone(), 16., LIGHT);
            p.text(
                panel,
                22.,
                144.,
                w - 44.,
                28.,
                "Дождитесь проверки · исходный файл не заменяется",
                13.,
                MUTE,
            );
        }
        Modal::None => {}
    }
}
