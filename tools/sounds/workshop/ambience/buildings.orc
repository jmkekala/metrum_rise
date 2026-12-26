; Air and machinery carried through a wall. Stereo room tone with the low end
; in the centre. The camera controls the mix, so no baked-in pass-bys or voices.
sr=48000
ksmps=1
nchnls=2
0dbfs=1

instr 1
 iLength = p3 - 2
 iKind = p4
 iSpeed = p5
 iSeed = p6
 ; Integer numbers of turns in a loop keep the rotating parts in phase.
 aRotor phasor iSpeed
 aDrift oscili .82, 3/iLength
 aFlutter oscili .19, 13/iLength
 aPhase = 6.28318530718*aRotor+aDrift+aFlutter
 aLoad oscili .034, 2/iLength
 aFlow oscili .028, 5/iLength
 aAir rand 1, iSeed, 1
 aFrame rand 1, iSeed+.133, 1
 aRoom rand 1, iSeed+.294, 1
 if iKind == 1 then
  ; A slow circulation pump behind a warm wall, water through a radiator.
  aDuct reson aFrame, 128, 48, 2
  aPipe reson aAir, 283, 202, 2
  aWater reson aAir, 565, 360, 2
  aRoomTone reson aRoom, 418, 330, 2
  aBody = .068*aDuct + .088*aPipe + .036*aWater
  aSide = .034*aRoomTone
  aDrive = .011*sin(aPhase) + .005*sin(2*aPhase+.65)
  iPass = 1040
 elseif iKind == 2 then
  ; A shop's air curtain. A distant refrigeration motor under the soft grille.
  aCase reson aFrame, 193, 81, 2
  aSlats reson aFrame, 424, 117, 2
  aDuct reson aAir, 716, 546, 2
  aAirflow reson aAir, 1450, 890, 2
  aRoomTone reson aRoom, 900, 750, 2
  aBody = .049*aCase + .041*aSlats + (.074*aDuct+.032*aAirflow)*(1+.045*cos(aPhase))
  aSide = .042*aRoomTone
  aDrive = .010*sin(aPhase)+.006*sin(2*aPhase+1.6)+.003*cos(3*aPhase)
  iPass = 2050
 else
  ; Large fans transmitting through sheet metal. Uneven blade pressure,
  ; a low motor and the much quieter upper band of a drive belt.
  aFoundation reson aFrame, 91, 47, 2
  aSteel reson aAir, 176, 76, 2
  aFan reson aAir, 363, 230, 2
  aBelt reson aFrame, 866, 362, 2
  aRoomTone reson aRoom, 530, 450, 2
  aBlades oscili .076, 12
  aBody = .074*aFoundation+.061*aSteel+(.068*aFan+.028*aBelt)*(1+aBlades+.075*sin(aPhase))
  aSide = .028*aRoomTone
  aDrive = .020*sin(aPhase)+.011*sin(2*aPhase+.5)+.006*cos(4*aPhase-.25)
  iPass = 1620
 endif
 aCentre butterhp aBody, 57
 aDiffuse butterhp aSide, 222
 aMid butterlp aCentre, iPass
 aWidth butterlp aDiffuse, iPass
 ; Blend the random part into its own preroll. After the last sample the next
 ; frame is precisely the one at 2 seconds, where render.py starts the file.
 aPriorMid delay aMid, iLength
 aPriorWidth delay aWidth, iLength
 aBlend linseg 0, p3-1.6, 0, 1.6, 1.57079632679
 aM = (aMid*cos(aBlend)+aPriorMid*sin(aBlend))*(1+aLoad)
 aS = (aWidth*cos(aBlend)+aPriorWidth*sin(aBlend))*(1+aFlow)
 aCore = aM + aDrive*(1+aLoad+aFlow)
 outs .78*(aCore+aS), .78*(aCore-aS)
endin
