import os
import sys, time, pickle
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit
EMP='docs/references/capcut-local/screenshots/empty-project-en-1360x780-9.5.0.4050.png'
TOP=dict(bg=20.0,fg='auto')
TR=dict(bg=38.0,fg='auto')
def B(a,b,rad=0.0,alpha=1.0): return dict(k='block',a=a,b=b,rad=rad,alpha=alpha,free_alpha=alpha<1.0)
def L(a,b,w=1.4,alpha=1.0): return dict(k='line',a=a,b=b,w=w,alpha=alpha,free_alpha=alpha<1.0)
def P(pts,alpha=1.0): return dict(k='path',pts=pts,alpha=alpha,free_alpha=alpha<1.0)
def FR(a,b,rad=0.0): return dict(k='frame',a=a,b=b,rad=rad)
SPECS={
 'layout':dict(file=EMP,bbox=(1119,11,18,14),stroke=1.4,**TOP,parts=[dict(k='loop',pts=[(1119.8,12.4),(1136.2,12.4),(1136.2,23.6),(1119.8,23.6)]),L((1119.8,19.0),(1136.2,19.0)),L((1131.2,19.0),(1131.2,23.6))]),
 'keyboard':dict(file=EMP,bbox=(1157,11,18,14),stroke=1.4,**TOP,parts=[dict(k='loop',pts=[(1157.8,12.4),(1174.2,12.4),(1174.2,23.6),(1157.8,23.6)]),B((1160.3,15.9),(1161.9,17.1)),B((1163.0,15.9),(1164.9,17.1)),B((1166.6,15.9),(1171.5,17.1)),B((1160.3,19.9),(1171.7,21.1))]),
 'minimize':dict(file=EMP,bbox=(1274,17,10,2),stroke=1.4,**TOP,parts=[L((1274.0,18.0),(1284.0,18.0),1.5)]),
 'maximize':dict(file=EMP,bbox=(1306,13,10,10),stroke=1.4,**TOP,parts=[dict(k='loop',pts=[(1306.7,13.7),(1315.3,13.7),(1315.3,22.3),(1306.7,22.3)])]),
 'close':dict(file=EMP,bbox=(1338,13,10,10),stroke=1.4,**TOP,parts=[L((1338.6,13.6),(1347.4,22.4),1.4),L((1347.4,13.6),(1338.6,22.4),1.4)]),
 'menu_bars':dict(file=EMP,bbox=(946,51,14,11),stroke=1.4,bg=48.0,fg='auto',parts=[L((946.5,52.0),(959.5,52.0)),L((946.5,56.0),(959.5,56.0)),L((946.5,61.0),(959.5,61.0))]),
 'play':dict(file=EMP,bbox=(691,404,9,12),stroke=1.4,**TR,parts=[dict(k='fill',pts=[(691.2,404.0),(691.2,416.0),(700.0,410.0)])]),
 'fit_frame':dict(file=EMP,bbox=(880,402,16,16),stroke=1.5,**TR,parts=[P([(80.4+800,405.6),(80.4+800,402.5),(84.2+800,402.5)]),P([(91.8+800,402.5),(95.6+800,402.5),(95.6+800,405.6)]),P([(80.4+800,414.4),(80.4+800,417.5),(84.2+800,417.5)]),P([(91.8+800,417.5),(95.6+800,417.5),(95.6+800,414.4)]),dict(k='ring',c=(887.8,409.6),r=3.8),L((890.9,412.7),(893.4,415.0))]),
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
    pickle.dump(out,open(OUT+'/g4.pkl','wb'))
