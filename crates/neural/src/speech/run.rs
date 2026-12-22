//! Прогон модели: кодировщик слушает кусок звука, декодер пишет слоги для нескольких кусков.
use super::{
    ROWS,
    model::{LANES, SpeechModel},
};
use crate::{
    error::Result,
    session::{Input, Session},
};
use gpu::{Computation, Download, Gpu, Slice};
use std::sync::Arc;

/// Что декодер читает на этом шаге в одной дорожке.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Written {
    /// Последний слог.
    pub(super) token: u32,
    /// Каким по счёту он стоит в тексте.
    pub(super) place: u32,
}

/// Рабочая память одного распознавания.
pub(super) struct Reader {
    model: Arc<SpeechModel>,
    encoder: Session,
    decoder: Session,
}

impl Reader {
    pub(super) fn new(gpu: &Gpu, model: Arc<SpeechModel>) -> Result<Self> {
        Ok(Self {
            encoder: Session::new(gpu, model.encoder.network.clone())?,
            decoder: Session::new(gpu, model.decoder.network.clone())?,
            model,
        })
    }

    pub(super) fn model(&self) -> &SpeechModel {
        &self.model
    }

    /// На сколько порций делится прослушивание одного куска.
    pub(super) fn portions(&self) -> usize {
        self.model.encoder.network.portions()
    }

    /// Записывает порцию прослушивания: порции одного куска идут подряд. Ответ попадает в
    /// память дорожки `lane`. `sound` — ровно 30 секунд.
    pub(super) fn listen(
        &mut self,
        computation: &mut Computation,
        portion: usize,
        sound: &[f32],
        lane: u32,
    ) -> Result<()> {
        let encoder = &self.model.encoder;
        let input = [(encoder.sound, Input::Numbers(sound))];
        let inputs: &[_] = if portion == 0 { &input } else { &[] };
        self.encoder.run_portion(computation, portion, inputs)?;
        let Some(layer) = portion.checked_sub(encoder.first_answer) else {
            return Ok(());
        };
        let bytes = u64::from(ROWS * self.model.sizes.width) * 2;
        for (from, to) in encoder.heard.iter().zip(self.model.decoder.heard[layer]) {
            let to = Slice {
                buffer: self.decoder.state(to).buffer,
                offset: bytes * u64::from(lane),
            };
            computation.copy(self.encoder.state(*from), to, bytes)?;
        }
        Ok(())
    }

    /// Записывает один шаг декодера и заказывает оценки следующего слога для каждой дорожки,
    /// подряд по словарю.
    pub(super) fn write(
        &mut self,
        computation: &mut Computation,
        written: [Written; LANES as usize],
    ) -> Result<Download> {
        let decoder = &self.model.decoder;
        // Номера слогов и мест точно помещаются в обычное число.
        let tokens = written.map(|lane| lane.token as f32);
        let places = written.map(|lane| lane.place as f32);
        let inputs = [
            (decoder.tokens, Input::Numbers(&tokens)),
            (decoder.places, Input::Numbers(&places)),
        ];
        self.decoder.run(computation, &inputs)?;
        Ok(computation.download(
            self.decoder.rows(decoder.scores),
            self.decoder.row_bytes(decoder.scores),
        )?)
    }
}
