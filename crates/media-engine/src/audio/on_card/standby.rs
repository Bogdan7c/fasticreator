//! Процессорный эталон наготове: подхватывает звук с того же состояния, на котором опоздала видеокарта.
use super::{history::History, workshop::PreparedGraph};
use sound::{Block, Machine, PlayedScore, Timing};

pub(super) struct Standby {
    machine: Machine,
    /// Отсчёт, с которого продолжает эталон. `None` — его состояние ни к чему не привязано.
    next: Option<i64>,
    /// Сколько отсчётов входа нужно, чтобы состояние стало верным.
    catch_up: u32,
    /// Последний посчитанный отсчёт.
    last: Vec<f32>,
    entry: Vec<f32>,
    unheard: Vec<f32>,
}

/// Кусок, которым эталон догоняет нужное место.
const CATCH_UP_BLOCK: u32 = 1024;

impl Standby {
    /// `None` — эталона у графа нет.
    pub(super) fn new(
        graph: &PreparedGraph,
        timing: &Timing,
        channels: u16,
        catch_up: u32,
    ) -> Option<Self> {
        let checked = graph.checked().clone();
        let machine = Machine::new(checked, timing.clone(), channels, CATCH_UP_BLOCK).ok()?;
        Some(Self {
            machine,
            next: None,
            catch_up,
            last: vec![0.0; usize::from(channels)],
            entry: Vec::new(),
            unheard: Vec::new(),
        })
    }

    pub(super) fn start_over(&mut self) {
        self.next = None;
    }

    /// Считает блок. Если эталон стоял в другом месте, сначала догоняет: дочитывает пропущенное или
    /// прогревается заново, смотря что короче.
    pub(super) fn answer(
        &mut self,
        block: &Block,
        score: &PlayedScore,
        history: &History,
        told: &mut Vec<f32>,
    ) {
        let first = block.first_frame;
        // Хотя бы один отсчёт до блока нужен всегда: по нему сшивается стык.
        let from = first - i64::from(self.catch_up.max(1));
        let from = from.max(history.places().start).min(first);
        let is_near = |next: &i64| (from..=first).contains(next);
        let mut at = match self.next.filter(is_near) {
            Some(next) => next,
            None => {
                self.machine.reset();
                self.last.fill(0.0);
                from
            }
        };
        while at < first {
            let part = Block {
                first_frame: at,
                frames: u32::try_from(first - at)
                    .unwrap_or(u32::MAX)
                    .min(CATCH_UP_BLOCK),
                ..*block
            };
            let mut unheard = std::mem::take(&mut self.unheard);
            self.play(&part, score, history, &mut unheard);
            self.keep_last(&unheard);
            self.unheard = unheard;
            at = part.end();
        }
        self.play(block, score, history, told);
        self.next = Some(block.end());
    }

    fn play(&mut self, block: &Block, score: &PlayedScore, history: &History, told: &mut Vec<f32>) {
        history.read(block.places(), &mut self.entry);
        told.clear();
        told.resize(block.samples(), 0.0);
        self.machine.process(block, score, &self.entry, told);
    }

    /// Что эталон отдал бы на отсчёте прямо перед последним блоком, если он к нему догонял.
    pub(super) fn before(&self) -> &[f32] {
        &self.last
    }

    /// Запоминает конец отданного блока: со следующего он продолжит.
    pub(super) fn keep_last(&mut self, told: &[f32]) {
        let end = told.len() - self.last.len();
        self.last.copy_from_slice(&told[end..]);
    }
}
