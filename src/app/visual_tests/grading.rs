//! Вкладка Color: коррекция с кругами в покое, в деле и в низком окне.
use super::{Evidence, evidence, harness_with, selected_video, settle};
use crate::{
    app::EditorApp,
    editor::EditorCommand,
    model::{
        creative::{EffectKind, EffectPlacement, FolderContent, FolderEdit, FolderOrder},
        effect_name::EffectName,
        fixtures::FixtureId,
        ids::ClipId,
        mask::{MaskOwner, MaskShape, MaskTemplate},
        project::{LinkPolicy, MaskEdit},
        time::Time,
    },
    state::scopes::PictureReading,
    test_support::knob,
    workspace::scopes::Measured,
};
use effect_catalog::built_in;
use egui::{Vec2, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable as _};
use media_engine::color_range::ColorRange;
use property::{Curve, CurveEnds, Grid, KnobValue};

const DARK: &str = "version = 2\ntheme = \"dark\"\n";
const LIGHT: &str = "version = 2\ntheme = \"light\"\n";

/// Тёплые света, холодные тени — самый частый вид коррекции.
fn warm_lights() -> EffectKind {
    let effect = built_in::effect(knob("correction")).expect("коррекция встроена");
    let values = [
        ("exposure", KnobValue::Number(0.4)),
        ("saturation", KnobValue::Number(12.0)),
        ("shadows", KnobValue::Vector3([0.3, -0.2, -0.3])),
        ("highlights", KnobValue::Vector3([-0.25, 0.2, 0.5])),
    ];
    let start = EffectKind::from(effect);
    values.iter().fold(start, |kind, (name, value)| {
        kind.with_value(knob(name), value)
            .expect("такая ручка есть")
    })
}

pub(super) fn gallery(mode: Evidence) {
    let tall = Vec2::new(1360.0, 1100.0);
    let low = Vec2::new(1280.0, 640.0);
    for (name, theme, size) in [
        ("wheels", DARK, tall),
        ("light-wheels", LIGHT, tall),
        ("wheels-low-window", DARK, low),
    ] {
        let mut ui = harness_with(FixtureId::Demo, size, theme);
        let clip = selected_video(&mut ui);
        let correct = EditorCommand::AddClipEffect {
            clip,
            kind: warm_lights(),
            placement: EffectPlacement::Last,
        };
        ui.state_mut().controller.apply(correct).unwrap();
        settle(&mut ui);
        open_color_tab(&mut ui);
        evidence(&mut ui, name, mode);
    }
}

/// Остальные инструменты той же коррекции, каждый на своей вкладке.
pub(super) fn tools(mode: Evidence) {
    let curve = |points: &[[f32; 2]]| {
        KnobValue::Curve(Curve::new(points.to_vec()).expect("точки по порядку"))
    };
    let blues_to_teal = [
        [0.0, 0.0],
        [0.333, 0.0],
        [0.55, -0.35],
        [0.667, -0.6],
        [0.833, 0.0],
    ];
    let around = Curve::with_ends(blues_to_teal.to_vec(), CurveEnds::Joined);
    let mut shifts = vec![[0.0; 2]; 36];
    (shifts[16], shifts[17], shifts[28]) = ([-0.12, 0.1], [-0.08, 0.05], [-0.15, 0.12]);
    let values = [
        (
            "master",
            curve(&[[0.0, 0.02], [0.25, 0.18], [0.7, 0.8], [1.0, 0.98]]),
        ),
        ("blue", curve(&[[0.0, 0.06], [0.5, 0.48], [1.0, 0.92]])),
        (
            "hue-turn",
            KnobValue::Curve(around.expect("точки по порядку")),
        ),
        ("range-skin", KnobValue::Vector4([0.09, -0.1, 0.25, 0.15])),
        (
            "warper",
            KnobValue::Grid(Grid::new([12, 3], shifts).expect("36 узлов")),
        ),
    ];
    let set = |kind: EffectKind, (name, value): &(&str, KnobValue)| {
        kind.with_value(knob(name), value)
            .expect("такая ручка есть")
    };
    let kind = values.iter().fold(warm_lights(), set);
    let mut ui = harness_with(FixtureId::Demo, Vec2::new(1360.0, 1100.0), DARK);
    let clip = selected_video(&mut ui);
    let correct = EditorCommand::AddClipEffect {
        clip,
        kind,
        placement: EffectPlacement::Last,
    };
    ui.state_mut().controller.apply(correct).unwrap();
    settle(&mut ui);
    open_color_tab(&mut ui);
    for (page, name) in [
        ("Curves", "color-curves"),
        ("Hue", "color-hue"),
        ("Ranges", "color-ranges"),
        ("Warper", "color-warper"),
    ] {
        click_low(&ui, page);
        settle(&mut ui);
        if page == "Ranges" {
            click_low(&ui, "Skin");
        }
        ui.remove_cursor();
        settle(&mut ui);
        evidence(&mut ui, name, mode);
    }
}

/// Вкладка или кружок: у графика имя может быть то же, но он выше.
fn click_low(ui: &Harness<'_, EditorApp>, label: &str) {
    let found = ui.get_all_by_role_and_label(Role::Button, label);
    found
        .min_by(|a, b| a.rect().height().total_cmp(&b.rect().height()))
        .expect("такая кнопка есть")
        .click();
}

