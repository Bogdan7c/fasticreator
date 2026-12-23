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
        project::MaskEdit,
    },
    test_support::knob,
};
use effect_catalog::{KnobValue, built_in};
use egui::{Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;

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
        let tabs = ui.get_all_by_role_and_label(Role::Button, "Color");
        tabs.max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
            .expect("вкладка инспектора")
            .click();
        ui.remove_cursor();
        settle(&mut ui);
        evidence(&mut ui, name, mode);
    }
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
