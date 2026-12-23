//! Прогон сети: куски первой части, потом слои второй.
use super::{
    HOP, ROWS,
    model::{CHUNK, CHUNK_STEPS, COLUMNS, TimingModel},
};
use crate::{
    error::Result,
    session::{Input, Session},
};
use gpu::{Computation, Download, Gpu, Slice};
use std::{ops::Range, sync::Arc};

const CHUNKS: u32 = ROWS / CHUNK;

/// Рабочая память одного прогона.
pub(super) struct Listener {
    model: Arc<TimingModel>,
    front: Session,
    body: Session,
}

impl Listener {
    pub(super) fn new(gpu: &Gpu, model: Arc<TimingModel>) -> Result<Self> {
        Ok(Self {
            front: Session::new(gpu, model.front.network.clone())?,
            body: Session::new(gpu, model.body.network.clone())?,
            model,
        })
    }

    pub(super) fn model(&self) -> &TimingModel {
        &self.model
    }

    /// Записывает порцию прогона: между ними видеокарта может заняться другим. Порции идут
    /// подряд. `sound` — не больше 30 секунд, дальше тишина.
    /// Вместе с последней приходят оценки: ряд за рядом по [`COLUMNS`] чисел.
    pub(super) fn listen(
        &mut self,
        computation: &mut Computation,
        portion: usize,
        sound: &[f32],
        wanted: &[u32],
    ) -> Result<Option<Download>> {
        let Some(portion) = portion.checked_sub(CHUNKS as usize) else {
            self.hear_chunk(computation, portion as u32, sound)?;
            return Ok(None);
        };
        let body = &self.model.body;
        // Номера букв точно помещаются в обычное число.
        let mut columns: Vec<f32> = wanted.iter().map(|letter| *letter as f32).collect();
        debug_assert!(columns.len() + 2 <= COLUMNS as usize);
        columns.resize(ROWS as usize, 0.0);
        let input = [(body.wanted, Input::Numbers(&columns))];
        let inputs: &[_] = if portion == 0 { &input } else { &[] };
        self.body.run_portion(computation, portion, inputs)?;
        if portion + 1 < body.network.portions() {
            return Ok(None);
        }
        let bytes = self.body.row_bytes(body.scores);
        let scores = computation.download(self.body.rows(body.scores), bytes)?;
        Ok(Some(scores))
    }

    fn hear_chunk(
        &mut self,
        computation: &mut Computation,
        chunk: u32,
        sound: &[f32],
    ) -> Result<()> {
        let samples = cut(
            sound,
            chunk * CHUNK * HOP..(chunk * CHUNK + CHUNK_STEPS) * HOP,
        );
        let front = &self.model.front;
        self.front
            .run(computation, &[(front.sound, Input::Numbers(&samples))])?;
        let to = self.body.rows(self.model.body.rows);
        let bytes = self.body.row_bytes(self.model.body.rows) / u64::from(CHUNKS);
        let to = Slice {
            offset: to.offset + bytes * u64::from(chunk),
            ..to
        };
        computation.copy(self.front.rows(front.rows), to, bytes)?;
        Ok(())
    }
}

/// Отрезок звука; за его концом тишина.
fn cut(sound: &[f32], range: Range<u32>) -> Vec<f32> {
    let length = range.len();
    let start = (range.start as usize).min(sound.len());
    let end = (range.end as usize).min(sound.len());
    let mut samples = sound[start..end].to_vec();
    samples.resize(length, 0.0);
    samples
}