/// Кривая, сетка и градиент. Ручки видны у той правки, которую добавили последней.
pub(super) fn shapes(mode: Evidence) {
    let mut ui = harness_with(FixtureId::Demo, Vec2::new(1360.0, 1100.0), DARK);
    selected_video(&mut ui);
    for (effect, name) in [
        ("curves", "curve-knobs"),
        ("warp", "mesh-knobs"),
        ("gradient_map", "gradient-knobs"),
    ] {
        let effect = built_in::effect(knob(effect)).expect("такой эффект встроен");
        ui.state_mut()
            .add_effect_to_selection(EffectKind::from(effect));
        settle(&mut ui);
        ui.state_mut().wait_for_effect_trials();
        ui.remove_cursor();
        settle(&mut ui);
        evidence(&mut ui, name, mode);
    }
}

/// Папка с двумя правками рядом, правка с маской и выключенная правка.
pub(super) fn folders(mode: Evidence) {
    for (theme, name) in [(DARK, "effect-folders"), (LIGHT, "light-effect-folders")] {
        let mut ui = harness_with(FixtureId::Demo, Vec2::new(1360.0, 900.0), theme);
        let clip = selected_video(&mut ui);
        for effect in ["correction", "correction", "gaussian_blur", "vignette"] {
            let effect = built_in::effect(knob(effect)).expect("такой эффект встроен");
            ui.state_mut()
                .add_effect_to_selection(EffectKind::from(effect));
        }
        group_skin_and_sky(ui.state_mut(), clip);
        settle(&mut ui);
        ui.state_mut().wait_for_effect_trials();
        ui.remove_cursor();
        settle(&mut ui);
        evidence(&mut ui, name, mode);
    }
}

fn group_skin_and_sky(app: &mut EditorApp, clip: ClipId) {
    let stack = |app: &EditorApp| app.document().clip(clip).unwrap().effects().clone();
    let effects: Vec<_> = stack(app).instances().iter().map(|it| it.id()).collect();
    let [skin, sky, blur, vignette] = effects[..] else {
        panic!("на клипе четыре правки");
    };
    let content = FolderContent::Existing(skin);
    let mut commands = vec![EditorCommand::AddEffectFolder { clip, content }];
    for (effect, name) in [(skin, "Skin"), (sky, "Sky")] {
        let name = EffectName::new(name);
        commands.push(EditorCommand::RenameClipEffect { clip, effect, name });
    }
    commands.push(EditorCommand::SetClipEffectEnabled {
        clip,
        effect: vignette,
        enabled: false,
    });
    let owner = MaskOwner::Effect(blur);
    let template = MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0));
    commands.push(EditorCommand::EditClipMask {
        clip,
        edit: MaskEdit::Add { owner, template },
    });
    for command in commands {
        app.controller.apply(command).unwrap();
    }
    let folder = stack(app).folders()[0].id;
    let into = EditorCommand::MoveClipEffect {
        clip,
        effect: sky,
        placement: EffectPlacement::LastIn(folder),
    };
    app.controller.apply(into).unwrap();
    let edit = FolderEdit::Order(FolderOrder::SideBySide);
    let side_by_side = EditorCommand::EditEffectFolder { clip, folder, edit };
    app.controller.apply(side_by_side).unwrap();
}

/// Несколько выделенных клипов: общая коррекция открыта, правка одного клипа ждёт щелчка.
pub(super) fn shared(mode: Evidence) {
    let mut ui = harness_with(FixtureId::Demo, Vec2::new(1360.0, 1100.0), DARK);
    let first = selected_video(&mut ui);
    let middle = Time::try_from_secs_f64(60.0).expect("минута — обычный момент");
    let app = ui.state_mut();
    let cut = EditorCommand::SplitClips {
        clips: vec![first],
        at: middle,
        links: LinkPolicy::PreserveLinks,
    };
    app.controller.apply(cut).unwrap();
    let document = app.document();
    let source = document.clip(first).and_then(|clip| clip.media_source());
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    let clips: Vec<_> = clips
        .filter(|clip| clip.media_source() == source && clip.accepts_masks())
        .map(|clip| clip.id())
        .collect();
    let vignette = built_in::effect(knob("vignette")).expect("виньетка встроена");
    let vignette = EditorCommand::AddClipEffect {
        clip: clips[0],
        kind: EffectKind::from(vignette),
        placement: EffectPlacement::Last,
    };
    app.controller.apply(vignette).unwrap();
    let kind = warm_lights();
    let correction = EditorCommand::AddSharedEffect {
        clips: clips.clone(),
        kind,
    };
    app.controller.apply(correction).unwrap();
    app.state.set_selection(&clips, false);
    settle(&mut ui);
    open_color_tab(&mut ui);
    evidence(&mut ui, "shared-corrections", mode);
}

/// Коррекция только для кожи: открытая маска по цвету и такое же место на векторскопе.
pub(super) fn color_mask(mode: Evidence) {
    let mut ui = harness_with(FixtureId::Demo, Vec2::new(1360.0, 1100.0), DARK);
    let clip = selected_video(&mut ui);
    let skin = ColorRange {
        hue_degrees: 20.0,
        hue_width: 34.0,
        saturation: [0.12, 0.62],
        ..ColorRange::ANY
    };
    let app = ui.state_mut();
    app.place_effect(clip, warm_lights(), EffectPlacement::Last);
    let mut settings = app.workspace.settings().scopes;
    settings.open = true;
    settings.measured = Measured::BeforeCorrection;
    app.set_scopes(settings, &egui::Context::default());
    app.state.scopes.mask_wish = Some(skin);
    settle(&mut ui);
    ui.state_mut().state.scopes.reading = PictureReading::Range(skin);
    open_color_tab(&mut ui);
    evidence(&mut ui, "color-range-mask", mode);
}

fn open_color_tab(ui: &mut Harness<'_, EditorApp>) {
    let tabs = ui.get_all_by_role_and_label(Role::Button, "Color");
    tabs.max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .expect("вкладка инспектора")
        .click();
    ui.remove_cursor();
    settle(ui);
}
