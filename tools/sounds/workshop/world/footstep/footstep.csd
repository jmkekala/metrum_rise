<CsoundSynthesizer>
<CsOptions>
</CsOptions>
<CsInstruments>
; One soft sole contact on asphalt. Only aperiodic excitation.
sr=48000
ksmps=1
nchnls=1
0dbfs=1

instr 1
 iV = p4
 iFirm = frac(iV*.379)
 iAttack = .0016-.00065*iFirm
 ; Pressure peaks once as the sole compresses. No drag or second strike.
 aWeight transeg 0,iAttack,0,1,.005,-.7,.50,p3-iAttack-.005,-5,0
 aEdge transeg 0,.0007,0,1,.008+.002*iFirm,-4,0
 ; A broad, soft contact with the high frequencies absorbed by rubber.
 aRubber rand 1, .05+.099*iV, 1
 aSole butterlp aRubber,980+130*iFirm
 aBody butterhp aSole,270
 ; A trace of asphalt texture at the instant of contact only.
 aGround rand 1, .92-.106*iV, 1
 aSurface butterlp aGround,2080+180*iFirm
 aGrain butterhp aSurface,930
 aPressure = aWeight*aBody + (.37+.08*iFirm)*aEdge*aGrain
 aClean butterhp aPressure,218
 aSoft butterlp aClean,2370
 aFade linseg 1,p3-.005,1,.005,0
 out .66*tanh(aSoft*4.1)*aFade
endin
</CsInstruments>
<CsScore>
i1 0 [.040 + .001 * $V] $V
e
</CsScore>
</CsoundSynthesizer>
