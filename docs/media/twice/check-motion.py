import sys,json
import numpy as np
from PIL import Image
sys.path.insert(0,'craft/tools')
from stabilize_strip import measure_strip_qc
r=[]
for i in range(4):
    a=np.asarray(Image.open('actor'+str(i)+'.png').convert('RGBA'))
    s=measure_strip_qc(a,64)
    print(i,s["minH"],s["maxH"],s["clipFrames"],s["floatingFootAlert"],s["bobSpanPx"],s["neckShearSpanPx"])
    r.append(s)
    assert not s["floatingFootAlert"] and not s["clipFrames"] and not s["emptyFrames"]
with open('cast-qc.json','w') as f:json.dump(r,f,indent=2)
