//! Задел под студию: модулятор — это ведущий у ручки. Волна по времени на ручке инструмента записывается, читается из
//! проекта и двигает значение уже сейчас; панели модуляторов в окне нет.
use super::{
    super::*,
    music::{Band1, bell, id, reopened},
};
use crate::model::{
    keyframe::KeyframeParameter,
    lead::{KnobAddress, Lead},
};

/// Полный круг волны за секунду вокруг середины ручки: то, что в студиях называют LFO.
const WAVE: &str = "50 + 40 * sin(time * 6.283185307)";

#[test]
fn a_wave_on_an_instrument_knob_survives_the_file_and_moves_the_knob() {
    let Band1 { mut editor, clip } = bell();
    let knob = KeyframeParameter::Instrument(id("brightness"));
    let reader = KnobAddress { clip, knob };
    let usual = editor.document().usual_formula(reader).unwrap();
    let wave = usual.rewritten(WAVE.to_owned(), Vec::new());
    let command = EditorCommand::LeadClipKnob {
        clip,
        parameter: knob,
        lead: Some(Box::new(Lead::by_formula(wave))),
    };
    editor.apply(command).unwrap();

    let opened = reopened(editor.document());
    let value = |at: f64| {
        let clip = opened.clip(clip).unwrap();
        let time = super::seconds(at);
        clip.parameter_at(knob, time).unwrap().number().unwrap()
    };
    // Четверть круга — гребень, три четверти — впадина.
    assert!((value(0.25) - 90.0).abs() < 0.5, "{}", value(0.25));
    assert!((value(0.75) - 10.0).abs() < 0.5, "{}", value(0.75));
}
