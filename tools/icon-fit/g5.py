import os
import sys, time, pickle
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit
SEL='docs/references/capcut-local/screenshots/selected-video-1360x780-fresh-9.5.0.4050.png'
HDR=dict(bg=42.0,fg='auto')
def B(a,b,rad=0.0,alpha=1.0): return dict(k='block',a=a,b=b,rad=rad,alpha=alpha,free_alpha=alpha<1.0)
def L(a,b,w=1.2,alpha=1.0): return dict(k='line',a=a,b=b,w=w,alpha=alpha,free_alpha=alpha<1.0)
def P(pts,alpha=1.0): return dict(k='path',pts=pts,alpha=alpha,free_alpha=alpha<1.0)
SPECS={
 'track_film':dict(file=SEL,bbox=(17,625,12,10),stroke=1.2,**HDR,parts=[dict(k='loop',pts=[(17.5,625.5),(28.5,625.5),(28.5,633.7),(17.5,633.7)]),dict(k='fill',pts=[(21.8,628.0),(21.8,631.3),(24.6,629.6)])]),
 'track_lock':dict(file=SEL,bbox=(43,625,8,9),stroke=1.3,**HDR,parts=[dict(k='loop',pts=[(43.5,629.5),(50.5,629.5),(50.5,633.5),(43.5,633.5)]),dict(k='arc',c=(47.0,627.8),r=2.5,a0=180,a1=360),L((44.5,627.8),(44.5,629.4),1.2),L((49.5,627.8),(49.5,629.4),1.2)]),
 'track_eye':dict(file=SEL,bbox=(66,626,10,7),stroke=1.3,**HDR,parts=[dict(k='loop',pts=[(66.3,629.8),(68.2,627.6),(71,626.7),(73.8,627.6),(75.7,629.8),(73.8,631.8),(71,632.6),(68.2,631.8)]),dict(k='ring',c=(71.0,629.7),r=1.4),dict(k='disc',c=(71.0,629.7),r=0.8)]),
 'track_volume':dict(file=SEL,bbox=(89,626,12,8),stroke=1.2,**HDR,parts=[P([(93.2,628.2),(89.6,628.2),(89.6,631.4),(93.2,631.4)]),L((94.5,626.2),(94.5,633.3),1.2),dict(k='arc',c=(94.6,629.8),r=2.6,a0=-55,a1=55),dict(k='arc',c=(94.6,629.8),r=5.0,a0=-55,a1=55)]),
 'track_more':dict(file=SEL,bbox=(114,628,9,2),stroke=1.2,**HDR,parts=[dict(k='disc',c=(115.0,629.0),r=1.0),dict(k='disc',c=(119.0,629.1),r=1.0),dict(k='disc',c=(122.2,629.2),r=1.0)]),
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
    pickle.dump(out,open(OUT+'/g5.pkl','wb'))
