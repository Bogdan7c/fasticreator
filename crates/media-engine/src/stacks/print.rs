//! Отпечаток куска монтажа: меняется он — меняется и картинка.
//!
//! Ключи, титры и маски отвечают по времени, и сравнить их между собой нельзя. Поэтому каждый слой
//! опрашивается на каждом кадре куска теми же вопросами, что задаёт рендер, а в отпечаток идёт
//! запись ответов целиком. Новое поле слоя попадает в неё само, а новое поле клипа не даст собрать
//! программу, пока о нём не подумают: разбор клипа перечисляет поля поимённо.
//!
//! Время берётся от начала клипа: сам по себе момент монтажа на картинку не влияет.
use super::{StackGrid, StackPrint};
use crate::{
    cutouts::{Films, OpenFilm},
    fingerprint::{Fingerprint, SeenFile},
    render::{active_transition, wanted_by},
    steady::{CameraPath, SteadyFrame},
    time::{MediaRange, MediaTime},
    timeline::Retouch,
    timeline::{
        CopiesLook, CopyFormulas, Cutout, DustContent, DustLook, Effects, GuideLead, Level, Mask,
        MaskedEffect, Material, MediaSegment, Moment, Plate, TextContent, TextCount, Timeline,
        Transition, Veil, VideoEffect, VisualClip, VisualContent, VisualStyle, VisualTrack,
        cutouts_of,
    },
    veils,
};
use std::{
    collections::{BTreeSet, HashMap},
    fmt::{Debug, Write},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

/// Растёт, когда тот же монтаж рисуется иначе.
const VERSION: u32 = 1;

/// Опрашивает слои. Помнит то, что дорого узнавать дважды: живёт не дольше одной версии монтажа.
#[derive(Default)]
pub(crate) struct Printer {
    /// Каким каждый файл увидели. `None` — его нет на месте.
    files: HashMap<PathBuf, Option<SeenFile>>,
    veils: HashMap<*const Veil, String>,
    /// Плёнки с масками предметов: те, что покажут, когда всё готово.
    cutouts: HashMap<*const Cutout, Option<OpenFilm>>,
    /// Сколько длится кадр монтажа, который сейчас опрашивают: у составного клипа он свой.
    frame: MediaTime,
    /// Сколько времени этого монтажа проходит за один показанный кадр.
    shown: MediaTime,
    /// Монтажи, внутри которых он лежит, начиная с самого внешнего.
    above: Rc<[Level]>,
    /// Чего из встреченного ещё нет на диске.
    waits_for: BTreeSet<Absent>,
    /// Какой клип сейчас опрашивают.
    asked: u64,
}

/// Текст, который сразу уходит в отпечаток.
struct Record<'a>(&'a mut Fingerprint);

impl Write for Record<'_> {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0.add(text.as_bytes());
        Ok(())
    }
}

fn note(mark: &mut Fingerprint, answer: &impl Debug) {
    // Запись в память не бывает неудачной.
    let _ = write!(Record(mark), "{answer:?}");
}

/// Чего не хватило картинке. Почти всё это готовят впрок и кладут на диск: пока его нет, она другая.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Lack {
    /// Копия файла без шума или с прибавленными деталями.
    ImprovedCopy,
    SmoothFrame,
    /// Маска вырезанного предмета.
    ObjectMask,
    /// Накидка, которой закрыт предмет.
    Cover,
    /// Путь камеры без тряски.
    SteadyPath,
    /// Расчёт физики сорвался, и ждать его незачем. Узнаёт об этом тот, кто рисует: опрос слоёв о расчётах не спрашивает.
    Physics,
}

/// Чего и на каком клипе нет. Номер у клипа один на весь проект, поэтому клип внутри графики зовут так же, как и снаружи.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Absent {
    pub clip: u64,
    pub lack: Lack,
}

/// Из чего собран один кадр.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FramePrint {
    /// Прежний — прежней будет и картинка того же размера, хотя документ успели поправить в другом месте.
    pub print: StackPrint,
    pub lacking: BTreeSet<Lack>,
}

