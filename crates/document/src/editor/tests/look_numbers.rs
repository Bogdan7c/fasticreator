//! Номера в видах графики: общее во всех видах зовётся одинаково, а своё одного вида не занимает номеров чужого.
use super::looks::Card;
use super::*;
use crate::{
    editor::CompoundEdit,
    model::{
        creative::{EffectKind, EffectPlacement},
        ids::EffectId,
        project::{Clip, LinkPolicy, LookEdit},
    },
    project_file,
};
use effect_catalog::{KnobValues, built_in};
use property::{Id, KnobValue};
use std::collections::HashSet;

/// Плашка разрезана в обоих видах. Во втором у неё есть своё размытие, и стоит оно раньше общей коррекции: номеров
/// разрезу там нужно больше.
struct Cut {
    card: Card,
    light: Id,
    /// Правая половина плашки.
    right: ClipId,
}

fn effect(name: &str) -> EffectKind {
    let effect = built_in::effect(Id::new(name).unwrap()).unwrap();
    EffectKind::Catalog(effect_catalog::Settings::new(std::sync::Arc::clone(effect)))
}

impl Cut {
    fn new() -> Self {
        let (mut card, light) = Card::with_two_looks();
        let plate = card.plate;
        let mut add = |look, name, placement| {
            card.controller.wear_look(look).unwrap();
            let kind = effect(name);
            let command = EditorCommand::AddClipEffect {
                clip: plate,
                kind,
                placement,
            };
            apply_ok(&mut card.controller, command);
        };
        add(None, "correction", EffectPlacement::Last);
        add(Some(light), "gaussian_blur", EffectPlacement::First);
        let split = EditorCommand::SplitClips {
            clips: vec![plate, card.name],
            at: seconds(2.0),
            links: LinkPolicy::PreserveLinks,
        };
        let split = apply_ok(&mut card.controller, split);
        let DocumentChange::ClipsSplit { rights } = split else {
            panic!("{split:?}");
        };
        Self {
            card,
            light,
            right: rights[0],
        }
    }

    /// Эффекты правой половины в виде `look`: что это за эффект и какой у него номер.
    fn effects(&mut self, look: Option<Id>) -> Vec<(Id, EffectId)> {
        self.card.controller.wear_look(look).unwrap();
        let clip = self.card.controller.document().clip(self.right).unwrap();
        let effects = clip.effects().instances().iter();
        effects
            .map(|one| (one.kind().settings().unwrap().effect().id(), one.id()))
            .collect()
    }

    /// Первый вид убрали: содержимым графики стал второй.
    fn drop_the_first_look(&mut self) {
        let compound = self.card.compound;
        let graphic = self.card.controller.document().compound(compound).unwrap();
        let first = LookEdit::Remove(graphic.looks()[0].id());
        let edit = CompoundEdit::Look {
            compound,
            edit: first,
        };
        apply_ok(&mut self.card.controller, EditorCommand::Compound(edit));
    }
}

/// Общая коррекция половины в обоих видах одна и та же: правка основы доходит до второго. Своё размытие не заняло ничьего
/// номера, поэтому графика без первого вида открывается снова.
#[test]
fn a_split_names_the_same_alike_in_every_look() {
    let mut cut = Cut::new();
    let light = Some(cut.light);
    let [base, own] = [None, light].map(|look| cut.effects(look));
    let named = |name: &str, effects: &[(Id, EffectId)]| {
        let mut effects = effects.iter();
        let known = effects.find(|(id, _)| id.as_str() == name);
        known.map(|(_, number)| *number)
    };
    let correction = named("correction", &base).unwrap();
    assert_eq!(named("correction", &own), Some(correction));
    let blur = named("gaussian_blur", &own).unwrap().value();

    let document = cut.card.controller.confirmed_document();
    let clips = document.clips_everywhere();
    let numbers = clips.flat_map(|clip: &Clip| {
        let effects = clip.effects().instances().iter();
        let effects = effects.map(|one| one.id().value());
        effects.chain([clip.id().value()])
    });
    let numbers: HashSet<u64> = numbers.collect();
    assert!(!numbers.contains(&blur), "{blur} занят в основе");

    let exposure = Id::new("exposure").unwrap();
    let values: KnobValues = [(exposure, KnobValue::Number(1.5))].into();
    cut.card.controller.wear_look(None).unwrap();
    let command = EditorCommand::SetClipEffectKnobs {
        clip: cut.right,
        effect: correction,
        values,
    };
    apply_ok(&mut cut.card.controller, command);
    cut.card.controller.wear_look(light).unwrap();
    let clip = cut.card.controller.document().clip(cut.right).unwrap();
    let seen = clip.effects().instance(correction).unwrap();
    let seen = seen.kind().settings().unwrap().value(exposure);
    assert_eq!(seen, Some(&KnobValue::Number(1.5)));

    cut.drop_the_first_look();
    let document = cut.card.controller.confirmed_document();
    let file = project_file::encode(document).unwrap();
    assert!(project_file::decode(&file).unwrap() == *document);
}

/// Прежние сборки давали эффекту вида номер, который в основе носит клип. Такой файл открывается, как и раньше, и первый
/// вид из него теперь можно убрать.
#[test]
fn a_clash_from_an_older_file_is_mended() {
    let mut cut = Cut::new();
    let own = cut.effects(Some(cut.light));
    let (_, blur) = own
        .iter()
        .find(|(id, _)| id.as_str() == "gaussian_blur")
        .unwrap();
    let file = project_file::encode(cut.card.controller.confirmed_document()).unwrap();
    let file = String::from_utf8(file).unwrap();
    let (theirs, ours) = (blur.value(), cut.card.name.value());
    let spoiled = file.replace(&format!("\"id\": {theirs},"), &format!("\"id\": {ours},"));
    assert_ne!(spoiled, file);
    let document = project_file::decode(spoiled.as_bytes()).unwrap();
    cut.card.controller = Viewer::new(document);
    cut.card.enter();
    assert_eq!(cut.effects(Some(cut.light)).len(), 2);

    cut.drop_the_first_look();
    let document = cut.card.controller.confirmed_document();
    let file = project_file::encode(document).unwrap();
    assert!(project_file::decode(&file).unwrap() == *document);
}
