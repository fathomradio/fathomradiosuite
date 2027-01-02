// SPDX-License-Identifier: GPL-2.0-or-later

//! Radio settings on the command line: the sound card, push-to-talk
//! through rigctld or the `fathom-stationd` transmit lease, and the
//! `audio-devices`, `rig-status` and `two-tone` commands.

use std::io::Write;
use std::net::SocketAddr;
use std::time::Duration;

use clap::{Args, ValueEnum};
use fathommodem_audio::DeviceConfig;
use fathommodem_rig::ptt::{NoPtt, Ptt, PttSwitch, RigctldPtt};
use fathommodem_rig::rigctld::{Client, Managed, PttSource, RigctldConfig};
use fathommodem_rig::station;
use fathommodem_rt::radio::{two_tone, RadioConfig, RadioEvent, RadioIo};
use fathommodem_rt::{RuntimeConfig, Threading};

/// How the transmitter is keyed.
#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum PttKind {
    /// Through rigctld: one already running (--rigctld), or one FathomModem
    /// starts for the radio (--rig-model).
    Rigctld,
    /// Through the transmit lease of a running fathom-stationd, which
    /// owns the radio (--station).
    Station,
    /// Not keyed by FathomModem: the radio keys itself from the audio.
    Vox,
}

/// Sound card settings.
#[derive(Args, Clone)]
#[command(next_help_heading = "Sound card")]
pub struct AudioArgs {
    /// Sound card for both directions: an ALSA name such as `default`
    /// (the desktop's sound server), `pipewire`, `pulse`, or
    /// `plughw:CARD=Device,DEV=0`. See `fathommodem audio-devices`.
    #[arg(long, value_name = "DEVICE")]
    pub audio: Option<String>,
    /// Sound card input from the radio, if not --audio, or `stream:NAME`
    /// for a receive stream of another Fathom program.
    #[arg(long, value_name = "DEVICE")]
    pub audio_in: Option<String>,
    /// Sound card output to the radio, if not --audio.
    #[arg(long, value_name = "DEVICE")]
    pub audio_out: Option<String>,
    /// How much later a receiver of its own is heard than the radio's
    /// sound card would be, in milliseconds. The station's own signal is
    /// left out that much longer after each over. 250 for a receive
    /// stream if not given, otherwise 0.
    #[arg(long, value_name = "MS", value_parser = clap::value_parser!(u64).range(..=5_000))]
    pub audio_in_delay_ms: Option<u64>,
    /// Sound card sample rate; the modem converts to its own.
    #[arg(long, value_name = "HZ", default_value_t = 48_000)]
    pub audio_rate: u32,
    /// Sound card buffering, in milliseconds.
    #[arg(long, value_name = "MS", default_value_t = 100)]
    pub audio_latency_ms: u64,
}

impl AudioArgs {
    /// Whether any sound card was named.
    pub fn any(&self) -> bool {
        self.audio.is_some() || self.audio_in.is_some() || self.audio_out.is_some()
    }

    fn device(&self, name: Option<&String>, what: &str) -> Result<DeviceConfig, String> {
        let name = name.or(self.audio.as_ref()).ok_or_else(|| {
            format!("choose the sound card {what} with --audio or --audio-{what}")
        })?;
        let mut config = DeviceConfig::new(name);
        config.rate = self.audio_rate;
        config.latency = Duration::from_millis(self.audio_latency_ms);
        Ok(config)
    }
}

/// Radio control settings.
#[derive(Args, Clone)]
#[command(next_help_heading = "Radio control")]
pub struct RigArgs {
    /// rigctld already running, as host:port.
    #[arg(long, value_name = "ADDR", default_value = "127.0.0.1:4532")]
    pub rigctld: SocketAddr,
    /// Start rigctld for this Hamlib radio model (see `rigctl -l`), and
    /// stop it on exit. It listens on 127.0.0.1 at the --rigctld port.
    #[arg(long, value_name = "N")]
    pub rig_model: Option<u32>,
    /// Serial port of the radio, or host:port of a radio on the network,
    /// for --rig-model.
    #[arg(long, value_name = "PORT")]
    pub rig_device: Option<String>,
    /// Serial speed for --rig-model; the model's default if not given.
    #[arg(long, value_name = "BAUD")]
    pub rig_baud: Option<u32>,
    /// CI-V address for --rig-model, such as 0x94.
    #[arg(long, value_name = "ADDR")]
    pub rig_civaddr: Option<String>,
    /// How rigctld keys the radio, for --rig-model: RIG (a CAT command),
    /// DTR, RTS, CM108, GPIO, GPION, PARALLEL or NONE.
    #[arg(long, value_name = "TYPE")]
    pub rig_ptt_type: Option<String>,
    /// Device whose line keys the radio, for a PTT type other than RIG.
    #[arg(long, value_name = "PORT")]
    pub rig_ptt_device: Option<String>,
    /// Other Hamlib settings for --rig-model, as name=value,name=value.
    #[arg(long, value_name = "SETTINGS")]
    pub rig_conf: Option<String>,
    /// The rigctld program, if it is not on PATH.
    #[arg(long, value_name = "PATH")]
    pub rigctld_path: Option<String>,
}