impl FramePrint {
    /// Опрашивает слои момента `at` и смотрит на файлы, поэтому окну здесь не место.
    pub fn of(timeline: &Timeline, at: MediaTime) -> Self {
        let mut printer = Printer::default();
        let prints = printer.moments(timeline, &[at]);
        Self {
            print: prints.last().copied().unwrap_or(StackPrint(0)),
            lacking: printer.waits_for.iter().map(|own| own.lack).collect(),
        }
    }
}

impl Printer {
    /// Отпечатки куска `part` для каждой высоты: первый — пустой холст, последний — все дорожки.
    /// Дорожка, которой в куске нет, отпечатка не меняет.
    pub(crate) fn part(&mut self, timeline: &Timeline, part: i64) -> Vec<StackPrint> {
        self.moments(
            timeline,
            &StackGrid::of(timeline).moments(part, timeline.duration),
        )
    }

    fn moments(&mut self, timeline: &Timeline, moments: &[MediaTime]) -> Vec<StackPrint> {
        let mut mark = Fingerprint::default();
        mark.add(&VERSION.to_le_bytes());
        note(
            &mut mark,
            &(timeline.canvas, timeline.material_frame, moments.len()),
        );
        self.frame = timeline.frame_rate.frame_start(1);
        self.shown = self.frame;
        self.above = Rc::default();
        let mut prints = vec![StackPrint(mark.number())];
        for track in &timeline.visual_tracks {
            for (number, at) in moments.iter().enumerate() {
                self.track(&mut mark, track, *at, number);
            }
            prints.push(StackPrint(mark.number()));
        }
        prints
    }

    /// Чего не хватило кускам, опрошенным с прошлого раза.
    pub(crate) fn takes_absent(&mut self) -> BTreeSet<Absent> {
        std::mem::take(&mut self.waits_for)
    }

    /// Не хватило ли им чего-нибудь.
    pub(crate) fn takes_wait(&mut self) -> bool {
        !self.takes_absent().is_empty()
    }

    fn wait(&mut self, is_ready: bool, lack: Lack) {
        if !is_ready {
            let clip = self.asked;
            self.waits_for.insert(Absent { clip, lack });
        }
    }

    fn track(&mut self, mark: &mut Fingerprint, track: &VisualTrack, at: MediaTime, frame: usize) {
        if let Some((transition, sides)) = active_transition(track, at) {
            note(mark, &("transition", frame));
            transition_print(mark, transition, at);
            for side in sides {
                match side {
                    Some(clip) => self.clip(mark, clip, at),
                    None => mark.add(b"empty side"),
                }
            }
            return;
        }
        for clip in track.clips.iter().filter(|clip| clip.range.contains(at)) {
            note(mark, &("clip", frame));
            self.clip(mark, clip, at);
        }
    }

    fn clip(&mut self, mark: &mut Fingerprint, clip: &VisualClip, at: MediaTime) {
        let outer = std::mem::replace(&mut self.asked, clip.id);
        self.inside_clip(mark, clip, at);
        self.asked = outer;
    }

