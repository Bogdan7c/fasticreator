//! Обход разобранного файла: группы раскрываются, соседние куски одной краски собираются в деталь.
use crate::{
    fonts::{Fonts, SpareFonts},
    names::{Names, readable},
    outline::tracks_of,
    paint::{growth, paint_of},
    picture::{Cap, Join, Line, Part, Picture, Skipped},
};
use figures::{Piece, Rule};
use std::collections::BTreeSet;
use usvg::{
    BlendMode, FillRule, Group, ImageHrefResolver, LineCap, LineJoin, Node, Options, Resolvers,
    Tree,
};

/// Больше деталей не станет собирать и сам автор, а каждая — своя дорожка и свой проход видеокарты.
/// Это предел безопасности, а не вкуса: рисунок сложнее повесил бы и монтаж, и кадр.
const MOST_PARTS: usize = 400;

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("the file is not a readable SVG: {0}")]
    Broken(#[from] usvg::Error),
    #[error("there is nothing to draw in the file")]
    Empty,
    #[error("the drawing has {0} parts, which is too many")]
    TooComplex(usize),
}

/// Читает SVG, в том числе сжатый. Буквы становятся контурами.
pub fn read(file: &[u8], fonts: &SpareFonts) -> Result<Picture, ReadError> {
    let fonts = Fonts::new(fonts);
    let resolvers = Resolvers {
        // Файл из сети не должен открывать чужие файлы на этом компьютере.
        image_href: ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
        font: &fonts,
    };
    let tree = Tree::from_data(file, &Options::default(), &resolvers)?;
    drop(resolvers);
    let mut reader = Reader {
        skipped: unread_in(file),
        ..Reader::default()
    };
    reader.group(tree.root(), &Inherited::default());
    let Reader { parts, skipped, .. } = reader;
    match parts.len() {
        0 => Err(ReadError::Empty),
        count if count > MOST_PARTS => Err(ReadError::TooComplex(count)),
        _ => Ok(Picture {
            size: [tree.size().width(), tree.size().height()].map(f64::from),
            parts,
            skipped,
            replaced_fonts: fonts.replaced(),
        }),
    }
}

/// То, что теряется ещё при разборе: в дереве от него не остаётся следа.
fn unread_in(file: &[u8]) -> BTreeSet<Skipped> {
    // Сжатый файл остаётся без этой проверки: картинка от неё не зависит.
    let text = String::from_utf8_lossy(file);
    let has = |marks: &[&str]| marks.iter().any(|mark| text.contains(mark));
    let signs = [
        (Skipped::Movement, has(&["<animate", "<set ", "@keyframes"])),
        (Skipped::Scripts, has(&["<script"])),
        (Skipped::Pictures, has(&["<image", "<foreignObject"])),
        // Деталь с размытием, у которой нет высоты, разбор выбрасывает целиком.
        (
            Skipped::Effects,
            has(&["filter=\"url(", "filter:url(", "filter: url("]),
        ),
    ];
    let found = signs.into_iter().filter(|(_, is_there)| *is_there);
    found.map(|(kind, _)| kind).collect()
}

/// Что деталь получает от групп, в которых лежит.
#[derive(Clone)]
struct Inherited {
    name: String,
    opacity: f32,
}

impl Default for Inherited {
    fn default() -> Self {
        Self {
            name: String::new(),
            opacity: 1.0,
        }
    }
}

#[derive(Default)]
struct Reader {
    parts: Vec<Part>,
    names: Names,
    skipped: BTreeSet<Skipped>,
    /// Последняя деталь ещё открыта для соседей: безымянный кусок той же краски ложится в неё.
    open_for: Option<String>,
}

impl Reader {
    fn group(&mut self, group: &Group, above: &Inherited) {
        let own = readable(group.id());
        let inherited = Inherited {
            name: if own.is_empty() {
                above.name.clone()
            } else {
                own
            },
            opacity: above.opacity * group.opacity().get(),
        };
        self.note_unsupported(group);
        self.open_for = None;
        for node in group.children() {
            match node {
                Node::Group(inner) => self.group(inner, &inherited),
                Node::Path(path) => self.path(path, &inherited, None),
                Node::Text(text) => {
                    let written: String = text.chunks().iter().map(|chunk| chunk.text()).collect();
                    let id = readable(text.id());
                    let name = if id.is_empty() { written } else { id };
                    self.open_for = None;
                    if !text.flattened().has_children() && !written_is_blank(text) {
                        self.skipped.insert(Skipped::Text);
                    }
                    self.letters(text.flattened(), &inherited, &name);
                    self.open_for = None;
                }
                Node::Image(_) => {
                    self.skipped.insert(Skipped::Pictures);
                }
            }
        }
        self.open_for = None;
    }

