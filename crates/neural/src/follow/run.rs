//! Связать четыре сети и хранить память о предмете между кадрами.
use super::{Hint, decide::VERDICT, model::FollowModel, question::Question, recall::POINTERS};
use crate::{
    error::{NeuralError, Result},
    network::Network,
    session::{Input, Session},
};
use gpu::{Buffer, Computation, Gpu, Purpose, Slice};
use std::sync::Arc;

/// Готовая форма предмета: доля каждой клетки, от нуля до единицы, строка за строкой. Копия дешёвая.
#[derive(Clone, Debug, PartialEq)]
pub struct GivenShape(Arc<[f32]>);

impl GivenShape {
    /// Клеток должно быть [`Follower::shape_side`] в квадрате: с другим числом сеть кадр не примет.
    pub fn new(shares: Vec<f32>) -> Self {
        Self(shares.into())
    }

    /// Есть ли в кадре предмет вообще.
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|share| *share <= 0.5)
    }

    /// Числа, в которых сеть привыкла видеть очертания под вопросом.
    pub(super) fn shown_to(&self, [bias, gain]: [f32; 2]) -> Vec<f32> {
        self.0.iter().map(|share| bias + gain * share).collect()
    }

    /// Числа со знаком: больше нуля — предмет. `scale` — число точно предмета.
    fn signed(&self, scale: f32) -> Vec<f32> {
        let share = self.0.iter().map(|share| share.clamp(0.0, 1.0));
        share.map(|share| (share * 2.0 - 1.0) * scale).collect()
    }
}

/// Что сказать сети о кадре.
#[derive(Clone, Debug, PartialEq)]
pub enum Prompt {
    /// Предмет в этой рамке: левый, верхний, правый и нижний край в долях кадра. Всё, что
    /// помнилось раньше, забывается.
    Box([f32; 4]),
    /// Предмет, который показал человек. Прошлое тоже забывается.
    Hint(Hint),
    /// Предмет точно такой: форму поправил человек. Прошлое забывается, а запоминается она, а не ответ сети.
    Shape(GivenShape),
    /// Найди его сам.
    Same,
}

/// Что сеть решила о кадре.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Verdict {
    pub is_seen: bool,
    /// Насколько сеть уверена в очертаниях, от нуля до единицы.
    pub quality: f32,
    /// Есть ли предмет в кадре: больше нуля — есть, и чем больше, тем увереннее.
    pub presence: f32,
}

impl Prompt {
    /// Предмет показывают, а не ищут по памяти.
    const fn is_told(&self) -> bool {
        !matches!(self, Self::Same)
    }
}

impl Verdict {
    const BYTES: u64 = VERDICT as u64 * 4;

    /// Разбирает числа, которые записал шейдер. `None` — чисел не столько.
    pub fn read(numbers: &[f32]) -> Option<Self> {
        // Первые два — номера ответа и метки: они нужны только самой сети.
        let [_, _, is_seen, quality, presence] =
            *<&[f32; VERDICT as usize]>::try_from(numbers).ok()?;
        Some(Self {
            is_seen: is_seen > 0.5,
            quality,
            presence,
        })
    }
}

/// Сети одного кадра по порядку и сколько порций у каждой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Image,
    Recall,
    Decide,
    Remember,
}

/// Такими числами исходная программа записывает то, что показал человек: сомнений в них нет.
const CERTAIN: f32 = 10.0;

/// Держит один предмет. У каждого предмета своя память и свой `Follower`.
pub struct Follower {
    pub(super) model: Arc<FollowModel>,
    image: Session,
    recall: Session,
    pub(super) decide: Session,
    pub(super) remember: Session,
    pub(super) memories: Buffer,
    pointers: Buffer,
    /// Сколько кадров уже просмотрено после рамки. `None`: рамки ещё не было.
    watched: Option<u32>,
}

impl Follower {
    /// Занимает рабочую память. Если её не хватает, отказывает до выделения.
    pub fn new(gpu: &Gpu, model: Arc<FollowModel>) -> Result<Self> {
        let session = |network: &Arc<Network>| Session::new(gpu, network.clone());
        let recall = session(&model.recall.network)?;
        let bank = |bytes| -> Result<Buffer> {
            gpu.make_room(bytes)?;
            Ok(gpu.create_storage(Purpose::Tensor, bytes)?)
        };
        Ok(Self {
            memories: bank(recall.row_bytes(model.recall.memories))?,
            pointers: bank(recall.row_bytes(model.recall.pointers))?,
            image: session(&model.image.network)?,
            decide: session(&model.decide.network)?,
            remember: session(&model.remember.network)?,
            recall,
            model,
            watched: None,
        })
    }

