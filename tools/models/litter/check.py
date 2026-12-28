# SPDX-License-Identifier: GPL-3.0-or-later
import json,struct,glob,os
for f in sorted(glob.glob('glb/*.glb')):
    b=open(f,'rb').read(); n=struct.unpack('<I',b[12:16])[0]; g=json.loads(b[20:20+n]); p=g['meshes'][0]['primitives']; a=g['accessors'][p[0]['attributes']['POSITION']]
    ok=len(p)==1 and 'COLOR_0' in p[0]['attributes'] and 'NORMAL' in p[0]['attributes'] and abs(a['min'][1])<.003 and all(k not in g['nodes'][0] for k in('rotation','scale','translation')) and g['materials'][0].get('doubleSided')
    print('ok ' if ok else 'BAD',os.path.basename(f),len(b)//1024,'KB',[round(x,3) for x in a['min']])
