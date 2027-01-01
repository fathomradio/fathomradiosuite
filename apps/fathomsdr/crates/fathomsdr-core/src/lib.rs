//! Validate virtual receivers against the usable bandwidth of a complex I/Q
//! source, turn passbands into audio, scan memories with measured signal
//! detection, read and write timestamped I/Q recordings, record receiver
//! audio and scheduled I/Q windows, and turn both into receive streams for
//! local clients.
//!
//! Everything here is receive-only. [`Live`] reads a receiver that the caller
//! has opened, and can only change its frequency and gain.

mod am_stereo;
mod bank;
mod broadcast;
mod fanout;
mod feed;
mod follow;
mod hunt;
mod level;
mod listen;
mod live;
mod noise;
mod rds;
mod receiver;
mod recording;
mod replay;
mod samples;
mod scan;
mod schedule;
mod simulate;
mod spectrum;
mod stations;
mod stream;
mod wav;
mod wave;
mod writer;

pub use am_stereo::{AmStereoDecoder, AmStereoReceiver, Broadcast, StationReceiver};
pub use bank::{locator, Bank, BankError, BankMemory};
pub use broadcast::{BroadcastReceiver, DeEmphasis, MultiplexDecoder, Stereo};
pub use fanout::{Delivery, Fanout, Subscriber};
pub use fathom_receivers::{LiveRead, LiveSource, Native};
pub use feed::{iq_block, AudioFeed};
pub use follow::{beside, follow, Converter};
pub use hunt::{Found, Hunt, Wanted};
pub use listen::{AudioLog, AudioSpan, ListenError, ListenEvent, Listener};
pub use live::{Control, Live, TestSource};
pub use noise::{NoiseBlanker, NoiseReducer};
pub use rds::{
    DataBlock, DataGroup, DataRegion, MadeUpData, RadioDataReceiver, StationData, StationText,
    StationTime,
};
pub use receiver::{Demod, ReceiverConfig, ReceiverError, VirtualReceiver};
pub use recording::{format_utc, parse_utc, Datatype, MetaError, Recording, Segment};
pub use replay::{Replay, ReplayBuffer};
pub use samples::{decode, encode, Iq};
pub use scan::{captures, Memory, NoiseFloor, ScanConfig, ScanError, ScanEvent, Scanner, Squelch};
pub use schedule::{
    Conflict, Entry, Issue, Occurrence, Outcome, Schedule, ScheduleError, ScheduledRecorder,
};
pub use simulate::{MadeUp, Scene, Simulation};
pub use spectrum::Spectrum;
pub use stations::{FoundStation, StationBand, StationScan};
pub use stream::{Block, BlockReader, StreamError};
pub use wav::WavWriter;
pub use wave::{from_name as name_tells, WaveIq};
pub use writer::{RecordingWriter, Tuning};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capture {
    center_hz: u64,
    sample_rate: u32,
    guard_hz: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    pub center_hz: u64,
    pub width_hz: u32,
}

impl Capture {
    /// Guard is reserved on each edge of the sampled spectrum.
    pub fn new(center_hz: u64, sample_rate: u32, guard_hz: u32) -> Result<Self, &'static str> {
        if center_hz == 0 || 2 * u64::from(guard_hz) >= u64::from(sample_rate) {
            return Err("expected a positive center and sample rate greater than twice the guard");
        }
        Ok(Self {
            center_hz,
            sample_rate,
            guard_hz,
        })
    }

    /// Signed RF offset for each channel, in request order. Overlap is allowed.
    /// Reject the entire plan if any virtual receiver would cross an edge.
    pub fn plan(&self, channels: &[Channel]) -> Result<Vec<i64>, &'static str> {
        if channels.is_empty() {
            return Err("expected at least one receiver");
        }
        let usable = self.sample_rate - 2 * self.guard_hz;
        channels
            .iter()
            .map(|channel| {
                if channel.width_hz == 0
                    || channel.center_hz == 0
                    || u128::from(channel.center_hz) * 2 < u128::from(channel.width_hz)
                {
                    return Err("invalid channel frequency or width");
                }
                let offset = i128::from(channel.center_hz) - i128::from(self.center_hz);
                // Double the distances so odd widths retain their half-Hz edges.
                if 2 * offset.abs() + i128::from(channel.width_hz) > i128::from(usable) {
                    return Err("channel exceeds usable capture bandwidth");
                }
                Ok(offset as i64)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn channel(center_hz: u64, width_hz: u32) -> Channel {
        Channel {
            center_hz,
            width_hz,
        }
    }

    #[test]
    fn signed_offsets_and_shared_spectrum() {
        let capture = Capture::new(1000, 100, 5).unwrap();
        assert_eq!(
            capture.plan(&[channel(1040, 10), channel(960, 10), channel(1040, 4)]),
            Ok(vec![40, -40, 40])
        );
    }

    #[test]
    fn guard_and_half_hz_edges() {
        let capture = Capture::new(1000, 101, 5).unwrap();
        assert_eq!(capture.plan(&[channel(1040, 11)]), Ok(vec![40]));
        assert!(capture
            .plan(&[channel(1000, 2), channel(1040, 12)])
            .is_err());
        assert!(capture.plan(&[channel(959, 10)]).is_err());
    }

    #[test]
    fn invalid_capture() {
        assert!(Capture::new(0, 100, 0).is_err());
        assert!(Capture::new(1000, 0, 0).is_err());
        assert!(Capture::new(1000, 100, 50).is_err());
        assert!(Capture::new(1000, u32::MAX, u32::MAX).is_err());
    }

    #[test]
    fn invalid_channel() {
        let capture = Capture::new(100, 1000, 0).unwrap();
        assert!(capture.plan(&[]).is_err());
        assert!(capture.plan(&[channel(1, 3)]).is_err());
        assert!(capture.plan(&[channel(100, 0)]).is_err());
        assert!(capture.plan(&[channel(u64::MAX, 1)]).is_err());
    }
}