    /// Сторона квадрата, в который сжимают кадр. На входе его точки строка за строкой, у каждой
    /// красный, зелёный, синий и пустое число.
    pub fn picture_side(&self) -> u32 {
        self.model.sizes.picture
    }

    /// Сколько точек в стороне найденного предмета.
    pub fn shape_side(&self) -> u32 {
        self.model.sizes.fine().width
    }

    /// На сколько порций делится один кадр.
    pub fn portions(&self, prompt: &Prompt) -> usize {
        self.parts(prompt).map(|(_, portions)| portions).sum()
    }

    fn parts(&self, prompt: &Prompt) -> impl Iterator<Item = (Part, usize)> + use<> {
        let model = &self.model;
        let decide = self.question(prompt).portions(&model.decide);
        // Показанному предмету вспоминать нечего.
        let recall = if prompt.is_told() {
            0
        } else {
            model.recall.network.portions()
        };
        [
            (Part::Image, model.image.network.portions()),
            (Part::Recall, recall),
            (Part::Decide, decide),
            (Part::Remember, model.remember.network.portions()),
        ]
        .into_iter()
    }

    /// Записывает порцию кадра. Порции одного кадра идут подряд, каждая может уйти своей
    /// записью; кадр нужен только первой.
    pub fn watch(
        &mut self,
        computation: &mut Computation,
        portion: usize,
        picture: Input<'_>,
        prompt: &Prompt,
    ) -> Result<()> {
        if matches!(prompt, Prompt::Same) && self.watched.is_none() {
            return Err(self.fault("предмет ещё не показали".into()));
        }
        let mut number = portion;
        for (part, portions) in self.parts(prompt) {
            if number >= portions {
                number -= portions;
                continue;
            }
            return match part {
                Part::Image => {
                    let input = [(self.model.image.picture, picture)];
                    let inputs: &[_] = if number == 0 { &input } else { &[] };
                    self.image.run_portion(computation, number, inputs)
                }
                Part::Recall => self.recall(computation, number),
                Part::Decide => self.decide(computation, number, prompt),
                Part::Remember => self.remember(computation, number, prompt),
            };
        }
        Err(self.fault(format!("порции {portion} нет")))
    }