    fn inside_clip(&mut self, mark: &mut Fingerprint, clip: &VisualClip, at: MediaTime) {
        let VisualClip {
            // Номер и границы клипа на картинку не влияют, пока он виден.
            id: _,
            range,
            content,
            style,
            effects,
            masks,
            veil,
            matte,
            pins,
            fall,
            copies,
            steady,
            blend,
            shutter,
            // Посчитанное входит в отпечаток тем, каким клип от него стал.
            reckoning,
        } = clip;
        let passed = at.saturating_sub(range.start);
        let above = self.above.clone();
        let now = Moment::inside(at, &above, 0.0);
        let style: VisualStyle = style.visual_at(now);
        note(mark, &(style, blend));
        if style.opacity <= 0.0 {
            return;
        }
        if let Some(reckoning) = reckoning {
            // Без силуэта, о который стукаются, место клипа другое, сколько бы раз его ни досчитали.
            self.waits_for.extend(reckoning.absent());
        }
        if let Some((shutter, open)) = shutter.zip(clip.open_shutter(at, self.shown)) {
            note(
                mark,
                &(
                    "shutter",
                    shutter.most_samples,
                    open.start.saturating_sub(at),
                ),
            );
            for moment in during(open) {
                let away = moment.saturating_sub(at).ticks() as f64;
                let moment =
                    Moment::inside(moment, &above, away / self.shown.ticks().max(1) as f64);
                note(mark, &clip.style.visual_at(moment));
                if let Some(pins) = pins {
                    note(mark, &pins.pins_at(moment));
                }
                if let Some(fall) = fall {
                    note(mark, &fall.fall_at(moment));
                }
                if let Some(copies) = copies {
                    copies_print(mark, copies.copies_at(moment), copies.lead_at(moment));
                }
                match content {
                    VisualContent::Text(content) => text_print(mark, content, moment),
                    VisualContent::Shape(shape) if shape.changes() => note(mark, &shape.at(moment)),
                    VisualContent::Dust(dust) => note(mark, &dust.clock(moment)),
                    VisualContent::Matter(own) => note(mark, &own.0.matter_at(moment)),
                    _ => {}
                }
            }
        }
        match content {
            VisualContent::Media(segment) => {
                if let Some(parts) = &segment.parts {
                    note(mark, &parts.parts_at(now));
                }
                self.media(mark, segment, (at, passed), range.contains(at));
                self.smooth(mark, clip, segment, passed);
                self.wait(*steady != CameraPath::Awaited, Lack::SteadyPath);
                if let Some(steadied) = steady.ready() {
                    note(mark, &steadied.aspect());
                    if let Some(frame) = steadied.frame_at(segment.source_time(passed)) {
                        steady_print(mark, frame);
                    }
                }
            }
            VisualContent::Text(content) => text_print(mark, content, now),
            VisualContent::Shape(shape) => note(mark, &("shape", shape.at(now))),
            VisualContent::Dust(dust) => {
                dust_print(mark, dust, now);
                // На кого садятся и с кого летят, записано и в самих шагах, но готовы ли маски этих клипов, по шагам не видно: без маски
                // снег пролетел бы сквозь человека, и такой кадр остался бы на диске навсегда.
                let around = dust.neighbours();
                for tracks in [
                    &around.picture,
                    &around.hides,
                    &around.lands_on,
                    &around.born_on,
                ] {
                    for track in tracks {
                        self.track(mark, track, at, 0);
                    }
                    mark.add(b"particle neighbours end");
                }
            }
            VisualContent::Matter(own) => note(mark, &("matter", own.0.matter_at(now))),
            VisualContent::Plate(plate) => {
                note(mark, &("plate", plate.sides));
                self.plate(mark, clip, plate, passed);
            }
            VisualContent::Adjustment => mark.add(b"adjustment"),
            VisualContent::Missing => mark.add(b"missing"),
        }
        let effects = effects.at(now);
        if !effects.is_empty() {
            // Эффект может двигаться сам: часы у него свои, от начала клипа.
            note(mark, &passed);
        }
        for effect in effects.iter() {
            effect_print(mark, effect);
        }
        masks_print(mark, masks, now);
        if let VisualContent::Media(segment) | VisualContent::Plate(Plate { segment, .. }) = content
        {
            self.cutouts(mark, clip, segment, at);
        }
        if let Some(pins) = pins {
            note(mark, &("pins", pins.pins_at(now)));
        }
        if let Some(fall) = fall {
            note(mark, &("fall", fall.fall_at(now)));
        }
        if let Some(copies) = copies {
            mark.add(b"copies");
            copies_print(mark, copies.copies_at(now), copies.lead_at(now));
        }
        if let Some(matte) = matte {
            note(mark, &("matte", matte.reading, matte.is_inverted));
            for track in &matte.tracks {
                self.track(mark, track, at, 0);
            }
            mark.add(b"matte end");
        }
        if let Some((veil, sight)) = veil.as_ref().zip(style.veil)
            && (sight.hides || sight.settles)
        {
            let name = self.veil(veil);
            note(mark, &name);
        }
    }