impl RigArgs {
    /// Start rigctld if a model was given. `None` when using one that
    /// is already running.
    fn managed(&self) -> Result<Option<Managed>, String> {
        let Some(model) = self.rig_model else {
            if self.rig_device.is_some()
                || self.rig_baud.is_some()
                || self.rig_civaddr.is_some()
                || self.rig_ptt_type.is_some()
                || self.rig_ptt_device.is_some()
                || self.rig_conf.is_some()
            {
                return Err("the --rig-* settings need --rig-model".to_string());
            }
            return Ok(None);
        };
        if !self.rigctld.ip().is_loopback() {
            return Err(
                "a rigctld FathomModem starts listens on 127.0.0.1; give --rigctld 127.0.0.1:PORT"
                    .to_string(),
            );
        }
        let config = RigctldConfig {
            model,
            device: self.rig_device.clone().unwrap_or_default(),
            baud: self.rig_baud.unwrap_or(0),
            civaddr: self.rig_civaddr.clone().unwrap_or_default(),
            ptt_type: self.rig_ptt_type.clone().unwrap_or_default(),
            ptt_device: self.rig_ptt_device.clone().unwrap_or_default(),
            extra: self.rig_conf.clone().unwrap_or_default(),
            port: self.rigctld.port(),
            program: self.rigctld_path.clone().unwrap_or_default(),
        };
        let managed = Managed::start(&config, Duration::from_secs(15))?;
        if !managed.started_here() {
            eprintln!(
                "a rigctld already answers on {}; using it as it is",
                managed.addr()
            );
        }
        Ok(Some(managed))
    }
}

/// Everything about the radio for `serve`.
#[derive(Args, Clone)]
pub struct RadioArgs {
    #[command(flatten)]
    pub audio: AudioArgs,
    /// How to key the transmitter. Needed for a radio: FathomModem only
    /// transmits when told how.
    #[arg(help_heading = "Transmitting", long, value_enum)]
    pub ptt: Option<PttKind>,
    #[command(flatten)]
    pub rig: RigArgs,
    /// Key with the radio's data (rear) audio input selected, on radios
    /// that tell it apart (Hamlib's `T 3`).
    #[arg(help_heading = "Transmitting", long)]
    pub ptt_data: bool,
    /// Where fathom-stationd listens, on 127.0.0.1. While a station runs
    /// it owns the radio: use --ptt station, not --ptt rigctld.
    #[arg(
        help_heading = "Transmitting",
        long,
        value_name = "ADDR",
        default_value = "127.0.0.1:7311"
    )]
    pub station: SocketAddr,
    /// Send even while another signal is on the frequency. Otherwise a
    /// call, a broadcast or a message waits until it is gone. Use this when
    /// a steady tone made by your own radio holds everything back.
    #[arg(help_heading = "Transmitting", long)]
    pub send_over_others: bool,
    /// Time from keying to the start of the audio, in milliseconds.
    #[arg(
        help_heading = "Transmitting",
        long,
        value_name = "MS",
        default_value_t = 100
    )]
    pub ptt_lead_ms: u64,
    /// Time from the end of the audio to unkeying, in milliseconds.
    #[arg(
        help_heading = "Transmitting",
        long,
        value_name = "MS",
        default_value_t = 20
    )]
    pub ptt_tail_ms: u64,
    /// Longest time the transmitter may stay keyed, in seconds; a
    /// watchdog unkeys it after that, whatever else happens.
    #[arg(
        help_heading = "Transmitting",
        long,
        value_name = "S",
        default_value_t = 45
    )]
    pub max_tx_s: u64,
    /// Transmit audio level, 0 to 1. Set the radio's input level so its
    /// ALC barely moves at 1.
    #[arg(
        help_heading = "Transmitting",
        long,
        value_name = "LEVEL",
        default_value_t = 1.0
    )]
    pub tx_level: f32,
    /// Time from the end of an over heard to the start of the answer, in
    /// milliseconds; covers both radios switching between receive and
    /// transmit.
    #[arg(
        help_heading = "Transmitting",
        long,
        value_name = "MS",
        default_value_t = 600
    )]
    pub turnaround_ms: u64,
}

