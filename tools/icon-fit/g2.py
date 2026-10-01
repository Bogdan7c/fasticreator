import os
import sys, time, pickle
S=os.path.dirname(os.path.abspath(__file__))
REPO=os.path.dirname(os.path.dirname(S))
OUT=os.path.join(REPO,'.local','icon-fit')
os.makedirs(OUT,exist_ok=True)
sys.path.insert(0,S)
import fit
EMP='docs/references/capcut-local/screenshots/empty-project-en-1360x780-9.5.0.4050.png'
SEL='docs/references/capcut-local/screenshots/selected-video-1360x780-fresh-9.5.0.4050.png'
CY=dict(bg=27.1,fg=136.7)
def B(a,b,rad=0.0,alpha=1.0,free=True): return dict(k='block',a=a,b=b,rad=rad,alpha=alpha,free_alpha=free and alpha<1.0)
def L(a,b,w=1.5,alpha=1.0): return dict(k='line',a=a,b=b,w=w,alpha=alpha,free_alpha=alpha<1.0)
def P(pts,alpha=1.0): return dict(k='path',pts=pts,alpha=alpha,free_alpha=alpha<1.0)
def CUT(a,b,rad=0.0): return dict(k='block',a=a,b=b,rad=rad,cut=True)
SPECS={
 'magnet':dict(file=EMP,bbox=(961,450,18,8),stroke=1.5,**CY,parts=[B((961,450),(967,458),2.0),B((972,450),(979,458),2.0),CUT((972.5,453),(976,455)),B((972.5,453),(976,455),0,0.25),B((967,453),(972,455),0,0.9),B((968,451.5),(970,452.8),0,0.75),B((968,455.2),(970,456.5),0,0.75)]),
 'snap':dict(file=EMP,bbox=(997,445,18,18),stroke=1.5,**CY,parts=[B((997,450),(1005,458),1.0),B((1005,450),(1007,458),0,0.6),B((1007,450),(1015,458),1.0),L((1006,445),(1006,449),2.0),L((1006,459),(1006,463),2.0),L((1000.5,449.5),(1002.5,446.5),1.5),L((1011.5,449.5),(1009.5,446.5),1.5),L((1000.5,458.5),(1002.5,461.5),1.5),L((1011.5,458.5),(1009.5,461.5),1.5)]),
 'link':dict(file=EMP,bbox=(1033,450,18,8),stroke=1.5,**CY,parts=[B((1033,450),(1037,458),1.5),B((1033,450),(1040,452),1.0),B((1033,456),(1040,458),1.0),B((1047,450),(1051,458),1.5),B((1043,450),(1051,452),1.0),B((1043,456),(1051,458),1.0),B((1038,453),(1046,455),0,0.7)]),
 'mic':dict(file=EMP,bbox=(915,447,12,15),stroke=1.5,parts=[dict(k='loop',pts=[(918.75,449.5),(919.5,448.0),(921,447.6),(922.5,448.0),(923.25,449.5),(923.25,453.5),(922.5,455),(921,455.4),(919.5,455),(918.75,453.5)]),dict(k='arc',c=(921.2,453.3),r=5.2,a0=0,a1=180),L((921.0,458.5),(921.0,461.3))]),
 'zoom_out':dict(file=EMP,bbox=(1184,447,14,14),stroke=1.5,parts=[dict(k='ring',c=(1191.0,454.0),r=6.25),L((1188.3,454.0),(1193.7,454.0),1.7),L((1195.6,458.6),(1198,461))]),
 'zoom_in':dict(file=EMP,bbox=(1328,447,14,14),stroke=1.5,parts=[dict(k='ring',c=(1335.0,454.0),r=6.25),L((1332.3,454.0),(1337.7,454.0),1.7),L((1335.0,451.0),(1335.0,457.0),1.7),L((1339.6,458.6),(1342,461))]),
 'fit_width':dict(file=EMP,bbox=(1146,448,18,13),stroke=1.5,parts=[P([(1146.5,456),(1146.5,448.8),(1163.5,448.8),(1163.5,456)]),P([(1146.5,455.8),(1150.3,455.8)]),P([(1161.5,455.8),(1163.5,455.8)]),L((1150.5,449.5),(1150.5,453)),L((1155,449.5),(1155,451.5),2.0),L((1159.5,449.5),(1159.5,453)),dict(k='ring',c=(1155.8,456.3),r=2.8),L((1157.8,458.3),(1160.3,460.3))]),
 'preview_axis':dict(file=EMP,bbox=(1082,447,21,16),stroke=1.6,parts=[P([(1089.3,451.0),(1083.0,451.0),(1083.0,457.0),(1089.3,457.0)]),L((1092.0,447.0),(1092.0,461.0),1.7),P([(1094.3,451.0),(1100.0,451.0),(1100.0,455.5)]),dict(k='fill',pts=[(1095,455),(1095,461),(1096.6,459.8),(1097.8,462.4),(1099,461.8),(1097.9,459.4),(1099.5,458.8)])]),
 'crop':dict(file=SEL,bbox=(379,446,16,16),stroke=1.6,parts=[P([(382.0,446.0),(382.0,449.0),(392.0,449.0),(392.0,455.5)]),P([(382.0,452.0),(382.0,459.0),(395.0,459.0)]),L((392.0,459.0),(392.0,462.0)),L((384.3,456.2),(389.2,451.3),1.3,0.3)]),
}
if __name__=='__main__':
    only=[a for a in sys.argv[1:] if not a.startswith('-')] or list(SPECS)
    out={}
    for name in only:
        s=SPECS[name]; b=s['bbox']; region=(b[0]-3,b[1]-3,b[2]+6,b[3]+6)
        spec=dict(s,region=region)
        t=time.time(); parts,stroke,loss,rmse,ref,cov=fit.fit(spec,verbose=False)
        print(f'### {name} rmse={rmse:.3f} stroke={stroke:.2f} ({time.time()-t:.1f}s)')
        if '-v' in sys.argv: fit.show(ref,cov,region)
        out[name]=dict(rmse=rmse,stroke=stroke,parts=parts,bbox=b)
    pickle.dump(out,open(OUT+'/g2.pkl','wb'))