    /// Силуэты этих дорожек в один момент.
    pub(crate) fn sight(&mut self, mark: &mut Fingerprint, tracks: &[VisualTrack], at: MediaTime) {
        for track in tracks {
            self.track(mark, track, at, 0);
        }
    }

    /// Какой кадр файла вырезан из места под него. Без предмета форма одна на все кадры.
    fn plate(
        &mut self,
        mark: &mut Fingerprint,
        clip: &VisualClip,
        plate: &Plate,
        passed: MediaTime,
    ) {
        let takes = cutouts_of(clip);
        if takes.is_empty() {
            return;
        }
        let moment = plate.segment.source_time(passed);
        note(mark, &(moment, &plate.segment.material));
        for takes in &takes {
            note(mark, &takes.at(moment).collect::<Vec<_>>());
        }
    }

    /// `is_inside` — клип виден по праву, а не выглядывает из-за края ради перехода.
    fn media(
        &mut self,
        mark: &mut Fingerprint,
        segment: &MediaSegment,
        // Момент монтажа и сколько прошло от начала клипа.
        (outside, passed): (MediaTime, MediaTime),
        is_inside: bool,
    ) {
        let MediaSegment {
            material,
            source_start,
            pace,
            // Высота голоса — дело звука.
            pitch: _,
            frames,
            profile,
            retouch: _,
            // Их записывает `clip`: у них своё время — время клипа, а не материала.
            parts: _,
        } = segment;
        note(mark, &(segment.source_time(passed), profile));
        if frames.looks_around() {
            // Соседние кадры зависят от скорости вокруг этого места.
            note(mark, &(frames, source_start, pace, passed));
        }
        match material {
            Material::Silence => {}
            Material::File(path) => {
                let file = self.file(path);
                mark.add(&file.to_le_bytes());
                let retouch = segment.retouched();
                if retouch != Retouch::default() {
                    // Пока улучшенный материал не готов, в кадре прежний.
                    let next = passed.saturating_add(self.frame);
                    let [one, other] = [passed, next].map(|at| segment.source_time(at));
                    let used = MediaRange::new(one.min(other), one.max(other));
                    let is_ready = retouch.is_ready(path, used);
                    note(mark, &("retouch", retouch.mark(), is_ready));
                    self.wait(is_ready, Lack::ImprovedCopy);
                }
            }
            Material::Montage(inner) => {
                let at = inner.shown_moment(segment.source_time(passed), is_inside);
                note(mark, &("montage", inner.canvas, inner.material_frame));
                let usual = inner.frame_rate.frame_start(1);
                let outer = (self.frame, self.shown);
                let level = Level {
                    at: outside,
                    frame: self.shown,
                };
                let own = self.above.iter().copied().chain([level]).collect();
                let above = std::mem::replace(&mut self.above, own);
                self.frame = usual;
                self.shown = segment.frame_inside(passed, self.shown, usual);
                for track in &inner.visual_tracks {
                    self.track(mark, track, at, 0);
                }
                (self.frame, self.shown) = outer;
                self.above = above;
                mark.add(b"montage end");
            }
        }
    }

    /// Готов ли плавный кадр: пока его нет, видно смешение соседних.
    fn smooth(
        &mut self,
        mark: &mut Fingerprint,
        clip: &VisualClip,
        segment: &MediaSegment,
        passed: MediaTime,
    ) {
        let Material::File(file) = &segment.material else {
            return;
        };
        if let Some((shelf, wanted)) = wanted_by(clip, segment, passed, self.frame) {
            let is_ready = shelf.has(file, segment.retouched().mark(), wanted);
            note(mark, &("smooth", wanted, is_ready));
            self.wait(is_ready, Lack::SmoothFrame);
        }
    }

    /// Отпечаток файла. Пропавший файл — тоже ответ: слоя в кадре тогда нет.
    fn file(&mut self, path: &Path) -> u64 {
        let seen = self.files.entry(path.to_owned());
        let seen = seen.or_insert_with(|| SeenFile::of(path).ok());
        seen.as_ref().map_or(0, SeenFile::number)
    }

