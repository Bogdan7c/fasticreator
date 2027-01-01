//! Собирает проект по шагам сценария теми же командами, которыми правит его человек.
//!
//! Своих правил у сборщика нет: всё, чего нельзя сделать руками, откажет и здесь.
use super::{
    Usual, materials, motions, shapes,
    steps::{Action, Gathering, MadeId, Options, Reads, Step, StepEnd},
    titles,
    values::{Refusal, Taking, easing, knob_value, number, seconds, unknown},
};
use crate::{
    editor::{
        CommandError, CompoundEdit, DocumentChange, EditorCommand, EditorController, FamilyEdit,
    },
    engine::{self, frames_when_wrapped},
    model::{
        clip_style::ClipStyle,
        ids::{ClipId, ObjectId},
        keyframe::{KeyframeParameter, StyleParameter},
        mask::MaskVector,
        matte::{Matte, MatteReading},
        project::{
            Clip, ClipSpec, DrawnBox, Follower, LinkPolicy, Material, MotionEdit, Place, Project,
            TrackFor, TrackingEdit,
        },
        settings::{FrameRate, FrameSize, ProjectSettings},
        shape::{LineEnd, Shape, ShapeBuild, ShapeEdit},
        text::{TextAlignment, TextParameter},
        time::{Time, TimeRange},
        tracking::{ObjectSpec, SurfaceFit, WhenHidden},
    },
    refusal_words::command_error_text,
};
use property::KnobValue;
use std::{
    collections::{HashMap, HashSet},
    fmt,
    path::{Path, PathBuf},
};

/// Шаг, который редактор не принял.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Refused {
    pub(super) line: Option<u32>,
    pub(super) reason: Refusal,
}

impl fmt::Display for Refused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(line) => write!(formatter, "line {line}: {}", self.reason),
            None => formatter.write_str(&self.reason),
        }
    }
}

/// То, что сценарий может назвать дальше.
#[derive(Debug, Clone, Copy)]
enum Made {
    Clip(ClipId),
    Object(ObjectId),
}

/// Ручки места и вида, общие для всех клипов.
const STYLE: [(&str, StyleParameter); 4] = [
    ("scale", StyleParameter::Scale),
    ("rotation", StyleParameter::Rotation),
    ("opacity", StyleParameter::Opacity),
    ("volume", StyleParameter::Volume),
];
const TIMES: [&str; 2] = ["start", "length"];
const SCENE: [&str; 4] = ["width", "height", "fps", "length"];

struct Builder {
    controller: EditorController,
    made: HashMap<MadeId, Made>,
    /// Чего сделать не вышло.
    failed: HashSet<MadeId>,
    /// Папка сценария: от неё считаются пути файлов.
    folder: PathBuf,
    /// То, чего сценарий не назвал.
    usual: Usual,
}

/// Когда клип на экране и как стоит в кадре.
struct Placement {
    start: Time,
    length: Option<Time>,
    look: Look,
}

/// Место и вид. Пустое остаётся каким было.
#[derive(Default)]
struct Look {
    at: Option<MaskVector>,
    /// Точка вращения от середины клипа: на ней стоит место, вокруг неё он растёт.
    pivot: Option<MaskVector>,
    numbers: Vec<(StyleParameter, f32)>,
}

/// Собирает проект или называет все неверные шаги сразу: исправлять их по одному — это прогон на каждый.
pub(super) fn build(
    steps: Vec<Step>,
    folder: &Path,
    usual: Usual,
) -> Result<Project, Vec<Refused>> {
    let mut builder = Builder {
        controller: EditorController::new(Project::new(ProjectSettings::default())),
        made: HashMap::new(),
        failed: HashSet::new(),
        folder: folder.to_owned(),
        usual,
    };
    let mut refused = Vec::new();
    for Step { line, action } in steps {
        // То, что держалось за несделанное, не сделано тоже: причину уже назвал прежний шаг.
        let is_told = action.needs().iter().any(|id| builder.failed.contains(id));
        let made = action.makes();
        let done = if is_told {
            Ok(false)
        } else {
            builder.act(action).map(|()| true)
        };
        if !matches!(done, Ok(true)) {
            builder.failed.extend(made);
        }
        if let Err(reason) = done {
            refused.push(Refused { line, reason });
        }
    }
    if refused.is_empty() {
        Ok(builder.controller.document().clone())
    } else {
        Err(refused)
    }
}

