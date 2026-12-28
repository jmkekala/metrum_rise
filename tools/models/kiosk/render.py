# SPDX-License-Identifier: GPL-3.0-or-later
import os,bpy,sys,math
from mathutils import Vector
b=bpy;s=b.context.scene
b.ops.wm.read_factory_settings(use_empty=True);s=b.context.scene
mode=sys.argv[-1];day=mode=='day';closed=mode=='night'
for f in ['lod0','closed' if closed else 'inside','outside']:
 p=os.path.abspath('out/kiosk_'+f+'.glb')
 if os.path.exists(p):b.ops.import_scene.gltf(filepath=p)
for m in b.data.materials:
 if not m.use_nodes:continue
 p=next((x for x in m.node_tree.nodes if x.type=='BSDF_PRINCIPLED'),None)
 if not p:continue
 if m.name.startswith('glass'):
  mix=m.node_tree.nodes.new('ShaderNodeMixShader');tr=m.node_tree.nodes.new('ShaderNodeBsdfTransparent')
  mix.inputs[0].default_value=.13;p.inputs['Alpha'].default_value=1
  links=m.node_tree.links;links.new(tr.outputs[0],mix.inputs[1]);links.new(p.outputs[0],mix.inputs[2]);links.new(mix.outputs[0],next(x for x in m.node_tree.nodes if x.type=='OUTPUT_MATERIAL').inputs[0])
 if m.name=='tubes':p.inputs['Emission Strength'].default_value=3 if day else 9
b.ops.mesh.primitive_plane_add(size=200)
ground=b.context.object;m=b.data.materials.new('street');m.diffuse_color=(.19,.18,.16,1);ground.data.materials.append(m)
ground.location.z=-.004
s.world=b.data.worlds.new('sky');s.world.use_nodes=True;s.world.node_tree.nodes.get('Background').inputs[0].default_value=(.49,.61,.8,1) if day else (.106,.163,.325,1) if not closed else (.032,.055,.13,1)
def xyz(p):return Vector((p[0],-p[2],p[1]))
def aim(o,p):o.rotation_euler=(xyz(p)-o.location).to_track_quat('-Z','Y').to_euler()
def lamp(p,target,power,col,size,sun=False):
 b.ops.object.light_add(type='SUN' if sun else 'AREA',location=xyz(p));o=b.context.object;aim(o,target);o.data.energy=power;o.data.color=col
 if sun:o.data.angle=.13
 else:o.data.size=size
if day:lamp((4,7,5),(0,0,0),2.8,(1,.84,.64),1,True)
else:lamp((-3,4,5),(0,1,0),520 if closed else 290,(1,.62,.31),3)
if not closed:
 for x in [-1.88,.48]:
  for z in [-1.14,.35]:lamp((x,2.593,z),(x,0,z),47 if day else 69,(1,.826,.597),1.2)
b.ops.object.camera_add();cam=b.context.object;s.camera=cam
s.render.engine='CYCLES';s.cycles.samples=12;s.cycles.max_bounces=4;s.cycles.use_denoising=True;s.render.resolution_x=700;s.render.resolution_y=480;s.render.resolution_percentage=100;s.render.image_settings.file_format='JPEG';s.render.image_settings.quality=94
s.view_settings.view_transform='AgX';s.view_settings.look='AgX - Medium High Contrast'
views=[(-.22,5.075,(-.2,1.98,0),14.7),(.375,2.515,(.375,1.65,0),24),(3.04,2.15,(.25,1.54,-.58),30),(-3.13,3.54,(-1.46,1.42,.24),26),(-.5,13.075,(-.4,1.6,0),40),(4.36,-.16,(.24,1.6,-.18),26)]
if day:views.extend([(1.12,1.66,(-.58,1.32,.56),36),(-2.012,1.42,(-1.994,1.24,-1.03),27),(5.63,3.54,(2.75,.98,-.49),30),(-5.09,1.85,(-3.1,.94,-.24),25)])
for j,(x,z,target,lens) in enumerate(views):
 cam.location=xyz((x,1.65,z));aim(cam,target);cam.data.lens=lens;s.render.filepath=os.path.abspath('work/'+mode+str(j)+'.jpg');b.ops.render.render(write_still=True)
