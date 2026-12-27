<CsoundSynthesizer>
<CsOptions>
</CsOptions>
<CsInstruments>
#include "world/materials.orc"
</CsInstruments>
<CsScore>
; The foundation meets the ground first. Loose stone compresses underneath it.
i1 0 .201 $V .216 101 .65 .32
i2 0 .149 $V .195 840 235 .039 47
i3 .003 .098 $V .076 445 9
i1 .012 .126 $V .097 157 .28 .33
; Frame seats, then a smaller, harder latch. The weight stays at the start.
i1 [.073+.002*$V] .133 $V .157 196 .26 .53
i2 [.072+.002*$V] .091 $V .115 1470 590 .028 57
i1 [.128+.003*$V] .088 $V .104 282 .13 .52
i2 [.127+.003*$V] .066 $V .081 2080 920 .043 81
; Muted steel edge and a last short resonance through the base.
i1 [.131+.003*$V] .143 $V .041 583 .036 .22
i1 [.134+.003*$V] .184 $V .087 126 .31 .16
i2 .141 .171 $V .072 510 192 .062 29
e
</CsScore>
</CsoundSynthesizer>