    /// Буквы одной надписи — одна деталь, если покрашены одинаково.
    fn letters(&mut self, group: &Group, above: &Inherited, name: &str) {
        let inherited = Inherited {
            opacity: above.opacity * group.opacity().get(),
            ..above.clone()
        };
        for node in group.children() {
            match node {
                Node::Group(inner) => self.letters(inner, &inherited, name),
                Node::Path(path) => self.path(path, &inherited, Some(name)),
                Node::Image(_) | Node::Text(_) => {
                    self.skipped.insert(Skipped::Pictures);
                }
            }
        }
    }

    fn note_unsupported(&mut self, group: &Group) {
        let is_cut = group.clip_path().is_some_and(|clip| {
            // Figma обрезает весь рисунок его же листом: такая обрезка ничего не прячет.
            let whole = clip.root().abs_bounding_box();
            let inside = group.abs_stroke_bounding_box();
            whole.zip(inside).is_none_or(|(whole, inside)| {
                const LEEWAY: f32 = 0.5;
                inside.left() < whole.left() - LEEWAY
                    || inside.top() < whole.top() - LEEWAY
                    || inside.right() > whole.right() + LEEWAY
                    || inside.bottom() > whole.bottom() + LEEWAY
                    || !is_box(clip.root())
            })
        });
        let signs = [
            (Skipped::Effects, !group.filters().is_empty()),
            (Skipped::Masks, group.mask().is_some() || is_cut),
            (Skipped::Blending, group.blend_mode() != BlendMode::Normal),
        ];
        let found = signs.into_iter().filter(|(_, is_there)| *is_there);
        self.skipped.extend(found.map(|(kind, _)| kind));
    }

    /// `lettering` — надпись, которой принадлежит этот контур.
    fn path(&mut self, path: &usvg::Path, above: &Inherited, lettering: Option<&str>) {
        if !path.is_visible() {
            return;
        }
        let onto = path.abs_transform();
        let mut paint = |paint: &usvg::Paint, opacity: f32| {
            paint_of(paint, opacity * above.opacity, onto, &mut self.skipped)
        };
        let fill = path
            .fill()
            .and_then(|fill| paint(fill.paint(), fill.opacity().get()));
        let line = path.stroke().and_then(|stroke| {
            let grown = growth(onto);
            let dashes = stroke.dasharray().unwrap_or_default().iter();
            Some(Line {
                paint: paint(stroke.paint(), stroke.opacity().get())?,
                width: f64::from(stroke.width().get()) * grown,
                join: match stroke.linejoin() {
                    LineJoin::Miter | LineJoin::MiterClip => Join::Sharp,
                    LineJoin::Round => Join::Round,
                    LineJoin::Bevel => Join::Cut,
                },
                cap: match stroke.linecap() {
                    LineCap::Butt => Cap::Flat,
                    LineCap::Round => Cap::Round,
                    LineCap::Square => Cap::Square,
                },
                dashes: dashes.map(|dash| f64::from(*dash) * grown).collect(),
                dash_shift: f64::from(stroke.dashoffset()) * grown,
            })
        });
        if fill.is_none() && line.is_none() {
            return;
        }
        let tracks = tracks_of(path.data(), onto);
        if tracks.is_empty() {
            return;
        }
        let piece = Piece {
            tracks,
            rule: match path.fill().map(usvg::Fill::rule) {
                Some(FillRule::EvenOdd) => Rule::EvenOdd,
                Some(FillRule::NonZero) | None => Rule::Winding,
            },
        };
        let own = readable(path.id());
        let family = lettering.map_or_else(|| above.name.clone(), str::to_owned);
        // Пять безымянных полосок одного цвета — одна деталь, а не пять дорожек.
        if own.is_empty()
            && self.open_for.as_ref() == Some(&family)
            && let Some(last) = self.parts.last_mut()
            && last.fill == fill
            && last.line == line
        {
            last.pieces.push(piece);
            return;
        }
        self.open_for = own.is_empty().then(|| family.clone());
        let wanted = if own.is_empty() { family } else { own };
        self.parts.push(Part {
            name: self.names.unique(&wanted),
            pieces: vec![piece],
            fill,
            line,
        });
    }
}

fn written_is_blank(text: &usvg::Text) -> bool {
    text.chunks()
        .iter()
        .all(|chunk| chunk.text().trim().is_empty())
}

/// Прямоугольник без поворота: углов у него четыре, и все стоят на его же рамке.
fn is_box(group: &Group) -> bool {
    let [Node::Path(path)] = group.children() else {
        return false;
    };
    let tracks = tracks_of(path.data(), path.abs_transform());
    let ([track], Some(bounds)) = (tracks.as_slice(), path.abs_bounding_box()) else {
        return false;
    };
    let near = |one: f64, other: f32| (one - f64::from(other)).abs() < 1e-3;
    track.knots.len() == 4
        && track.knots.iter().all(|knot| {
            let [x, y] = knot.at;
            (near(x, bounds.left()) || near(x, bounds.right()))
                && (near(y, bounds.top()) || near(y, bounds.bottom()))
        })
}
