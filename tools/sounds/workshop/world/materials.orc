; Small model-city materials. All instruments take variant in p4 and gain in p5.
sr=48000
ksmps=1
nchnls=1
0dbfs=1

; Solid contact. p6 settled frequency, p7 fractional pitch drop, p8 hard edge.
instr 1
 iHz = p6*(1+.018*(p4-2.5)*cos(93*p2))
 kHz transeg iHz*(1+p7),p3*.42,-5,iHz
 aBody transeg 0,.0013,0,1,p3-.0013,-5,0
 aHit transeg 0,.00048,0,1,p3*.31,-4,0
 aCore oscili aBody,kHz
 aBark oscili .36*aBody,kHz*2.13
 aEnd oscili p8*aHit,iHz*3.84
 aEdge oscili .43*p8*aHit,iHz*6.02
 out p5*(aCore+aBark+aEnd+aEdge)
endin

; Friction. p6/p7 centre sweep in Hz, p8 relative attack, p9 flutter rate.
instr 2
 iSeed = .01+.98*frac(.189*p4+.132*p6+.711*p2)
 aWhite rand 1,iSeed,1
 kCentre expon p6,p3,p7
 aBand reson aWhite,kCentre,kCentre*.63,2
 aSoft tone aBand,4500
 aAir butterhp aSoft,110
 aEnv transeg 0,p3*p8,1,1,p3*(1-p8),-3.1,0
 aFlit oscili .24,p9*(1+.05*p4),-1,iSeed
 aFlutter oscili .15,p9*2.31,-1,iSeed*.51
 out p5*aEnv*aAir*(.78+aFlit+aFlutter)
endin

; Scattered chips. p6 base frequency, p7 count. Irregular impacts get smaller.
instr 3
 iN = 0
 while iN < p7 do
  iR = frac(abs(sin(iN*41.779+p4*7.77+p2)*173.5))
  iT = (iN+.67*iR)/p7
  iLen = min(.016+.027*iR,p3*(1-iT))
  if iLen > .006 then
   event_i "i",1,p3*iT,iLen,p4,p5*(1-iT)^1.4*(.45+.55*iR),p6*(.7+1.55*iR),.15,.42
  endif
  iN += 1
 od
endin

; Lightly struck string. p6 MIDI note. Slightly stretched overtones.
instr 4
 iHz = cpsmidinn(p6)*cent((p4-2.5)*2.5)
 aBody transeg 0,.0014,0,1,p3-.0014,-4.7,0
 aPick transeg 0,.0006,0,1,p3*.45,-6,0
 aBase oscili aBody,iHz
 aTwo oscili .29*aBody,iHz*2.002
 aThree oscili .23*aPick,iHz*3.01
 aFive oscili .105*aPick,iHz*5.04
 out p5*(aBase+aTwo+aThree+aFive)
endin
