import os
import sys, time, pickle
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit
D='docs/references/capcut-local/screenshots'
P=D+'/project-media-en-1360x780-9.5.0.4050.png'
EFF=D+'/effects-catalog-1360x780-9.5.0.4050.png'
def B(a,b,rad=0.0,alpha=1.0): return dict(k='block',a=a,b=b,rad=rad,alpha=alpha,free_alpha=alpha<1.0)
def L(a,b,w=1.2,alpha=1.0): return dict(k='line',a=a,b=b,w=w,alpha=alpha,free_alpha=alpha<1.0)
def PA(pts,alpha=1.0): return dict(k='path',pts=pts,alpha=alpha,free_alpha=alpha<1.0)
SPECS={
 'lib_sort':dict(file=P,bbox=(312,96,13,11),stroke=1.4,bg=38.0,fg='auto',parts=[B((312.0,97.0),(318.6,99.0),0,0.7),B((312.0,101.0),(318.6,103.0),0,0.7),B((312.0,105.0),(318.6,107.0),0,0.7),PA([(321.7,96.5),(321.7,106.4),(324.7,103.8)])]),
 'lib_filter':dict(file=P,bbox=(353,97,15,10),stroke=1.2,bg=38.0,fg='auto',parts=[dict(k='fill',pts=[(353.0,97.0),(361.3,97.0),(358.3,101.3),(358.3,106.3),(356.2,106.3),(356.2,101.3)]),L((361.5,100.0),(367.3,100.0),1.3,0.9),L((361.5,102.8),(365.3,102.8),1.3,0.7),L((361.5,105.5),(364.5,105.5),1.3,0.9)]),
 'lib_search':dict(file=EFF,bbox=(148,97,11,10),stroke=1.5,bg=28.0,fg='auto',parts=[dict(k='ring',c=(152.3,101.5),r=3.6),L((155.4,104.6),(158.4,107.2),1.5)]),
 'track_text':dict(file=P,bbox=(15,573,16,10),stroke=1.2,bg=42.0,fg='auto',parts=[L((15.4,573.6),(23.4,573.6),1.1),L((15.5,573.6),(15.5,575.4),1.0),L((19.7,573.6),(19.7,582.0),1.3),L((17.2,582.5),(22.2,582.5),1.1),L((24.4,573.6),(29.6,573.6),1.1),L((27.7,573.6),(27.7,582.2),1.3),L((25.2,582.5),(29.8,582.5),1.1)]),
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
    pickle.dump(out,open(OUT+'/g7.pkl','wb'))