/// A radio ready to start, and the rigctld it may need.
pub struct Radio {
    pub config: RadioConfig,
    pub rigctld: Option<Managed>,
    pub summary: String,
}

/// How late a receive stream is taken to be.
const STREAM_DELAY_MS: u64 = 250;
/// Kept free under the push-to-talk limit for the sound card's own delay.
const KEY_MARGIN_MS: u64 = 2_000;

impl RadioArgs {
    /// Audio that fits one key-down with time to spare, so the watchdog
    /// never has to cut a planned over short.
    pub fn max_over_ms(&self) -> u64 {
        self.max_tx_s
            .saturating_mul(1000)
            .saturating_sub(self.ptt_lead_ms)
            .saturating_sub(self.ptt_tail_ms)
            .saturating_sub(KEY_MARGIN_MS)
    }

    fn connect_rigctld(&self, managed: Option<&Managed>) -> Result<RigctldPtt, String> {
        let addr = managed.map_or(self.rig.rigctld, Managed::addr);
        let source = if self.ptt_data {
            PttSource::Data
        } else {
            PttSource::Default
        };
        RigctldPtt::connect(addr, source)
            .map_err(|e| format!("{e}; start rigctld for the radio, or give --rig-model"))
    }

    /// Open the sound card and set up push-to-talk.
    pub fn open(&self, single_thread: bool) -> Result<Radio, String> {
        let ptt_kind = self
            .ptt
            .ok_or("choose how to key the radio with --ptt rigctld or --ptt vox (or use --sim)")?;
        if !(0.0..=1.0).contains(&self.tx_level) {
            return Err("--tx-level must be from 0 to 1".to_string());
        }
        if self.max_tx_s == 0 {
            return Err("--max-tx-s must be above zero".to_string());
        }
        let input = self.audio.device(self.audio.audio_in.as_ref(), "in")?;
        let output = self.audio.device(self.audio.audio_out.as_ref(), "out")?;
        let capture =
            fathommodem_audio::open_capture(&input).map_err(|e| format!("audio input: {e}"))?;
        let playback = fathommodem_audio::open_playback(&output)
            .map_err(|e| format!("sound card output: {e}"))?;
        let (ptt, rigctld): (Box<dyn Ptt>, Option<Managed>) = match ptt_kind {
            PttKind::Vox => {
                if self.rig.rig_model.is_some() {
                    return Err("--rig-model needs --ptt rigctld".to_string());
                }
                (Box::new(NoPtt), None)
            }
            PttKind::Station => {
                if self.rig.rig_model.is_some() {
                    return Err(
                        "--rig-model needs --ptt rigctld; the station owns the radio".to_string(),
                    );
                }
                let lease = station::lease(self.station, Duration::from_secs(self.max_tx_s))
                    .map_err(|e| format!("station at {}: {e}", self.station))?;
                let audio = if self.ptt_data {
                    station::TxAudio::Data
                } else {
                    station::TxAudio::Usual
                };
                (Box::new(lease.with_audio(audio)), None)
            }
            PttKind::Rigctld => {
                if station::is_running(self.station).map_err(|e| e.to_string())? {
                    return Err(format!(
                        "fathom-stationd at {} owns the radio; use --ptt station",
                        self.station
                    ));
                }
                let managed = self.rig.managed()?;
                let ptt = self.connect_rigctld(managed.as_ref())?;
                (Box::new(ptt), managed)
            }
        };
        let max_key = Duration::from_secs(self.max_tx_s);
        let switch = PttSwitch::new(ptt, max_key)
            .map_err(|e| format!("cannot make sure the radio is unkeyed: {e}"))?;
        let summary = format!(
            "radio: input {} at {} Hz and output {} at {} Hz; PTT: {}; keyed for at most {} s",
            input.name,
            capture.rate(),
            output.name,
            playback.rate(),
            switch.describe(),
            self.max_tx_s
        );
        let mut config = RadioConfig::new(capture, playback, switch);
        let late =
            self.audio
                .audio_in_delay_ms
                .unwrap_or(if fathommodem_audio::is_stream(&input.name) {
                    STREAM_DELAY_MS
                } else {
                    0
                });
        config.rx_holdoff += Duration::from_millis(late);
        config.ptt_lead = Duration::from_millis(self.ptt_lead_ms);
        config.ptt_tail = Duration::from_millis(self.ptt_tail_ms);
        config.tx_gain = self.tx_level;
        config.runtime = RuntimeConfig {
            threading: if single_thread {
                Threading::Single
            } else {
                Threading::Threaded
            },
            ..RuntimeConfig::default()
        };
        Ok(Radio {
            config,
            rigctld,
            summary,
        })
    }
}

