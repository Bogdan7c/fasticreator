//! Запас готового звука между микшером и картой. Положить в него можно только здесь, и каждый положенный отсчёт посчитан, как и взятый
//! картой ([`Intake`]): лишняя перекладка между ними обязана пройти через тот же счёт.
use super::{BLOCK_FRAMES, CHANNELS, dial::Dial, intake::Intake};
use rtrb::{Producer, RingBuffer};
use std::sync::Arc;

/// Кусок, который свёл микшер. Отсчёты закрыты нарочно: в запас они попадают одной дорогой, через [`Stock::put`].
pub(super) struct MixedBlock(Vec<f32>);

impl MixedBlock {
    pub(super) fn silent() -> Self {
        Self(vec![0.0; BLOCK_FRAMES * CHANNELS])
    }

    /// Место, куда микшер пишет свой ответ.
    pub(super) fn place(&mut self) -> &mut [f32] {
        &mut self.0
    }

    /// Послушать сведённое: для чёрного ящика, которого просили помнить звук.
    pub(super) fn heard(&self) -> &[f32] {
        &self.0
    }
}

/// Конец запаса, в который кладёт поток звука.
pub(super) struct Stock {
    ring: Producer<f32>,
    dial: Arc<Dial>,
}

/// Запас на столько отсчётов и его второй конец — для карты.
pub(super) fn stock(frames: usize, dial: &Arc<Dial>) -> (Stock, Intake) {
    let (producer, consumer) = RingBuffer::new(frames * CHANNELS);
    let stock = Stock {
        ring: producer,
        dial: dial.clone(),
    };
    (stock, Intake::new(consumer, dial.clone()))
}

impl Stock {
    pub(super) fn has_room(&self) -> bool {
        self.ring.slots() >= BLOCK_FRAMES * CHANNELS
    }

    /// Сколько отсчётов сейчас готово для карты.
    pub(super) fn frames(&self) -> usize {
        (self.ring.buffer().capacity() - self.ring.slots()) / CHANNELS
    }

    /// Кладёт кусок. Места должно хватать: спрашивают [`Self::has_room`], а писатель у запаса один.
    pub(super) fn put(&mut self, block: &MixedBlock) {
        let mut put = 0;
        for sample in &block.0 {
            put += usize::from(self.ring.push(*sample).is_ok());
        }
        self.dial.count_into_stock((put / CHANNELS) as u64);
    }
}
