import os
import sys, time, pickle, math
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit, ico
EMP='docs/references/capcut-local/screenshots/empty-project-en-1360x780-9.5.0.4050.png'
bgm=ico.lum(ico.load(EMP,'1x1+22+42')[(22,42)])
CY=dict(bg=bgm,fg=136.7)
GR=dict(bg=bgm,fg=200)
def B(a,b,rad=0.0,alpha=1.0): return dict(k='block',a=a,b=b,rad=rad,alpha=alpha,free_alpha=alpha<1.0)
def L(a,b,w=1.4,alpha=1.0): return dict(k='line',a=a,b=b,w=w,alpha=alpha,free_alpha=alpha<1.0)
def P(pts,alpha=1.0): return dict(k='path',pts=pts,alpha=alpha,free_alpha=alpha<1.0)
def star(cx,cy,R,r,rot,n=5):
    pts=[]
    for i in range(2*n):
        a=math.radians(rot+i*180/n); rad=R if i%2==0 else r
        pts.append((cx+rad*math.cos(a),cy+rad*math.sin(a)))
    return pts
SPECS={
 'tab_media':dict(file=EMP,bbox=(24,44,18,14),stroke=1.5,**CY,parts=[B((24.7,44.4),(41.3,57.6),1.5),dict(k='fill',pts=[(31.6,48.6),(31.6,53.4),(35.6,51.0)],cut=True)]),
 'tab_audio':dict(**GR,file=EMP,bbox=(74,43,16,16),stroke=1.5,parts=[dict(k='arc',c=(82.0,51.0),r=7.2,a0=-35,a1=268),dict(k='ring',c=(80.9,50.6),r=1.7),L((83.4,44.2),(83.4,51.0),1.4),P([(83.4,44.0),(86.2,45.0),(87.6,48.0)])]),
 'tab_text':dict(**GR,file=EMP,bbox=(123,44,16,14),stroke=1.3,parts=[P([(23.4+100,46.4),(23.4+100,45.4),(32.0+100,45.4),(32.0+100,46.4)]),L((27.9+100,45.5),(27.9+100,56.6),1.2),L((126.2,56.4),(129.8,56.4),1.3),L((134.6,45.4),(138.6,45.4),1.3),L((136.6,45.5),(136.6,56.5),1.2),L((134.6,56.4),(138.6,56.4),1.3)]),
 'tab_stickers':dict(**GR,file=EMP,bbox=(172,43,16,16),stroke=1.5,parts=[dict(k='ring',c=(180.6,51.0),r=6.9),P([(181.6,44.4),(181.6,47.6),(183.4,49.4),(184.4,50.4),(188.0,50.4)])]),
 'tab_effects':dict(**GR,file=EMP,bbox=(221,42,17,18),stroke=1.4,parts=[dict(k='loop',pts=[(224.3,45.3),(230.6,45.3),(232.3,43.2),(232.5,48.3),(237.3,52.5),(233.5,53.6),(233.0,56.5),(230.6,58.8),(229.2,55.5),(223.3,54.6),(222.3,53.5),(224.0,48.5)])]),
 'tab_transitions':dict(**GR,file=EMP,bbox=(277,44,16,14),stroke=1.4,parts=[dict(k='loop',pts=[(277.9,44.6),(277.9,57.2),(286.2,49.2)]),dict(k='loop',pts=[(292.0,44.6),(292.0,57.2),(285.9,52.0)])]),
 'tab_captions':dict(**GR,file=EMP,bbox=(333,44,17,14),stroke=1.5,parts=[dict(k='loop',pts=[(333.9,44.8),(349.1,44.8),(349.1,57.2),(333.9,57.2)]),L((336.0,51.5),(347.5,51.5),1.3),L((339,54.2),(347.5,54.2),1.4),L((336.5,53.2),(336.5,54.8),1.5)]),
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
    pickle.dump(out,open(OUT+'/g3.pkl','wb'))
