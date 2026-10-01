import os
import sys, time, pickle
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit, ico
D='docs/references/capcut-local/screenshots'
EFF=D+'/effects-catalog-1360x780-9.5.0.4050.png'
TXT=D+'/text-selected-1360x780-9.5.0.4050.png'
TRN=D+'/transitions-catalog-1360x780-9.5.0.4050.png'
DBG=D+'/captions-tab-active-en-1360x780-9.5.0.4050.png'
def bgat(f): return ico.lum(ico.load(f,'1x1+22+42')[(22,42)])
g3=pickle.load(open(OUT+'/g3.pkl','rb'))
def shift(pts,dx,dy=0): return [(x+dx,y+dy) for x,y in pts]
star=[p for p in g3['tab_effects']['parts'] if p['k']=='loop'][0]['pts']
trL=[p for p in g3['tab_transitions']['parts'] if p['k']=='loop']
def B(a,b,rad=0.0,alpha=1.0): return dict(k='block',a=a,b=b,rad=rad,alpha=alpha,free_alpha=alpha<1.0)
def CUTB(a,b): return dict(k='block',a=a,b=b,rad=0.0,cut=True)
CYAN=136.7
SPECS={
 'tab_media_rest':dict(file=EFF,bbox=(44,44,18,14),stroke=1.4,bg=bgat(EFF),fg=200,parts=[dict(k='loop',pts=[(45.3,44.9),(60.8,44.9),(60.8,56.9),(45.3,56.9)]),dict(k='fill',pts=[(51.2,48.8),(51.2,53.2),(55.2,51.0)])]),
 'tab_effects_active':dict(file=EFF,bbox=(262,42,17,18),stroke=1.4,bg=bgat(EFF),fg=CYAN,parts=[dict(k='fill',pts=shift(star,41))]),
 'tab_text_active':dict(file=TXT,bbox=(162,44,17,14),stroke=1.4,bg=bgat(TXT),fg=CYAN,parts=[B((162.9,44.0),(173.0,46.1)),B((166.3,46.0),(169.0,56.2)),B((164.8,56.0),(170.6,58.0)),B((174.2,44.0),(179.0,46.1)),B((175.1,46.0),(178.0,56.2)),B((174.2,56.0),(179.0,58.0)),B((162.9,46.0),(164.0,47.2)),B((171.9,46.0),(173.0,47.2))]),
 'tab_transitions_active':dict(file=TRN,bbox=(314,44,16,14),stroke=1.4,bg=bgat(TRN),fg=CYAN,parts=[dict(k='fill',pts=[(314.2,44.2),(314.2,52.6),(322.3,49.6)]),dict(k='path',pts=[(314.5,52.0),(314.5,57.6),(321.8,50.4)]),dict(k='fill',pts=[(329.8,57.8),(329.8,48.4),(323.5,51.8)]),dict(k='path',pts=[(329.5,49.0),(329.5,44.3),(322.6,50.6)])]),
 'tab_captions_active':dict(file=DBG,bbox=(333,44,17,14),stroke=1.4,bg=bgat(DBG),fg=CYAN,parts=[B((333.7,44.5),(349.3,57.5),1.0),CUTB((336.0,51.1),(346.5,53.0)),CUTB((336.0,53.1),(337.6,54.8)),CUTB((338.8,53.2),(347.5,54.8))]),
}
if __name__=='__main__':
    only=[a for a in sys.argv[1:] if not a.startswith('-') and not a.isdigit()] or list(SPECS)
    out={}
    for name in only:
        s=SPECS[name]; b=s['bbox']; region=(b[0]-3,b[1]-3,b[2]+6,b[3]+6)
        spec=dict(s,region=region)
        t=time.time(); parts,stroke,loss,rmse,ref,cov=fit.fit(spec,verbose=False,restarts=int(sys.argv[sys.argv.index('--restarts')+1]) if '--restarts' in sys.argv else 0)
        print(f'### {name} rmse={rmse:.3f} stroke={stroke:.2f} ({time.time()-t:.1f}s)')
        if '-v' in sys.argv: fit.show(ref,cov,region)
        out[name]=dict(rmse=rmse,stroke=stroke,parts=parts,bbox=b)
    pickle.dump(out,open(OUT+'/g6.pkl','wb'))
