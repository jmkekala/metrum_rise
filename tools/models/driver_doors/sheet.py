# SPDX-License-Identifier: GPL-3.0-or-later
from PIL import Image,ImageDraw,ImageFont
import json,numpy as np
font=ImageFont.truetype('/System/Library/Fonts/Supplemental/Arial Bold.ttf',25)
pic=Image.new('RGB',(2280,2450),'#18232d');d=ImageDraw.Draw(pic)
for k,name in enumerate(['Shipped   /   closed','Part 25   /   closed','Front left   /   1.1 rad','Rear left   /   1.1 rad']):
 d.text((12+568*k,16),name,font=font,fill='white')
for i,name in enumerate(['Compact estate','18 t box lorry','18 t refuse lorry','Ambulance','Street sweeper']):
 row=Image.open('src/door_work/inspection/row%d.png'%i)
 y=50+478*i
 for k in range(4):pic.paste(row.crop((560*k,0,560*k+560,440)),(8+568*k,y))
 d.text((12,y+444),name,font=font,fill='#c0d7e5')
 a,b=np.split(np.array(row)[:,:1120].astype(int),2,1);print(i,abs(a-b).max(),np.any(a!=b,2).sum())
pic.save('out/look.jpg',quality=96,subsampling=0)
pic.resize((1140,1225)).save('src/door_work/inspection/row13.png')
p='out/hinges.json';j=json.load(open(p))
for v in j.values():
 for k in v:v[k]=round(v[k],5)
open(p,'w').write(json.dumps(j,indent=2)+'\n')
