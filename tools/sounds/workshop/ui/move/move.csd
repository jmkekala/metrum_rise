<CsoundSynthesizer>
<CsOptions>
</CsOptions>
<CsInstruments>
sr=48000
ksmps=1
nchnls=2
0dbfs=1
instr 1
 iF = 440 * cent((p4-2.5)*3)
 aBody transeg 0,.0012,0,1,p3-.0012,-6,0
 aTip transeg 0,.0005,0,1,.014,-5,0
 aWood oscili .32*aBody, iF
 aRim oscili (.09+.009*p4)*aBody,iF*2.013
 aTick oscili .09*aTip,iF*3.79
 aSide oscili .014*aBody,iF*2.98
 aTap = aWood+aRim+aTick
 outs aTap+aSide,aTap-aSide
endin
</CsInstruments>
<CsScore>
i1 0 .047 $V
e
</CsScore>
</CsoundSynthesizer>