    /// Файлы, по которым считали отпечаток, какими их увидели.
    pub(super) fn seen_files(&self) -> impl Iterator<Item = &SeenFile> {
        self.files.values().flatten()
    }

    /// Те же ли ещё файлы, по которым считали отпечаток. Ходит на диск.
    pub(crate) fn check_files(&self) -> crate::error::Result<()> {
        self.seen_files().try_for_each(SeenFile::check)
    }

    /// Готовы ли на этом кадре вырезанные предметы: без них клип виден целиком.
    fn cutouts(
        &mut self,
        mark: &mut Fingerprint,
        clip: &VisualClip,
        segment: &MediaSegment,
        at: MediaTime,
    ) {
        let moment = segment.source_time(at.saturating_sub(clip.range.start));
        let takes = cutouts_of(clip);
        for (cutout, _) in takes.iter().flat_map(|takes| takes.at(moment)) {
            let known = self.cutouts.entry(Arc::as_ptr(cutout));
            let film = known.or_insert_with(|| {
                let films = Films::of(cutout).ok()?;
                OpenFilm::open(&films.fine.unwrap_or(films.rough))
            });
            let seen = |moment| film.as_ref().and_then(|film| film.seen_at(moment));
            let own = seen(moment);
            // Край успокаивают по соседям: когда они появятся, кадр станет другим.
            let neighbours = own.map(|own| {
                let earlier = own.start.saturating_sub(MediaTime::from_ticks(1));
                [earlier, own.end].map(|moment| seen(moment).is_some())
            });
            note(mark, &("cutout", neighbours));
            self.wait(own.is_some(), Lack::ObjectMask);
        }
    }

    /// Имя накидки и то, готова ли она: без неё слой ничем не закрыт.
    fn veil(&mut self, veil: &Arc<Veil>) -> String {
        const NOT_READY: &str = "not ready";
        let known = self.veils.entry(Arc::as_ptr(veil));
        let name = known.or_insert_with(|| match veils::settled_file(veil) {
            Some(file) => file.display().to_string(),
            None => NOT_READY.to_owned(),
        });
        let name = name.clone();
        self.wait(name != NOT_READY, Lack::Cover);
        name
    }
}

/// Моменты, по которым узнаётся движение за выдержку. Ключи стоят на границах кадров, поэтому между
/// этими моментами оно плавное.
fn during(open: MediaRange) -> impl Iterator<Item = MediaTime> {
    const PARTS: i64 = 8;
    let length = open.duration().ticks();
    (0..=PARTS).map(move |part| {
        let since = MediaTime::from_ticks(length * part / PARTS);
        open.start.saturating_add(since)
    })
}

/// Позы волны, чужая фигура и записи формул — тысячи чисел на каждый момент каждого кадра. Они идут в отпечаток
/// как есть, а словами записано только остальное.
fn copies_print(mark: &mut Fingerprint, mut look: CopiesLook, lead: Option<GuideLead>) {
    for wave in std::mem::take(&mut look.waves) {
        note(mark, &("wave", wave.order, wave.poses.len()));
        mark.add(bytemuck::cast_slice(&wave.poses));
    }
    if let Some(guide) = look.arrangement.guide() {
        note(mark, &("guide", guide.segments().len()));
        mark.add(bytemuck::cast_slice(guide.segments()));
    }
    let CopyFormulas {
        offset,
        turn,
        size,
        opacity,
    } = &mut look.formulas;
    for formula in [offset, turn, size, opacity].into_iter().flatten() {
        for course in &mut formula.courses {
            note(mark, &("course", course.samples.len()));
            mark.add(bytemuck::cast_slice(&course.samples));
            course.samples = [].into();
        }
    }
    note(mark, &look);
    if let Some(lead) = lead {
        note(mark, &("lead", lead));
    }
}

fn steady_print(mark: &mut Fingerprint, frame: &SteadyFrame) {
    let SteadyFrame {
        from,
        turn,
        bends,
        rim,
    } = frame;
    note(mark, &(from, turn, rim));
    // Сдвигов больше тысячи на кадр: записывать их словами было бы долго.
    mark.add(bytemuck::cast_slice(bends.as_flattened()));
}

