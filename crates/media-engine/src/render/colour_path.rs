//! Путь цвета кадра: что прочитали в файле, в какой вид переводили цвет и ради чего.
//!
//! Записывает его сам рисовальщик, пока собирает кадр: отдельного описания, которое могло бы разойтись с картинкой, нет. Не просили —
//! записывать нечего, и рисование об этом не знает.
use super::{
    ClipPicture, FrameRenderer, RenderedFrame,
    colour::Space,
    fusion::{Signature, Step},
    layers::Blending,
    output,
    passes::Passes,
};
use crate::{
    error::Result,
    time::MediaTime,
    timeline::{BlendMode, PixelSize, Timeline},
};

/// Вид цвета между стадиями.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourDomain {
    /// Свет без верхней границы, основные цвета BT.709.
    Light,
    /// Тот же свет в шкале глаза.
    Grade,
    /// Сигнал экрана от 0 до 1, BT.709.
    Screen,
}

impl From<Space> for ColourDomain {
    fn from(space: Space) -> Self {
        match space {
            Space::Light => Self::Light,
            Space::Grade => Self::Grade,
            Space::Screen => Self::Screen,
        }
    }
}

/// Откуда известно, как понимать числа файла.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourGround {
    /// Так помечен сам файл.
    FileTag,
    /// Пометки нет: приняли обычное видео BT.709.
    NoTagTakenAsBt709,
    /// Пометки нет, а кадр мельче HD: старое видео снимали в BT.601.
    NoTagSmallTakenAsBt601,
    /// Пометки нет: приняли обычный диапазон видео, 16–235.
    NoTagTakenAsLimited,
    /// Пометка есть, но такой записи редактор не проявляет: читают как BT.709.
    TagUnknownTakenAsBt709,
    /// Диапазон следует из вида точек: снимки JPEG занимают все коды.
    PixelFormat,
    /// Профиль съёмки назначен материалу: пометки файла в счёт не идут.
    Profile,
    /// На месте файла стоит его копия, а как его читать, записали, когда её делали.
    Copy,
    /// Точки уже красные, зелёные и синие: переводить нечего.
    NotNeeded,
}

/// Одно свойство записи: что приняли и почему.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Known {
    pub is: &'static str,
    pub because: ColourGround,
}

/// Как прочитан кадр файла.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceColour {
    /// Матрица, которой яркость и цветность становятся тремя цветами.
    pub matrix: Known,
    /// Какие коды занимает сигнал.
    pub range: Known,
    /// Кривая: как число связано со светом.
    pub curve: Known,
    pub primaries: Known,
    /// Как свет уложат на экран.
    pub tone: &'static str,
}

/// Зачем кадру файла понадобился полный путь через свет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Development {
    /// Сигнал уже готов для экрана, и размер один к одному: числа не трогают.
    Straight,
    /// Запись другая: PQ, HLG, Log или чужие основные цвета.
    RecordingDiffers,
    /// Размер меняется, а усреднять точки можно только в свете.
    PictureIsResized,
}

/// Кто просил перевести цвет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conversion {
    /// Следующий шаг считает в этом виде.
    StepNeeds,
    /// Клип готов лечь на холст, а холст хранит сигнал экрана.
    CanvasNeeds,
    /// Готовая картинка нужна маске или смешиванию.
    MixNeeds,
}

/// Одна стадия.
#[derive(Clone, Debug, PartialEq)]
pub enum ColourStep {
    /// Прочитали кадр файла и проявили его.
    Developed {
        source: SourceColour,
        development: Development,
    },
    /// Картинку нарисовал сам редактор: титр, фигура, частицы, вложенный монтаж.
    Drawn { what: &'static str },
    /// Правка или проход рисовальщика.
    Worked {
        /// Имя эффекта каталога или шага рисовальщика.
        label: String,
        /// Номер правки в документе. `None` — это не правка.
        effect: Option<u64>,
        takes: ColourDomain,
        gives: ColourDomain,
    },
    /// Правка не собралась, и картинка осталась прежней.
    Failed { label: String, effect: Option<u64> },
    Converted {
        from: ColourDomain,
        to: ColourDomain,
        because: Conversion,
    },
    /// Клип лёг на холст.
    Laid { blend: BlendMode },
}

/// Стадия и клип, чья она: номера от внешнего составного клипа к вложенному. Пусто — это сам холст.
#[derive(Clone, Debug, PartialEq)]
pub struct ColourStage {
    pub clip: Vec<u64>,
    pub step: ColourStep,
}

/// Весь путь в порядке рисования.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColourPath(pub Vec<ColourStage>);

/// Как готовый кадр ложится в файл видео.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WrittenColour {
    pub matrix: &'static str,
    pub range: &'static str,
}

impl WrittenColour {
    pub fn to_file() -> Self {
        Self {
            matrix: output::written_matrix(),
            range: output::WRITTEN_RANGE,
        }
    }
}

