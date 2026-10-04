import os
import sys, pickle, copy
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit
g1=pickle.load(open(OUT+'/g1.pkl','rb')); g2=pickle.load(open(OUT+'/g2.pkl','rb'))
def mirror(parts,bbox):
    bx,by,bw,bh=bbox; cx=bx+bw/2
    out=copy.deepcopy(parts)
    for p in out:
        p.pop('alpha',None)
        for key in ('a','b','c'):
            if key in p: p[key]=(2*cx-p[key][0],p[key][1])
        if 'pts' in p: p['pts']=[(2*cx-x,y) for x,y in p['pts']]
        if p['k']=='arc': p['a0'],p['a1']=180-p['a1'],180-p['a0']
    return out
u=g1['undo']
E=[
 ('CURSOR','Стрелка выбора: контур курсора с хвостом.',g1['cursor'],'Cursor'),
 ('UNDO','Отмена: стрелка влево и петля вправо.',u,'Undo'),
 ('REDO','Повтор: зеркало отмены.',dict(parts=mirror(u['parts'],u['bbox']),stroke=u['stroke'],bbox=u['bbox']),'Redo'),
 ('SPLIT','Разрез: две скобки `][`, между ними зазор.',g1['split'],'Split'),
 ('SPLIT_LEFT','Разрез с удалением левой части: левая скобка приглушена и пунктирна.',g1['trimL'],'SplitLeft'),
 ('SPLIT_RIGHT','Разрез с удалением правой части: правая скобка приглушена и пунктирна.',g1['trimR'],'SplitRight'),
 ('DELETE','Корзина: крышка с ручкой и трапециевидный корпус.',g1['delete'],'Delete'),
 ('MARKER','Маркер: пятиугольник-«щит» остриём вниз.',g1['marker'],'Marker'),
 ('ADD','Плюс «добавить»: два толстых штриха.',g1['add'],None),
 ('CHEVRON_DOWN','Шеврон выпадающего списка.',g1['chevron'],None),
 ('MAGNET','Магнит главной дорожки: две «таблетки» с перемычкой и пазом.',g2['magnet'],'Magnet'),
 ('SNAP','Авто-привязка: блок с поперечным швом и лучами сверху и снизу.',g2['snap'],'Snap'),
 ('LINK','Связь клипов: два скоба-крюка и перемычка.',g2['link'],'Link'),
 ('MIC','Микрофон: капсула, чашка и ножка.',g2['mic'],'Mic'),
 ('ZOOM_OUT','Уменьшение масштаба: лупа с минусом.',g2['zoom_out'],'ZoomOut'),
 ('ZOOM_IN','Увеличение масштаба: лупа с плюсом.',g2['zoom_in'],'ZoomIn'),
 ('FIT_WIDTH','По ширине окна: линейка с засечками и маленькой лупой.',g2['fit_width'],'Fit'),
 ('PREVIEW_AXIS','Ось превью: две скобки, центральная линия и курсор.',g2['preview_axis'],'PreviewAxis'),
 ('CROP','Кадрирование: два сдвинутых угла рамки и стрелка.',g2['crop'],'Crop'),
]
head='''//! Значки тулбара таймлайна, измеренные по эталону 9.5.0.4050 (см. `docs/ui-parity-measurements.md`).
//!
//! Числа не подбирались на глаз: они получены подгонкой штрихов под пиксели настоящего окна
//! (`tools/icon-fit`), ошибка каждого значка записана в `docs/icon-parity.md`. Координаты — в
//! точках внутри рамки значка, формат описан в [`crate::glyph`].

use crate::glyph::{Glyph, Part};
use crate::timeline_icons::TimelineIconKind;

'''
body=''.join(fit.rust(c,doc,e['parts'],e['stroke'],e['bbox'])+'\n' for c,doc,e,k in E)
match='''/// Значок для вида кнопки тулбара, если он уже описан таблицей.
pub fn for_kind(kind: TimelineIconKind) -> Option<&'static Glyph> {
    match kind {
'''+''.join(f'        TimelineIconKind::{k} => Some(&{c}),\n' for c,doc,e,k in E if k)+'''        _ => None,
    }
}

/// Все значки этого модуля по именам: по ним строится лист сверки с эталоном.
pub const ALL: &[(&str, &Glyph)] = &[
'''+''.join(f'    ("{c.lower()}", &{c}),\n' for c,doc,e,k in E)+'];\n'
open(REPO+'/crates/fasticut-ui/src/glyphs/timeline_toolbar.rs','w').write(head+body+match)
