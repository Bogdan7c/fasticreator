import os
import sys, pickle
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit
g=pickle.load(open(OUT+'/g5.pkl','rb')); g7=pickle.load(open(OUT+'/g7.pkl','rb'))
E=[
 ('FILM','Дорожка видео: рамка кадра с маленьким треугольником.',g['track_film'],'Film'),
 ('LOCK','Замок: дужка и корпус.',g['track_lock'],'Lock'),
 ('EYE','Видимость: глаз с зрачком.',g['track_eye'],'Eye'),
 ('VOLUME','Звук дорожки: динамик с двумя волнами.',g['track_volume'],'Volume'),
 ('MORE','Ещё: три точки.',g['track_more'],'More'),
 ('TEXT_TRACK','Дорожка текста: буквы «TI» с засечками.',g7['track_text'],'TextTrack'),
]
head='''//! Значки заголовков дорожек, измеренные по эталону 9.5.0.4050 (см. `docs/ui-parity-measurements.md`).
//!
//! Получены подгонкой штрихов под пиксели настоящего окна (`tools/icon-fit`); ошибка каждого
//! значка записана в `docs/icon-parity.md`. Координаты — в точках внутри рамки значка.

use crate::glyph::{Glyph, Part};
use crate::timeline_icons::TimelineIconKind;

'''
body=''.join(fit.rust(c,doc,e['parts'],e['stroke'],e['bbox'])+'\n' for c,doc,e,k in E)
match='''/// Значок для вида кнопки заголовка дорожки, если он уже описан таблицей.
pub fn for_kind(kind: TimelineIconKind) -> Option<&'static Glyph> {
    match kind {
'''+''.join(f'        TimelineIconKind::{k} => Some(&{c}),\n' for c,doc,e,k in E)+'''        _ => None,
    }
}

/// Все значки этого модуля по именам: по ним строится лист сверки с эталоном.
pub const ALL: &[(&str, &Glyph)] = &[
'''+''.join(f'    ("{c.lower()}", &{c}),\n' for c,doc,e,k in E)+'];\n'
open(REPO+'/crates/fasticut-ui/src/glyphs/track_header.rs','w').write(head+body+match)