impl FrameRenderer {
    /// Рисует кадр и записывает путь его цвета. Картинка та же, что у [`render`](Self::render): записи её не меняют.
    pub fn render_noting(
        &mut self,
        timeline: &Timeline,
        at: MediaTime,
        output: PixelSize,
    ) -> Result<(RenderedFrame, ColourPath)> {
        self.passes.notes = Some(Notes::default());
        let drawn = self.render(timeline, at, output);
        // И после сбоя: следующему кадру записи ни к чему.
        let path = self.passes.notes.take().unwrap_or_default().path;
        Ok((drawn?, path))
    }

    /// Рисует вспомогательную картинку: в пути цвета кадра её нет.
    pub(super) fn unnoted<Drawn>(&mut self, draw: impl FnOnce(&mut Self) -> Drawn) -> Drawn {
        let notes = self.passes.notes.take();
        let drawn = draw(self);
        self.passes.notes = notes;
        drawn
    }
}

/// Записи о кадре, который сейчас собирают.
#[derive(Default)]
pub(super) struct Notes {
    path: ColourPath,
    /// Клипы, внутри которых идёт рисование, и сколько стадий было до каждого.
    inside: Vec<(Vec<u64>, usize)>,
}

impl Notes {
    pub(super) fn note(&mut self, step: ColourStep) {
        let clip = self.inside.last().map(|(clip, _)| clip.clone());
        self.path.0.push(ColourStage {
            clip: clip.unwrap_or_default(),
            step,
        });
    }

    pub(super) fn enter(&mut self, clip: Vec<u64>) {
        self.inside.push((clip, self.path.0.len()));
    }

    /// Клип нарисован. `None` — на холст он не ложился.
    pub(super) fn leave(&mut self, laid: Option<Blending>) {
        let has_picture = self
            .inside
            .last()
            .is_some_and(|(_, before)| self.path.0.len() > *before);
        if let Some(blending) = laid.filter(|_| has_picture) {
            let blend = match blending {
                Blending::One(mode) => mode,
                Blending::Between { incoming, .. } => incoming,
            };
            self.note(ColourStep::Laid { blend });
        }
        self.inside.pop();
    }
}

impl Passes {
    /// Рисует то, о чём в пути цвета уже сказано или чего в нём нет.
    pub(super) fn unnoted<Drawn>(&mut self, draw: impl FnOnce(&mut Self) -> Drawn) -> Drawn {
        let notes = self.notes.take();
        let drawn = draw(self);
        self.notes = notes;
        drawn
    }

    /// Записывает картинку, которую редактор нарисовал сам. О кадре файла расскажет его проявка.
    pub(super) fn note_drawn(&mut self, picture: &ClipPicture<'_>) {
        let what = match picture {
            ClipPicture::Decoded(_) | ClipPicture::Exposed(_) => return,
            ClipPicture::Text(..) => "text",
            ClipPicture::Shape(..) => "shape",
            ClipPicture::Dust(..) => "particles",
            ClipPicture::Matter(..) => "matter",
            ClipPicture::Plate(..) => "plate",
            ClipPicture::Montage(..) => "montage",
        };
        self.note(|| ColourStep::Drawn { what });
    }
}

/// Записывает шаги, которые только что нарисовали одним проходом или подряд. Правило перевода то же, что у сборки шейдера: соседи с
/// одинаковым видом цвета передают его как есть.
pub(super) fn note_steps(
    passes: &mut Passes,
    start: Option<Space>,
    steps: &[Step],
    end: Option<(Space, Conversion)>,
) {
    if passes.notes.is_none() {
        return;
    }
    let signatures: Vec<Option<Signature>> = steps
        .iter()
        .map(|step| passes.signature(step).ok())
        .collect();
    let Some(notes) = &mut passes.notes else {
        return;
    };
    let mut space = start;
    for (step, signature) in steps.iter().zip(signatures) {
        let Some(signature) = signature else { continue };
        let Some(before) = space else {
            if let Some((source, development)) = step.developed() {
                notes.note(ColourStep::Developed {
                    source,
                    development,
                });
            }
            space = signature.gives();
            continue;
        };
        let takes = signature.takes().unwrap_or(before);
        if takes != before {
            notes.note(ColourStep::Converted {
                from: before.into(),
                to: takes.into(),
                because: Conversion::StepNeeds,
            });
        }
        let gives = signature.gives().unwrap_or(takes);
        notes.note(ColourStep::Worked {
            label: step.label().to_owned(),
            effect: step.origin(),
            takes: takes.into(),
            gives: gives.into(),
        });
        space = Some(gives);
    }
    if let (Some(from), Some((to, because))) = (space, end)
        && from != to
    {
        notes.note(ColourStep::Converted {
            from: from.into(),
            to: to.into(),
            because,
        });
    }
}