    /// Найденный предмет: квадрат [`Self::shape_side`] чисел на весь кадр, больше нуля — предмет.
    /// Готов после последней порции.
    pub fn shape(&self) -> Slice<'_> {
        self.decide.rows(self.model.decide.shape)
    }

    /// Решение о кадре в видеопамяти и его размер; разбирает его [`Verdict::read`].
    pub fn verdict(&self) -> (Slice<'_>, u64) {
        (self.decide.rows(self.model.decide.verdict), Verdict::BYTES)
    }

    /// Очертания битами и их размер; разбирает их [`super::Silhouette::read`].
    pub fn silhouette(&self) -> (Slice<'_>, u64) {
        let silhouette = self.model.decide.silhouette;
        (
            self.decide.rows(silhouette),
            self.decide.row_bytes(silhouette),
        )
    }

    fn recall(&mut self, computation: &mut Computation, portion: usize) -> Result<()> {
        let part = &self.model.recall;
        if portion > 0 {
            return self.recall.run_portion(computation, portion, &[]);
        }
        let ages = ages(self.watched.unwrap_or_default(), self.model.sizes.frames);
        let whole = |buffer| Input::Buffer(Slice { buffer, offset: 0 });
        let seen = self.image.rows(self.model.image.seen.coarse);
        let inputs = [
            (part.seen, Input::Buffer(seen)),
            (part.memories, whole(&self.memories)),
            (part.pointers, whole(&self.pointers)),
            (part.ages, Input::Numbers(&ages)),
        ];
        self.recall.run_portion(computation, 0, &inputs)
    }

    fn question(&self, prompt: &Prompt) -> Question {
        let picture = self.model.sizes.picture;
        match prompt {
            Prompt::Box(sides) => Question::hinted(Hint::framed(*sides), picture),
            Prompt::Hint(hint) => Question::hinted(*hint, picture),
            Prompt::Shape(shape) => Question::given(shape.clone(), picture),
            Prompt::Same => Question::remembered(picture),
        }
    }

    fn decide(
        &mut self,
        computation: &mut Computation,
        portion: usize,
        prompt: &Prompt,
    ) -> Result<()> {
        let recalled = match prompt {
            Prompt::Box(_) | Prompt::Hint(_) => self.image.rows(self.model.image.fresh),
            // Так смотрит на готовую форму и исходная программа: без пометки «памяти ещё нет».
            Prompt::Shape(_) => self.image.rows(self.model.image.seen.coarse),
            Prompt::Same => self.recall.rows(self.model.recall.recalled),
        };
        self.question(prompt).ask(
            computation,
            portion,
            (&self.model.decide, &mut self.decide),
            (&self.model.image, &self.image),
            recalled,
        )
    }

    fn remember(
        &mut self,
        computation: &mut Computation,
        portion: usize,
        prompt: &Prompt,
    ) -> Result<()> {
        let part = &self.model.remember;
        let is_told = prompt.is_told();
        let told = [f32::from(is_told)];
        let seen = self.image.rows(self.model.image.seen.coarse);
        let given = match prompt {
            Prompt::Shape(shape) if portion == 0 => Some(shape.signed(CERTAIN)),
            _ => None,
        };
        let shape = match &given {
            Some(numbers) => Input::Numbers(numbers),
            None => Input::Buffer(self.decide.rows(self.model.decide.shape)),
        };
        let inputs = [
            (part.seen, Input::Buffer(seen)),
            (part.shape, shape),
            (part.is_told, Input::Numbers(&told)),
        ];
        let inputs: &[_] = if portion == 0 { &inputs } else { &[] };
        self.remember.run_portion(computation, portion, inputs)?;
        if portion + 1 < part.network.portions() {
            return Ok(());
        }
        let frame = if is_told {
            // Прежний предмет забыт целиком: пустые места памяти сеть и так не видит, но
            // мусору из видеопамяти в вычислениях делать нечего.
            computation.clear(&self.memories);
            computation.clear(&self.pointers);
            0
        } else {
            self.watched.unwrap_or_default() + 1
        };
        let frames = self.model.sizes.frames;
        let kept = [
            (
                self.remember.rows(part.memory),
                self.remember.row_bytes(part.memory),
                &self.memories,
                slot(frame, frames),
            ),
            (
                self.decide.rows(self.model.decide.pointer),
                self.decide.row_bytes(self.model.decide.pointer),
                &self.pointers,
                slot(frame, POINTERS),
            ),
        ];
        for (from, bytes, buffer, slot) in kept {
            let offset = bytes * u64::from(slot);
            computation.copy(from, Slice { buffer, offset }, bytes)?;
        }
        self.watched = Some(frame);
        Ok(())
    }

    fn fault(&self, reason: String) -> NeuralError {
        NeuralError::Network {
            network: "follow".into(),
            reason,
        }
    }
}

/// Куда лечь кадру под номером `frame`: первый не вытесняет никто, остальные идут по кругу.
const fn slot(frame: u32, slots: u32) -> u32 {
    match frame.checked_sub(1) {
        None => 0,
        Some(after) => 1 + after % (slots - 1),
    }
}

/// Возраст каждого куска памяти перед следующим кадром, пустые — меньше нуля, и сколько примет
/// известно. Прошлый кадр — ноль, а у первого кадра возраст всегда самый большой.
fn ages(watched: u32, frames: u32) -> Vec<f32> {
    let mut ages = vec![-1.0; frames as usize];
    ages[0] = (frames - 1) as f32;
    for age in 0..watched.min(frames - 1) {
        ages[slot(watched - age, frames) as usize] = age as f32;
    }
    ages.push((watched + 1).min(POINTERS) as f32);
    ages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_frame_stays_and_the_rest_go_around() {
        assert_eq!(ages(0, 7), [6., -1., -1., -1., -1., -1., -1., 1.]);
        assert_eq!(ages(2, 7), [6., 1., 0., -1., -1., -1., -1., 3.]);
        assert_eq!(ages(8, 7), [6., 1., 0., 5., 4., 3., 2., 9.]);
        assert_eq!(ages(100, 7).last(), Some(&(POINTERS as f32)));
        assert_eq!((slot(0, 7), slot(6, 7), slot(7, 7)), (0, 6, 1));
    }
}