/// `audio-devices`: list sound cards.
pub fn list_devices() -> Result<(), String> {
    let mut devices = fathommodem_audio::streams();
    match fathommodem_audio::devices() {
        Ok(cards) => devices.extend(cards),
        // Streams need no sound system.
        Err(e) if devices.is_empty() => return Err(e.to_string()),
        Err(e) => eprintln!("fathommodem devices: cannot list the sound cards: {e}"),
    }
    if devices.is_empty() {
        println!("No sound cards or receive streams found.");
        return Ok(());
    }
    for d in devices {
        let dir = match (d.input, d.output) {
            (true, true) => "in/out",
            (true, false) => "in",
            (false, true) => "out",
            (false, false) => "-",
        };
        if d.description.is_empty() {
            println!("{:<7} {}", dir, d.name);
        } else {
            println!("{:<7} {}  ({})", dir, d.name, d.description);
        }
    }
    Ok(())
}

#[derive(Args)]
pub struct RigStatusArgs {
    #[command(flatten)]
    pub rig: RigArgs,
}

/// `rig-status`: ask the radio for its frequency and mode, without
/// keying it. The client is passive, so it does not send the `t` query
/// either, and the PTT line reports that.
pub fn rig_status(args: &RigStatusArgs) -> Result<(), String> {
    let managed = args.rig.managed()?;
    let addr = managed.as_ref().map_or(args.rig.rigctld, Managed::addr);
    let mut client = Client::connect(addr).map_err(|e| e.to_string())?;
    let freq = client.frequency().map_err(|e| e.to_string())?;
    println!("Radio at {addr}");
    println!("Frequency {:.6} MHz", freq / 1e6);
    match client.mode() {
        Ok((mode, width)) => println!("Mode {mode}, {width} Hz wide"),
        Err(e) => println!("Mode not read: {e}"),
    }
    match client.ptt() {
        Ok(on) => println!("Transmitting: {}", if on { "yes" } else { "no" }),
        Err(e) => println!("Transmit state not read: {e}"),
    }
    drop(managed);
    Ok(())
}

#[derive(Args)]
pub struct TwoToneArgs {
    #[command(flatten)]
    pub radio: RadioArgs,
    /// How long to transmit, in seconds.
    #[arg(help_heading = "Transmitting", long, value_name = "S", default_value_t = 10,
          value_parser = clap::value_parser!(u64).range(1..=30))]
    pub seconds: u64,
}

impl TwoToneArgs {
    fn length(&self) -> Result<Duration, String> {
        if self.seconds * 1000 > self.radio.max_over_ms() {
            return Err(format!(
                "{} s does not fit in --max-tx-s {}",
                self.seconds, self.radio.max_tx_s
            ));
        }
        Ok(Duration::from_secs(self.seconds))
    }
}

/// `two-tone`: key the radio once, play the test signal and unkey.
pub fn play_two_tone(args: &TwoToneArgs) -> Result<(), String> {
    let length = args.length()?;
    install_safety();
    let radio = args.radio.open(false)?;
    println!("{}", radio.summary);
    let io = RadioIo::start(radio.config).map_err(|e| format!("cannot start the radio: {e}"))?;
    println!(
        "Transmitting 700 and 1900 Hz for {} s. Press Ctrl+C to stop.",
        length.as_secs()
    );
    let sent = send_two_tone(io, length);
    drop(radio.rigctld);
    sent?;
    println!("Done. The radio is back in receive.");
    Ok(())
}

fn send_two_tone(io: RadioIo, length: Duration) -> Result<(), String> {
    io.transmit(two_tone(length)).map_err(|e| e.to_string())?;
    while io.is_sending() {
        std::thread::sleep(Duration::from_millis(20));
    }
    let events = io.take_events();
    let report = io.stop();
    for event in events {
        match event {
            RadioEvent::TxFailed(e) => return Err(format!("transmit failed, radio unkeyed: {e}")),
            RadioEvent::Watchdog => {
                return Err("ran past the PTT limit and was cut off".to_string());
            }
            // This command only transmits.
            RadioEvent::Overrun(_) | RadioEvent::CaptureLost(_) | RadioEvent::CaptureFailed(_) => {}
        }
    }
    if report.overs_sent == 1 {
        Ok(())
    } else {
        Err("the signal was not sent".to_string())
    }
}