impl Builder {
    fn act(&mut self, action: Action) -> Result<(), Refusal> {
        match action {
            Action::Scene { options } => self.start_scene(options),
            Action::Shape { id, kind, options } => {
                let kind = shapes::kind_named(&kind)?;
                let shape = if kind.build() == ShapeBuild::Box {
                    Shape::fitting(kind, self.frame())
                } else {
                    // Концы сценарий задаёт сам: размер кадра тут ни при чём.
                    Shape::new(kind)
                };
                self.add_shape(id, shape, options)
            }
            Action::Pen {
                id,
                points,
                options,
            } => {
                let shape = shapes::penned(&points, self.frame())?;
                self.add_shape(id, shape, options)
            }
            Action::Text { id, text, options } => self.add_text(id, &text, options),
            Action::File { id, path, options } => self.add_file(id, &path, options),
            Action::Svg { id, path, options } => self.add_drawing(id, &path, options),
            Action::Gather {
                id,
                into,
                clips,
                options,
            } => self.gather(id, into, &clips, options),
            Action::Move {
                clip,
                edge,
                preset,
                options,
            } => {
                let (clip, subject) = self.actor(clip)?;
                let motion = motions::movement(edge, &preset, options, subject)?;
                self.add_motion(clip, motion)
            }
            Action::During {
                clip,
                kind,
                options,
            } => {
                let (clip, subject) = self.actor(clip)?;
                self.add_motion(clip, motions::during(&kind, options, subject)?)
            }
            Action::Key {
                clip,
                knob,
                at,
                value,
                ease,
            } => self.add_key(clip, &knob, seconds(at)?, &value, &ease),
            Action::Set { clip, options } => self.set(clip, options),
            Action::Belong { clip, parent } => {
                let clip = self.clip_id(clip)?;
                let edit = FamilyEdit::SetParent {
                    clip,
                    parent: Some(self.clip_id(parent)?),
                    at: self.clip(clip)?.start(),
                };
                self.apply(EditorCommand::Family(edit)).map(drop)
            }
            Action::Fit { clip, titles } => self.fit(clip, &titles),
            Action::Mask {
                clip,
                mask,
                reads,
                invert,
            } => self.mask(clip, mask, reads, invert),
            Action::Track { id, clip, area, at } => self.track(id, clip, area, seconds(at)?),
            Action::Follow {
                clip,
                object,
                end,
                at,
            } => self.follow(clip, object, end, seconds(at)?),
        }
    }

    fn start_scene(&mut self, options: Options) -> Result<(), Refusal> {
        if !self.made.is_empty() {
            return Err("scene() must come before everything else".into());
        }
        let mut options = Taking::new(options);
        let usual = ProjectSettings::default();
        let frame = usual.frame_size();
        let width = options.number("width")?;
        let height = options.number("height")?;
        let width = width.map_or(frame.width(), |width| width as u32);
        let height = height.map_or(frame.height(), |height| height as u32);
        let frame = FrameSize::new(width, height)
            .map_err(|_| format!("a frame cannot be {width}×{height}"))?;
        let rate = match options.number("fps")? {
            Some(fps) => FrameRate::whole(fps as u32)
                .map_err(|_| format!("{fps} frames per second is impossible"))?,
            None => usual.frame_rate(),
        };
        self.usual.length = options.time("length")?.unwrap_or(self.usual.length);
        options.finish(&SCENE)?;
        let settings = ProjectSettings::new(frame, rate, usual.audio());
        self.controller = EditorController::new(Project::new(settings));
        Ok(())
    }

    fn add_shape(&mut self, id: MadeId, shape: Shape, options: Options) -> Result<(), Refusal> {
        let mut options = Taking::new(options);
        let mut placement = self.placement(&mut options)?;
        let (shape, middle) = shapes::dressed(shape, options)?;
        // Точки линии уже стоят в кадре, `at` сдвигает её целиком.
        placement.look.at = match (placement.look.at, middle) {
            (Some(at), Some(middle)) => Some(at.plus(middle)),
            (at, middle) => at.or(middle),
        };
        let range = self.range(&placement)?;
        let clip = self.put(ClipSpec::shape(shape, range))?;
        self.keep(id, clip, &placement.look)
    }