fn transition_print(mark: &mut Fingerprint, transition: &Transition, at: MediaTime) {
    let Transition {
        // Кто по сторонам, видно по самим клипам.
        sides: _,
        range,
        settings,
        cost: _,
    } = transition;
    note(mark, &(at.saturating_sub(range.start), range.duration()));
    note(mark, &(settings.effect().fingerprint(), settings.values()));
}

fn effect_print(mark: &mut Fingerprint, masked: &MaskedEffect) {
    let MaskedEffect {
        effect,
        masks,
        // Чья это правка, картинке безразлично.
        origin: _,
    } = masked;
    match effect {
        VideoEffect::Catalog {
            settings,
            // Цена режет работу на части, а не меняет её итог.
            cost: _,
            head_start,
            past,
        } => {
            let print = settings.effect().fingerprint();
            // Сама память процессору не видна, но одинаковое прошлое всегда приводит к одному и тому же.
            let past = past.as_ref().map(|past| (past.0.print(), past.0.clock()));
            note(mark, &(print, settings.values(), head_start, past));
        }
        VideoEffect::Lut {
            table,
            input,
            strength,
        } => note(mark, &("lut", table.print(), input, strength)),
        VideoEffect::Ripples { waves, look } => note(mark, &("ripples", waves.0.flow(), look)),
        VideoEffect::SideBySide(effects) => {
            note(mark, &("side by side", effects.len()));
            for effect in effects {
                effect_print(mark, effect);
            }
        }
        VideoEffect::Stencil(level) => note(mark, &("stencil", level)),
    }
    note(mark, masks);
}

fn masks_print(mark: &mut Fingerprint, masks: &Effects<Mask>, at: Moment<'_>) {
    let masks = masks.at(at);
    if !masks.is_empty() {
        note(mark, &masks);
    }
}

/// Частицы помнят прошлое, поэтому в отпечатке — все шаги до этого кадра.
fn dust_print(mark: &mut Fingerprint, content: &DustContent, at: Moment<'_>) {
    let clock = content.clock(at);
    let history = content.read(clock.step, at, |history| history.print(clock.step));
    let look = content.look_at(at);
    mark.add(bytemuck::cast_slice(look.colors.as_slice()));
    let DustLook {
        shape,
        size,
        size_random,
        size_end,
        fade_in,
        fade_out,
        stretch,
        spin,
        tumble,
        softness,
        depth_blur,
        depth,
        camera,
        coloring,
        colors: _,
        opacity,
        stands_at,
        hides_from,
    } = look;
    note(mark, &("dust", content.plan(at), clock, history));
    note(
        mark,
        &(shape, size, size_random, size_end, fade_in, fade_out),
    );
    note(mark, &(stretch, spin, tumble, softness, depth_blur));
    note(mark, &(depth, camera, coloring, opacity));
    note(mark, &(stands_at, hides_from));
    note(mark, &content.picture_place(at));
}

fn text_print(mark: &mut Fingerprint, content: &TextContent, at: Moment<'_>) {
    let content = &*content.shown_at(at);
    let TextContent {
        digits,
        // Бегущее число уже подставлено в текст.
        counting: _,
        text,
        font,
        parts,
        alignment,
        placement,
        look,
        motion,
        word_starts: _,
    } = content;
    note(mark, &(text, font, parts, alignment, placement, digits));
    note(mark, &(look.at(at), content.spoken_word(at.at)));
    if let Some(motion) = motion {
        // Сколько строк выйдет, решит вёрстка. Движению хватает и приблизительного счёта: другое
        // движение даст другие позы при любом числе частей.
        let count = TextCount {
            letters: text.chars().count(),
            words: text.split_whitespace().count(),
            lines: text.lines().count(),
            scale: 1.0,
        };
        note(mark, &(motion.poses_at(at, &count), motion.most_blur(at)));
        note(mark, &motion.fall_at(at, &count));
    }
}
