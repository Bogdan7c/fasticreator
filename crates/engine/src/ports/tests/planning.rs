//! Монтаж, который собирают ради планов, пока окна не видно.
use super::*;
use crate::{
    model::project::Place as DocumentPlace,
    music_tests::opened,
    plan::Purpose,
    whole_montage::{Assembly, Show, WholeMontage},
};
use media_engine::{
    stacks::{StackPrint, SurveyedPart},
    timeline::Timeline,
};
use std::sync::atomic::AtomicBool;

/// Ящик падает на пол, а сверху титр: в каждом куске есть и физика, и буквы.
fn falling() -> Project {
    let shape = |name: &str, acts: &str, (width, y): (u32, i32)| {
        json!([
            {"op": "clip.connect", "as": name, "input": {"new": {
                "name": name,
                "content": {"shape": {"kind": "rectangle", "values": {"width": width, "height": 100}}},
                "timeline": {"start": "0s", "end": "7s"},
                "look": {"position_y": y}}}},
            {"op": "physics.add", "input": {"clip": {"$created": name}, "physics": {"values": {"acts": acts}}}},
        ])
    };
    let title = json!([{"op": "clip.connect", "as": "title", "input": {"new": {
        "name": "title", "content": {"text": {"text": "Падает"}},
        "timeline": {"start": "0s", "end": "7s"}}}}]);
    let all = [
        shape("box", "solid", (100, -300)),
        shape("floor", "obstacle", (800, 400)),
        title,
    ];
    let commands = all.into_iter().flat_map(|own| match own {
        Value::Array(own) => own,
        other => panic!("ждали списка: {other}"),
    });
    opened(commands.collect())
}

/// По этому монтажу решают, каких кадров не хватает, а рисует их помощник, который собирает свой. Куски у обоих обязаны зваться одинаково: иначе помощник отказался бы от каждого, а человек ждал бы
/// их зря.
#[test]
fn a_montage_for_plans_names_the_parts_as_the_helper_does() {
    let folder = TempDir::new("planning");
    let (kit, project) = (kit_in(&folder), falling());
    let stop = AtomicBool::new(false);
    let frozen = Frozen {
        document: project.clone(),
        knowledge: Knowledge::default(),
        variant: VariantId::MAIN,
        revision: Revision(1),
        project: ProjectTurn::FIRST,
        untied: Arc::new([]),
    };
    let planned = montage_for_plans(&frozen, DocumentPlace::MAIN, &kit, &stop).unwrap();
    let solids = crate::solids::SolidsWorks::new(kit.gpu.clone(), Arc::new(|| {})).unwrap();
    let helper = WholeMontage::assemble(Assembly {
        gpu: &kit.gpu,
        project,
        knowledge: &Knowledge::default(),
        shelves: kit.shelves.clone(),
        solids: &solids,
        purpose: Purpose::Final,
        show: Show::Picture(crate::FrameLook::Finished),
        cancel: &stop,
        because: trace::Causes::UNKNOWN,
    })
    .unwrap();
    let names = |timeline: &Timeline| -> Vec<Option<StackPrint>> {
        let parts = (0..3).map(|part| SurveyedPart::alone(timeline, part));
        parts.map(|part| part.whole()).collect()
    };
    let planned = names(&planned);
    assert!(planned.iter().all(Option::is_some), "{planned:?}");
    assert!(planned == names(&helper.timeline));
}