    fn add_text(&mut self, id: MadeId, text: &str, options: Options) -> Result<(), Refusal> {
        let mut options = Taking::new(options);
        let placement = self.placement(&mut options)?;
        let edits = titles::edits(options)?;
        let range = self.range(&placement)?;
        let spec = ClipSpec::text(text, text, range).with_text_fitted_to(self.frame());
        let clip = self.put(spec)?;
        for edit in edits {
            self.apply(EditorCommand::EditClipText { clip, edit })?;
        }
        let look = self.held_by_its_edge(clip, placement.look)?;
        self.keep(id, clip, &look)
    }

    /// Титр держится за середину своих строк, а сценарию у прижатого влево текста важен край: иначе
    /// имя и должность разной длины не встали бы в столбик. `at` — левый или правый край букв, вокруг
    /// него же титр растёт.
    fn held_by_its_edge(&self, clip: ClipId, look: Look) -> Result<Look, Refusal> {
        let title = self.clip(clip)?;
        let side = match title
            .text_presentation()
            .map(|text| text.style().format.alignment)
        {
            Some(TextAlignment::Left) => -0.5,
            Some(TextAlignment::Right) => 0.5,
            Some(TextAlignment::Center) | None => return Ok(look),
        };
        let area = engine::untouched_area(
            self.document(),
            title,
            title.start(),
            self.controller.knowledge(),
        );
        // У пустого титра букв нет, и держать его не за что.
        let edge = area.map(|area| MaskVector::new(area.center.x + side * area.size.x, 0.0));
        Ok(Look {
            pivot: look.pivot.or(edge),
            // Без места буквы держатся за середину кадра: край — от неё.
            at: Some(look.at.unwrap_or_default()),
            ..look
        })
    }

    fn add_file(&mut self, id: MadeId, path: &str, options: Options) -> Result<(), Refusal> {
        let mut options = Taking::new(options);
        let placement = self.placement(&mut options)?;
        let from = options.time("from")?.unwrap_or(Time::ZERO);
        options.finish(&[
            "from", "start", "length", "at", "pivot", "scale", "rotation", "opacity", "volume",
        ])?;
        let still_length = placement.length.unwrap_or(self.usual.length);
        let spec = materials::media_spec(&self.path(path), still_length)?;
        let change = self.apply(EditorCommand::AddMediaSource { spec })?;
        let DocumentChange::MediaSourceAdded { media } = change else {
            return Err("the file did not get into the project".into());
        };
        let whole = self
            .document()
            .whole_clip(Material::Media(media), placement.start);
        let whole = whole.map_err(|error| command_error_text(&CommandError::Clip(error)))?;
        let source = self.document().media_source(media);
        let source = source.ok_or("the file did not get into the project")?;
        // Без длины клип идёт до конца файла.
        let left = Time::from_ticks(source.duration().ticks() - from.ticks());
        let length = placement.length.map_or(left, |length| length.min(left));
        let end = Time::from_ticks(placement.start.ticks() + length.ticks());
        let range = TimeRange::new(placement.start, end)
            .map_err(|_| "there is nothing of the file left to show".to_owned())?;
        let clip = self.put(whole.cut_to(range, from))?;
        self.keep(id, clip, &placement.look)
    }

    fn add_drawing(&mut self, id: MadeId, path: &str, options: Options) -> Result<(), Refusal> {
        let mut options = Taking::new(options);
        let placement = self.placement(&mut options)?;
        let mut size = self.usual.drawings;
        if let Some(share) = options.number("share")? {
            size.size_percent = share;
        }
        options.finish(&[
            "share", "start", "length", "at", "pivot", "scale", "rotation", "opacity",
        ])?;
        let read = materials::drawing(&self.path(path))?;
        let add = CompoundEdit::AddDrawing {
            drawing: Box::new(read.fitted(self.frame(), size.share())),
            length: placement.length.unwrap_or(self.usual.length),
        };
        let change = self.apply(EditorCommand::Compound(add))?;
        let DocumentChange::DrawingAdded { compound } = change else {
            return Err("the drawing did not get into the project".into());
        };
        let whole = Material::Compound(compound);
        let spec = self.document().whole_clip(whole, placement.start);
        let spec = spec.map_err(|error| command_error_text(&CommandError::Clip(error)))?;
        let clip = self.put(spec)?;
        self.keep(id, clip, &placement.look)
    }