/// Let go of the transmitter and stop rigctld on Ctrl-C, termination
/// and panics.
pub fn install_safety() {
    fathommodem_rig::release_on_panic();
    let _ = ctrlc::set_handler(|| {
        fathommodem_rig::shutdown();
        // stderr may be a pipe nobody reads any more. A failed write must
        // not stop the process from exiting.
        let _ = writeln!(std::io::stderr(), "Stopped. The radio is back in receive.");
        std::process::exit(130);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct T {
        #[command(flatten)]
        radio: RadioArgs,
    }

    #[derive(Parser)]
    struct Tone {
        #[command(flatten)]
        tone: TwoToneArgs,
    }

    #[test]
    fn the_test_signal_is_short() {
        let length = |args: &[&str]| {
            Tone::try_parse_from(std::iter::once("t").chain(args.iter().copied()))
                .map_err(|e| e.to_string())
                .and_then(|t| t.tone.length())
                .map(|l| l.as_secs())
        };
        assert_eq!(length(&[]), Ok(10));
        assert_eq!(length(&["--seconds", "30"]), Ok(30));
        for bad in ["0", "31"] {
            assert!(length(&["--seconds", bad]).is_err());
        }
        assert!(length(&["--max-tx-s", "10"]).is_err());
    }

    #[test]
    fn the_test_signal_keys_once_and_reports_a_radio_that_will_not() {
        use fathommodem_audio::fake::{Recorder, Silence};
        use fathommodem_rig::ptt::FakePtt;
        for refuse in [false, true] {
            let (ptt, heard) = (FakePtt::new(), Recorder::new(8000));
            let switch = PttSwitch::new(Box::new(ptt.clone()), Duration::from_secs(5)).unwrap();
            ptt.fail_keying(refuse);
            let config = RadioConfig::new(
                Box::new(Silence::new(8000, 1)),
                Box::new(heard.clone()),
                switch,
            );
            let sent = send_two_tone(RadioIo::start(config).unwrap(), Duration::from_secs(1));
            assert_eq!(sent.is_err(), refuse);
            assert_eq!(heard.samples().is_empty(), refuse);
            let keyed = ptt.log().iter().filter(|e| e.0).count();
            assert_eq!(keyed, usize::from(!refuse));
            assert!(!ptt.is_keyed());
        }
    }

    fn parse(args: &[&str]) -> RadioArgs {
        T::try_parse_from(std::iter::once("t").chain(args.iter().copied()))
            .unwrap()
            .radio
    }

    #[test]
    fn planned_overs_leave_room_under_the_key_limit() {
        assert_eq!(parse(&[]).max_over_ms(), 42_880);
        assert_eq!(
            parse(&["--max-tx-s", "20", "--ptt-lead-ms", "500"]).max_over_ms(),
            17_480
        );
        assert_eq!(parse(&["--max-tx-s", "1"]).max_over_ms(), 0);
    }

    #[test]
    fn a_radio_needs_a_ptt_choice_and_a_sound_card() {
        let e = parse(&["--audio", "null"]).open(false).err().unwrap();
        assert!(e.contains("--ptt"), "{e}");
        let e = parse(&["--ptt", "vox"]).open(false).err().unwrap();
        assert!(e.contains("--audio"), "{e}");
    }

    #[test]
    fn rig_settings_need_a_model() {
        let e = parse(&["--ptt", "rigctld", "--rig-device", "/dev/ttyUSB0"])
            .rig
            .managed()
            .err()
            .unwrap();
        assert!(e.contains("--rig-model"), "{e}");
    }

    #[test]
    fn levels_are_checked() {
        let e = parse(&["--audio", "null", "--ptt", "vox", "--tx-level", "2"])
            .open(false)
            .err()
            .unwrap();
        assert!(e.contains("--tx-level"), "{e}");
    }

    #[test]
    fn rigctld_must_answer() {
        // Accept the connection but close it without answering the PTT query.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let args = parse(&["--ptt", "rigctld", "--rigctld", &addr]);
        let peer = std::thread::spawn(move || drop(listener.accept().unwrap()));
        let result = args.connect_rigctld(None);
        peer.join().unwrap();
        let Err(error) = result else {
            panic!("accepted a silent rigctld");
        };
        assert!(error.contains("start rigctld"), "{error}");
    }

    #[test]
    fn a_fake_rigctld_keys_nothing_and_reports_status() {
        let fake = fathommodem_rig::rigctld::fake::FakeRigctld::start();
        let args = RigStatusArgs {
            rig: parse(&["--rigctld", &fake.addr().to_string()]).rig,
        };
        rig_status(&args).unwrap();
        assert!(fake.state().commands.iter().all(|c| !c.starts_with('T')));
    }
}
