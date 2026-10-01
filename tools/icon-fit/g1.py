import os
import sys, time, json
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit
SEL='docs/references/capcut-local/screenshots/selected-video-1360x780-fresh-9.5.0.4050.png'
EMP='docs/references/capcut-local/screenshots/empty-project-en-1360x780-9.5.0.4050.png'
def pad(b,n=2): return (b[0]-n,b[1]-n,b[2]+2*n,b[3]+2*n)
def mirror_parts(parts, cx):
    import copy
    out=copy.deepcopy(parts)
    for p in out:
        for key in ('a','b','c'):
            if key in p: p[key]=(2*cx-p[key][0],p[key][1])
        if 'pts' in p: p['pts']=[(2*cx-x,y) for x,y in p['pts']]
        if p['k']=='arc': p['a0'],p['a1']=180-p['a1'],180-p['a0']
    return out
undo=[dict(k='path',pts=[(133.0,447.2),(129.6,451.0),(133.0,454.8)]),dict(k='path',pts=[(129.6,451.0),(137.5,451.0)]),dict(k='arc',c=(137.5,455.0),r=4.0,a0=-90,a1=90),dict(k='path',pts=[(137.5,459.0),(129.6,459.0)])]
SPECS={
 'add':dict(file=EMP,bbox=(19,448,12,12),stroke=2.0,parts=[dict(k='line',a=(19,454),b=(31,454)),dict(k='line',a=(25,448),b=(25,460))]),
 'chevron':dict(file=SEL,bbox=(85,453,7,4),stroke=1.5,parts=[dict(k='path',pts=[(85.5,453.6),(88.5,456.6),(91.5,453.6)])]),
 'cursor':dict(file=SEL,bbox=(60,447,12,14),stroke=1.4,parts=[dict(k='loop',pts=[(61.5,447.4),(61.9,458.0),(65.6,458.0),(66.4,460.3),(69.4,459.2),(67.9,455.3),(71.4,453.7)])]),
 'undo':dict(file=SEL,bbox=(129,447,12,13),stroke=1.4,parts=undo),
 'redo':dict(file=SEL,bbox=(165,447,12,13),stroke=1.5,parts=[dict(p,alpha=0.35,free_alpha=True) for p in mirror_parts(undo,153.0)]),
 'split':dict(file=SEL,bbox=(201,448,12,12),stroke=2.0,parts=[dict(k='path',pts=[(201.5,449),(205,449),(205,459),(201.5,459)]),dict(k='path',pts=[(212.5,449),(209,449),(209,459),(212.5,459)])]),
 'trimL':dict(file=SEL,bbox=(238,448,11,12),stroke=2.0,parts=[dict(k='path',pts=[(237.5,449),(241,449)],alpha=0.4,free_alpha=True),dict(k='path',pts=[(237.5,459),(241,459)],alpha=0.4,free_alpha=True),dict(k='block',a=(240,449),b=(242,451.0),alpha=0.4,free_alpha=True),dict(k='block',a=(240,452.6),b=(242,455.4),alpha=0.4,free_alpha=True),dict(k='block',a=(240,457),b=(242,459.0),alpha=0.4,free_alpha=True),dict(k='path',pts=[(248.5,449),(245,449),(245,459),(248.5,459)])]),
 'trimR':dict(file=SEL,bbox=(273,448,11,12),stroke=2.0,parts=[dict(k='path',pts=[(273.5,449),(277,449),(277,459),(273.5,459)]),dict(k='path',pts=[(284.5,449),(281,449)],alpha=0.4,free_alpha=True),dict(k='path',pts=[(284.5,459),(281,459)],alpha=0.4,free_alpha=True),dict(k='block',a=(280,449),b=(282,451.0),alpha=0.4,free_alpha=True),dict(k='block',a=(280,452.6),b=(282,455.4),alpha=0.4,free_alpha=True),dict(k='block',a=(280,457),b=(282,459.0),alpha=0.4,free_alpha=True)]),
 'delete':dict(file=SEL,bbox=(308,447,14,14),stroke=1.5,parts=[dict(k='line',a=(308.4,450.5),b=(321.6,450.5)),dict(k='block',a=(312.5,447),b=(317.5,449)),dict(k='path',pts=[(311.3,451.5),(311.6,458.5),(313,460.0),(317,460.0),(318.4,458.5),(319.7,451.5)])]),
 'marker':dict(file=SEL,bbox=(345,447,12,14),stroke=1.5,parts=[dict(k='loop',pts=[(346.5,447.7),(355.5,447.7),(355.5,455.0),(351.0,459.3),(346.5,455.0)])]),
}
if __name__=='__main__':
    only=[a for a in sys.argv[1:] if not a.startswith('-')] or list(SPECS)
    out={}
    for name in only:
        s=SPECS[name]; spec=dict(s,region=pad(s['bbox']))
        t=time.time(); parts,stroke,loss,rmse,ref,cov=fit.fit(spec,verbose=False)
        print(f'### {name} rmse={rmse:.3f} stroke={stroke:.2f} ({time.time()-t:.1f}s)')
        fit.show(ref,cov,spec['region']) if '-v' in sys.argv or rmse>0.06 else None
        out[name]=dict(rmse=rmse,stroke=stroke,parts=parts,bbox=s['bbox'])
    import pickle; pickle.dump(out,open(OUT+'/g1.pkl','wb'))