    fn gather(
        &mut self,
        id: MadeId,
        into: Gathering,
        clips: &[MadeId],
        options: Options,
    ) -> Result<(), Refusal> {
        let mut options = Taking::new(options);
        let look = look(&mut options)?;
        options.finish(&["at", "pivot", "scale", "rotation", "opacity"])?;
        let clips: Vec<_> = clips
            .iter()
            .map(|clip| self.clip_id(*clip))
            .collect::<Result<_, _>>()?;
        let starts = clips.iter().filter_map(|clip| self.document().clip(*clip));
        let at = starts
            .map(Clip::start)
            .max()
            .ok_or("there is nothing to gather")?;
        let area = engine::area_on_frame(self.document(), &clips, at, self.controller.knowledge());
        let middle = area.map(|area| area.center);
        let change = match into {
            Gathering::Graphic => self.apply(EditorCommand::Compound(CompoundEdit::Fold {
                clips,
                links: LinkPolicy::PreserveLinks,
                center: middle,
            }))?,
            Gathering::Group => self.apply(EditorCommand::Family(FamilyEdit::Group {
                clips,
                middle: middle.unwrap_or_default(),
                at,
            }))?,
        };
        let clip = new_clip(&change).ok_or("gathering made no clip")?;
        self.keep(id, clip, &look)
    }

    /// Меняет готовый клип: ручки места и вида, фигуры или титра.
    fn set(&mut self, id: MadeId, options: Options) -> Result<(), Refusal> {
        let clip = self.clip_id(id)?;
        let mut options = Taking::new(options);
        let look = look(&mut options)?;
        let made = self.clip(clip)?;
        if let Some(shape) = made.shape() {
            let edit = ShapeEdit::Values(shapes::values(shape, options)?);
            self.apply(EditorCommand::EditClipShape { clip, edit })?;
        } else if made.text_presentation().is_some() {
            for edit in titles::edits(options)? {
                self.apply(EditorCommand::EditClipText { clip, edit })?;
            }
        } else {
            options.finish(&["at", "pivot", "scale", "rotation", "opacity"])?;
        }
        self.keep(id, clip, &look)
    }

    fn add_motion(
        &mut self,
        clip: ClipId,
        motion: crate::model::motion::MotionKind,
    ) -> Result<(), Refusal> {
        let edit = MotionEdit::Add(motion);
        self.apply(EditorCommand::EditClipMotion { clip, edit })
            .map(drop)
    }

    fn add_key(
        &mut self,
        clip: MadeId,
        knob: &str,
        at: Time,
        value: &serde_json::Value,
        ease: &serde_json::Value,
    ) -> Result<(), Refusal> {
        let clip = self.clip_id(clip)?;
        let easing = easing(ease)?;
        let (parameter, value) = self.key_of(clip, knob, value)?;
        self.apply(EditorCommand::SetClipKeyframe {
            clip,
            parameter,
            at,
            value,
        })?;
        self.apply(EditorCommand::SetClipKeyframeEasing {
            clip,
            parameter,
            at,
            easing,
        })
        .map(drop)
    }

    /// Какую ручку клипа назвал сценарий: общую, фигуры или титра.
    fn key_of(
        &self,
        clip: ClipId,
        name: &str,
        value: &serde_json::Value,
    ) -> Result<(KeyframeParameter, KnobValue), Refusal> {
        let clip = self.clip(clip)?;
        let needs_number = || format!("`{name}` needs a number");
        if name == "at" {
            let place = super::values::numbers(value).and_then(|parts| parts.try_into().ok());
            let [x, y]: [f32; 2] = place.ok_or("`at` needs a pair of numbers like [0, 0]")?;
            // Сценарий говорит, где середина клипа, а ключ хранит сдвиг.
            let mut style = clip.style().clone();
            style.put_pivot(MaskVector::new(x, y));
            let place = KnobValue::Vector2([style.pos_x, style.pos_y]);
            return Ok((KeyframeParameter::Position, place));
        }
        if let Some((_, parameter)) = STYLE.iter().find(|(known, _)| *known == name) {
            let number = number(value).ok_or_else(needs_number)?;
            return Ok((KeyframeParameter::Style(*parameter), number.into()));
        }
        if let Some(shape) = clip.shape() {
            let knob = shapes::knob_of(&shape.kinds(), shapes::painted(name, value))?;
            return Ok((
                KeyframeParameter::Shape(knob.id()),
                knob_value(knob, value)?,
            ));
        }
        if clip.text_presentation().is_some()
            && let Some(parameter) = TextParameter::from_key(name)
        {
            let number = number(value).ok_or_else(needs_number)?;
            return Ok((KeyframeParameter::Text(parameter), number.into()));
        }
        let known = STYLE.iter().map(|(known, _)| *known);
        Err(unknown(name, std::iter::once("at").chain(known)))
    }

