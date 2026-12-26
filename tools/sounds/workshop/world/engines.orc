; One vehicle at a steady speed. Godot places it, changes pitch with speed
; and starts each voice at its own position in the twelve-second loop.
sr=48000
ksmps=1
nchnls=1
0dbfs=1

instr 1
 iHz = p4
 iCyl = p5
 iHeavy = p6
 ; Whole cycles in twelve seconds. Small, continuous changes in timing
 ; spread the engine orders, to keep a line of vehicles from singing a chord.
 aShaft phasor iHz/iCyl
 aDrift1 oscili 2.45,5/12
 aDrift2 oscili 1.21,11/12
 aDrift3 oscili .36,37/12
 aTremor oscili .102,113/12
 aTurn = aShaft*6.28318530718+(aDrift1+aDrift2+aDrift3+aTremor)/iCyl
 aPhase = aTurn*iCyl
 aUneven = 1+(.09+.2*iHeavy)*sin(aTurn+.52)+.07*cos(aTurn*2)
 aPulse = (.5+.5*cos(aPhase))^(5+5*iHeavy)
 ; A small petrol engine has a soft, almost buried hum. The truck has
 ; a heavier second order and a knock just after each firing.
 aFund = (.022+.004*iHeavy)*sin(aPhase)
 aBody = (.014+.024*iHeavy)*sin(2*aPhase+.85)
 aMid = (.012+.008*iHeavy)*sin(3*aPhase+2.06)
 aHarm = .008*sin(4*aPhase-.8)+(.004+.008*iHeavy)*sin(5*aPhase+1.6)
 aMotor = aUneven*(aFund+aBody+aMid+aHarm)
 ; Gravel-free tyre wash, air passing the body and muffled combustion.
 aRoad rand 1, .216+iHeavy*.31, 1
 aAir rand 1, .652-iHeavy*.37, 1
 aExhaust rand 1, .323+iHeavy*.38, 1
 aCab reson aRoad,218-67*iHeavy,145-36*iHeavy,2
 aTyre reson aRoad,694-154*iHeavy,600,2
 aWind reson aAir,1560-240*iHeavy,1220,2
 aShell reson aExhaust,338-92*iHeavy,241,2
 aMechanical reson aAir,987-160*iHeavy,419,2
 aContact = .07*aCab+.059*aTyre+.025*aWind
 aBreath = .066*aShell*(.46+.76*aPulse)
 aKnock = (.042+.105*iHeavy)*aMechanical*aPulse*aUneven
 aNoise butterhp aContact+aBreath+aKnock,84
 aWash butterlp aNoise,2980-iHeavy*420
 ; Crossfade only the stochastic sound with a delayed copy. At 14s
 ; the mix leads directly into the sample at 2s. The pitched part is periodic.
 aOld delay aWash,12
 aMix linseg 0,13,0,1,1.57079632679
 aSurface = aWash*cos(aMix)+aOld*sin(aMix)
 out .84*tanh(1.47*(aMotor+aSurface))
endin
