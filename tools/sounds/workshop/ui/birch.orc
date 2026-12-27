; Birch keys. p4 variant, p5 MIDI pitch, p6 force, p7 string brightness (0..1)
sr=48000
ksmps=1
nchnls=2
0dbfs=1
instr 1
 iV = p4-2.5
 iHz = cpsmidinn(p5)*cent(iV*2.7)
 iShine = p7*(1+iV*.055)
 iPick = .00085+iV*.000095
 aBody transeg 0,iPick,0,1,p3-iPick,-5.1,0
 aString transeg 0,.0015,0,1,p3-.0015,-3.6,0
 aEdge transeg 0,.00042,0,1,p3*.33,-6,0
 ; Rounded wooden body and the short inharmonic modes of the pick
 aRoot oscili .30*aBody,iHz
 aRim oscili (.085+.012*iV)*aBody,iHz*2.018
 aKnock oscili .088*aEdge,iHz*(3.52+iV*.048)
 aTip oscili .047*aEdge,1980+iV*74
 ; Nearly coincident string harmonics. Keep the centre audible in mono.
 aWire oscili .102*iShine*aString,iHz*3.003
 aHigh oscili .035*iShine*aBody,iHz*5.012
 aWidth oscili (.014+.017*iShine)*aBody,iHz*1.995,.25
 aMid = aRoot+aRim+aKnock+aTip+aWire+aHigh
 outs p6*(aMid+aWidth),p6*(aMid-aWidth)
endin