    fn fit(&mut self, plate: MadeId, titles: &[MadeId]) -> Result<(), Refusal> {
        let plate = self.clip_id(plate)?;
        let titles: Vec<_> = titles
            .iter()
            .map(|title| self.clip_id(*title))
            .collect::<Result<_, _>>()?;
        let at = self.clip(plate)?.start();
        let frames = frames_when_wrapped(
            self.document(),
            plate,
            &titles,
            at,
            self.controller.knowledge(),
        );
        let frames = frames.ok_or("only a rectangle, an ellipse or a callout can fit a title")?;
        let edit = FamilyEdit::Wrap {
            plate,
            titles,
            frames,
            at,
        };
        self.apply(EditorCommand::Family(edit)).map(drop)
    }

    fn mask(
        &mut self,
        clip: MadeId,
        mask: MadeId,
        reads: Option<Reads>,
        is_inverted: bool,
    ) -> Result<(), Refusal> {
        let (clip, mask) = (self.clip_id(clip)?, self.clip_id(mask)?);
        let reading = match reads {
            Some(Reads::Shape) => MatteReading::Shape,
            Some(Reads::Brightness) => MatteReading::Brightness,
            None => self.clip(mask)?.usual_reading(),
        };
        let matte = Some(Matte {
            is_inverted,
            ..Matte::new(mask, reading)
        });
        let edit = FamilyEdit::SetMatte { clip, matte };
        self.apply(EditorCommand::Family(edit)).map(drop)
    }

    fn track(
        &mut self,
        id: MadeId,
        clip: MadeId,
        [x, y, width, height]: [f32; 4],
        at: Time,
    ) -> Result<(), Refusal> {
        let clip = self.clip_id(clip)?;
        let drawn = DrawnBox {
            center: MaskVector::new(x, y),
            size: MaskVector::new(width, height),
        };
        let document = self.document();
        let place =
            document.track_place(TrackFor::Clip(clip), at, drawn, self.controller.knowledge());
        let place = place.ok_or("there is no video under this box at this moment")?;
        let source = document.media_source(place.source);
        let file = source
            .and_then(|source| source.asset_path())
            .map(PathBuf::from);
        let file = file.ok_or("the video has no file")?;
        let path = materials::follow_object(document, &place, file)?;
        let object = Box::new(ObjectSpec {
            name: format!("Object {id}"),
            source: place.source,
            drawn_at: place.drawn_at,
            outline: place.outline,
            surface: SurfaceFit::default(),
            path,
            checked: Vec::new(),
            made_from: None,
            shown_on: None,
        });
        let change = self.apply(EditorCommand::EditTracking(TrackingEdit::Add {
            object,
            attach: None,
            at,
            lay: None,
            when_hidden: WhenHidden::default(),
        }))?;
        let object = new_object(&change).ok_or("the object did not get into the project")?;
        self.made.insert(id, Made::Object(object));
        Ok(())
    }

    fn follow(
        &mut self,
        clip: MadeId,
        object: MadeId,
        end: Option<StepEnd>,
        seen_at: Time,
    ) -> Result<(), Refusal> {
        let clip = self.clip_id(clip)?;
        let Some(Made::Object(object)) = self.made.get(&object).copied() else {
            return Err("only something made with track() can be followed".into());
        };
        let end = end.map(|end| match end {
            StepEnd::Start => LineEnd::Start,
            StepEnd::Finish => LineEnd::Finish,
        });
        let follower = end.map_or(Follower::Clip(clip), |end| Follower::LineEnd { clip, end });
        let follow = self.document().follow_from_here(
            follower,
            object,
            seen_at,
            self.controller.knowledge(),
        );
        let follow = Some(follow.ok_or("the object is not on screen at this moment")?);
        let edit = match end {
            Some(end) => TrackingEdit::HoldEnd {
                clip,
                end,
                follow,
                seen_at,
            },
            None => TrackingEdit::Follow {
                clip,
                follow,
                seen_at,
            },
        };
        self.apply(EditorCommand::EditTracking(edit)).map(drop)
    }

