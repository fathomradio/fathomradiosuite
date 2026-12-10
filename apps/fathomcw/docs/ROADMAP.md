# Roadmap

This is the planned direction for Fathom. Items are not in a committed order.

## Decoder

- **Upload slices.** Long files are decoded in overlapping 90 second slices. Stitching slices on word boundaries would remove the remaining errors at slice edges on very slow (Farnsworth) recordings.
- **Weak signals.** Copy currently becomes unreliable between -6 and -8 dB SNR in 500 Hz. Tracking the carrier phase across a whole transmission, rather than one mark at a time, is expected to gain roughly 3 dB.
- **Deep fades.** Improve copy of a carrier that is only slightly above the noise at the peak of a deep fade.
- **Pileup separation.** Separate stations that send at the same moment on nearly the same frequency.

## Inputs and radios

- Wider-than-24 kHz coverage from `rtl_tcp`, and SoapySDR support.
- A second receiver.

## Releases

- Signed and notarized desktop builds.
- Published release packages for macOS, Windows, and Linux.
