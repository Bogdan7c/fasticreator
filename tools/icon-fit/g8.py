import os
import sys, time, pickle
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit
D='docs/references/capcut-local/screenshots'
PB=D+'/playback-1360x780-fresh-1-9.5.0.4050.png'
SEL=D+'/selected-video-1360x780-fresh-9.5.0.4050.png'
def B(a,b,rad=0.0,alpha=1.0): return dict(k='block',a=a,b=b,rad=rad,alpha=alpha,free_alpha=alpha<1.0)
def L(a,b,w=1.3,alpha=1.0): return dict(k='line',a=a,b=b,w=w,alpha=alpha,free_alpha=alpha<1.0)
def PA(pts,alpha=1.0): return dict(k='path',pts=pts,alpha=alpha,free_alpha=alpha<1.0)
SPECS={
 'pause':dict(file=PB,bbox=(691,404,8,12),stroke=1.4,bg=38.0,fg='auto',parts=[B((691.0,404.8),(693.2,415.2)),B((696.8,404.8),(699.0,415.2))]),
 'reset':dict(file=SEL,bbox=(1282,149,12,13),stroke=1.4,bg=38.0,fg='auto',parts=[dict(k='arc',c=(1287.7,154.5),r=5.4,a0=205,a1=525),L((1282.4,154.3),(1286.0,154.3),1.4),PA([(1284.4,151.4),(1282.4,154.2),(1284.4,156.6)])]),
 'kf_prev':dict(file=SEL,bbox=(1308,150,5,9),stroke=1.2,bg=38.0,fg='auto',parts=[PA([(1312.2,149.6),(1308.6,153.9),(1312.2,158.4)])]),
 'kf_diamond':dict(file=SEL,bbox=(1317,149,11,12),stroke=1.3,bg=38.0,fg='auto',parts=[dict(k='loop',pts=[(1322.5,149.6),(1327.6,154.6),(1322.5,159.6),(1317.4,154.6)])]),
 'kf_next':dict(file=SEL,bbox=(1333,150,5,9),stroke=1.2,bg=38.0,fg='auto',parts=[PA([(1333.4,149.6),(1337.0,153.9),(1333.4,158.4)])]),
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
    pickle.dump(out,open(OUT+'/g8.pkl','wb'))
