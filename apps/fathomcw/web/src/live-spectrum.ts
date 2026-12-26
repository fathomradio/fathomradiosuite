import { type ColumnRing, absorbColumns, retuneShiftBins } from "./column-ring.ts"
import type { Analysis } from "./types"
import type { WaterfallView } from "./waterfall-view"
import type { LiveDisplay } from "./live.worker"
import { linesKept } from "./rewind.ts"

export function foldSpectrum(
  ring: ColumnRing,
  current: Analysis | null,
  flat: ArrayLike<number>,
  bins: number,
  binHz: number,
  freqMinHz: number,
  sampleRate: number,
  dial: number,
  hop: number,
  channels: Analysis["channels"],
  spots: Analysis["spots"],
  view: WaterfallView,
  replace: boolean,
  rfSign: number,
  followsRadio: boolean,
  range?: [number, number],
  noiseBiasDb = 0,
): Analysis {
  // The radio moved. Slide the history so old traces stay under their stations
  // instead of showing every station twice.
  const moved =
    followsRadio && current && !replace && ring.bins === bins ? retuneShiftBins(current.dialKhz, dial, binHz, rfSign) : 0
  if (moved !== 0) ring.shift(moved)
  if (!(view.paused && current && !replace)) {
    absorbColumns(ring, bins, linesKept(bins, view.rate, view.history), flat, 1, replace, range && range[1] > range[0] ? range : undefined)
  }
  // The painter reads the ring itself; nothing is copied per frame.
  return {
    sampleRate,
    dialKhz: dial,
    spectrogram: {
      sampleRate,
      hop,
      bins,
      binHz,
      freqMinHz,
      columns: EMPTY_COLUMNS,
      columnCount: ring.length,
      ring,
      noiseBiasDb,
    },
    channels,
    spots,
  }
}

export const EMPTY_COLUMNS = new Uint8Array(0)

/** Bin width of an FFT size at this rate, for the size picker. */
export function binLabel(sampleRate: number, size: number) {
  const hz = sampleRate / size
  const seconds = size / sampleRate
  return `${hz < 1 ? hz.toFixed(2) : hz.toFixed(1)} Hz, ${seconds < 1 ? `${Math.round(seconds * 1000)} ms` : `${seconds.toFixed(1)} s`}`
}

export function displayOf(view: WaterfallView): LiveDisplay {
  return { fftSize: view.fftSize, window: view.fftWindow, rate: view.rate, nr: view.displayNr, hideClicks: view.hideClicks }
}
