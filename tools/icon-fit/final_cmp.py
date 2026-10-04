import os
import sys, json, pickle
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import numpy as np, ico
import g1, g2, g3, g4, g5, g6, g7, g8
def alpha(path,x,y,w,h,bg,fg):
    px=ico.load(path,f'{w}x{h}+{x}+{y}')
    if fg=='auto': fg=max(ico.lum(v) for v in px.values())
    return np.array([[np.clip((ico.lum(px[(x+i,y+j)])-bg)/(fg-bg),0,1.2) for i in range(w)] for j in range(h)])
MAP={}
def add(mod,pairs):
    for spec,name in pairs: MAP[name]=(mod.SPECS[spec],spec)
add(g1,[('cursor','cursor'),('undo','undo'),('split','split'),('trimL','split_left'),('trimR','split_right'),('delete','delete'),('marker','marker'),('add','add'),('chevron','chevron_down')])
add(g2,[(n,n) for n in ['magnet','snap','link','mic','zoom_out','zoom_in','fit_width','preview_axis','crop']])
add(g3,[('tab_media','media_active'),('tab_audio','audio'),('tab_text','text'),('tab_stickers','stickers'),('tab_effects','effects'),('tab_transitions','transitions'),('tab_captions','captions')])
add(g6,[('tab_media_rest','media'),('tab_effects_active','effects_active'),('tab_text_active','text_active'),('tab_transitions_active','transitions_active'),('tab_captions_active','captions_active')])
add(g4,[(n,n) for n in ['layout','keyboard','minimize','maximize','close','menu_bars','play','fit_frame']])
add(g5,[('track_film','film'),('track_lock','lock'),('track_eye','eye'),('track_volume','volume'),('track_more','more')])
add(g7,[('track_text','text_track'),('lib_sort','sort'),('lib_filter','filter'),('lib_search','search')])
add(g8,[('pause','pause'),('reset','reset')])
cells={c['name']:c for c in json.load(open('/tmp/fasticut-icon-sheet/cells.json'))}
rows={}
for name,(spec,sname) in MAP.items():
    c=cells[name]; bx,by,bw,bh=spec['bbox']; pad=2
    a=alpha(spec['file'],bx-pad,by-pad,bw+2*pad,bh+2*pad,spec.get('bg',38),spec.get('fg',200))
    b=alpha('/tmp/fasticut-icon-sheet/sheet.png',c['x']-pad,c['y']-pad,bw+2*pad,bh+2*pad,38,200)
    rows[name]=dict(rmse=float(np.sqrt(((a-b)**2).mean())),file=spec['file'],bbox=spec['bbox'])
pickle.dump(rows,open(OUT+'/final_rmse.pkl','wb'))
if __name__=='__main__':
    for n,r in sorted(rows.items(),key=lambda t:-t[1]['rmse']): print(f"{n:22s} {r['rmse']:.3f}")
