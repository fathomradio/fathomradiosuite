# Next steps

Click-to-tune, spot quality, the telnet server, the decoder bench, the weak-signal gate, and the stress-test fixes are on `main`. W1AW practice is still about 0–1% character error and 98–100% word accuracy from 5 through 40 WPM. A call is spotted when it follows `DE`, `CQ`, or `TEST`, so the false-spot rate on weak-8, the fade, and the pileup is 0%. Those rows still do not copy the stations that were missed.

A strong tone used to open a channel on every key-click image. The carrier tracker keeps the tone and drops those images.

## Still open on the decoder

- Upload slices. The 5 WPM file is 2% character error and 86% word accuracy in overlapping 90 second slices, against 1% and 98% for the whole file. Stitch the slices on word boundaries.
- Weak signals and fades. Usable copy from 0 dB down to about -8 dB in 500 Hz, and through a fade of depth 0.75. A soft-decision Viterbi on dit and dah with a speed prior, and a leveler that follows a fade without turning a Farnsworth word gap into noise.
- Pileup separation. Four of the six stations copy. The two that fail (`N4AXZR` at 0 dB, `NQ4AXZI` at -4 dB) come out as other calls. Separating them is still open. The false spots from those two are already suppressed.

## Product gaps

- Hear one carrier: an audio filter on the selected spot.
- Wider than a 24 kHz slice, a second receiver, and the rest of an `rtl_tcp` passband, including SoapySDR.
- PSK Reporter.
- ADIF and CSV export.
- Contest helpers: dupe and mult colors, `cty.dat`, cut numbers.

No release has been published.