    fn placement(&self, options: &mut Taking) -> Result<Placement, Refusal> {
        let [start, length] = TIMES;
        Ok(Placement {
            start: options.time(start)?.unwrap_or(Time::ZERO),
            length: options.time(length)?,
            look: look(options)?,
        })
    }

    fn range(&self, placement: &Placement) -> Result<TimeRange, Refusal> {
        let length = placement.length.unwrap_or(self.usual.length);
        let end = placement.start.checked_add(length);
        let range = end.and_then(|end| TimeRange::new(placement.start, end));
        range.map_err(|_| "`length` must be longer than nothing".into())
    }

    /// Ставит клип поверх всего, что уже есть в его время: сделанное позже лежит выше.
    fn put(&mut self, spec: ClipSpec) -> Result<ClipId, Refusal> {
        let change = self.apply(EditorCommand::ConnectClip { spec })?;
        new_clip(&change).ok_or_else(|| "the clip did not get into the project".into())
    }

    fn keep(&mut self, id: MadeId, clip: ClipId, look: &Look) -> Result<(), Refusal> {
        let mut style = self.clip(clip)?.style().clone();
        look.put_on(&mut style);
        if style != *self.clip(clip)?.style() {
            self.apply(EditorCommand::SetClipStyle { clip, style })?;
        }
        self.made.insert(id, Made::Clip(clip));
        Ok(())
    }

    fn apply(&mut self, command: EditorCommand) -> Result<DocumentChange, Refusal> {
        let outcome = self.controller.apply(Place::MAIN, command);
        let outcome = outcome.map_err(|error| command_error_text(&error))?;
        Ok(outcome.change().clone())
    }

    fn document(&self) -> &Project {
        self.controller.document()
    }

    fn frame(&self) -> FrameSize {
        self.document().settings().frame_size()
    }

    fn path(&self, path: &str) -> PathBuf {
        self.folder.join(path)
    }

    fn clip_id(&self, id: MadeId) -> Result<ClipId, Refusal> {
        match self.made.get(&id) {
            Some(Made::Clip(clip)) => Ok(*clip),
            Some(Made::Object(_)) => Err("a tracked object is not a clip".into()),
            None => Err("this clip was never made".into()),
        }
    }

    fn clip(&self, clip: ClipId) -> Result<&Clip, Refusal> {
        let gone = "this clip is inside a graphic already: change it before gathering";
        self.document().clip(clip).ok_or_else(|| gone.into())
    }

    fn actor(&self, id: MadeId) -> Result<(ClipId, crate::model::motion::Subject), Refusal> {
        let clip = self.clip_id(id)?;
        let subject = self.clip(clip)?.motion_subject();
        Ok((clip, subject.ok_or("sound cannot move")?))
    }
}

fn look(options: &mut Taking) -> Result<Look, Refusal> {
    let at = options.point("at")?;
    let pivot = options.point("pivot")?;
    let mut numbers = Vec::new();
    for (name, parameter) in STYLE {
        if let Some(number) = options.number(name)? {
            numbers.push((parameter, number));
        }
    }
    Ok(Look {
        at: at.map(|[x, y]| MaskVector::new(x, y)),
        pivot: pivot.map(|[x, y]| MaskVector::new(x, y)),
        numbers,
    })
}

impl Look {
    fn put_on(&self, style: &mut ClipStyle) {
        for (parameter, number) in &self.numbers {
            parameter.write(style, *number);
        }
        if let Some(pivot) = self.pivot {
            style.pivot = pivot;
        }
        // Точка вращения нового клипа стоит в середине видимого, у графики и рисунка — тоже.
        if let Some(at) = self.at {
            style.put_pivot(at);
        }
    }
}

/// Главный из вставленных клипов: звук видео встаёт раньше него.
fn new_clip(change: &DocumentChange) -> Option<ClipId> {
    match change {
        DocumentChange::ClipInserted { clip, .. } => Some(*clip),
        // Картинка составного клипа первая, его звук — за ней.
        DocumentChange::CompoundFolded { clips, .. } => clips.first().copied(),
        DocumentChange::ClipsGrouped { group } => Some(*group),
        DocumentChange::Group(changes) => changes.iter().rev().find_map(new_clip),
        _ => None,
    }
}

fn new_object(change: &DocumentChange) -> Option<ObjectId> {
    match change {
        DocumentChange::ObjectTracked { object } => Some(*object),
        DocumentChange::Group(changes) => changes.iter().find_map(new_object),
        _ => None,
    }
}
