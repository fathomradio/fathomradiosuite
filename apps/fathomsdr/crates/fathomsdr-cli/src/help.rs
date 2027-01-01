//! What `--help` prints: an overview, and a page for each command.

/// The arguments of a command do not fit. `run` turns it into its usage lines.
pub const USAGE: &str = "the arguments do not fit";

const VERSION: &str = env!("CARGO_PKG_VERSION");

const OVERVIEW: &str = "\
Listens to, scans and records I/Q from files and SDR receivers. Receive only.

Usage: fathomsdr COMMAND [ARGUMENTS] [OPTIONS]

Listen:
  audio       Write the audio of one signal to a WAV file
  broadcast   Write an FM or AM broadcast station to a WAV file
  pipe        Send the audio of one signal to a decoder or another program
  window      See and hear a live receiver in the browser

Search:
  scan        Step through frequencies and report signals
  stations    Search a broadcast band for stations
  hunt        Check which stations listed in FathomLogger can be heard
  memories    Keep lists of frequencies, and exchange them with CHIRP

Record and share:
  record      Record a live receiver to a SigMF file
  import      Turn a WAV recording of another program into SigMF
  recordings  List the recordings of all Fathom apps on this computer
  schedule    Cut timed parts out of a recording
  serve       Offer a recording or receiver to the Fathom apps
  radios      Offer several receivers at once
  draft       Open a contact heard in a recording in FathomLogger

Check:
  inputs      List sound inputs, or show what a receiver can do
  inspect     Show what a recording holds
  plan        Check that several receivers fit into one capture
  simulate    Write a test recording with made-up signals

Options:
  -h, --help       Show this help, or the help of the command before it
  -V, --version    Show the version

Examples:
  fathomsdr simulate modes test.sigmf-meta
  fathomsdr inspect test.sigmf-meta
  fathomsdr record live:rtl 40m.sigmf-meta --center 7100000 --rate-in 1024000
  fathomsdr help live      Live receivers and their options";

/// Each command, with its page: usage lines, a blank line, what it does.
const COMMANDS: &[(&str, &str)] = &[
    (
        "plan",
        "  fathomsdr plan CENTER RATE GUARD FREQ:WIDTH [...]

Checks that receivers fit into one capture, and prints how far each is from the
center.

  CENTER RATE GUARD  Middle of the capture, samples per second, and the part to
                     leave out at each edge, all in Hz
  FREQ:WIDTH         Frequency and filter width of each receiver, in Hz

Example:
  fathomsdr plan 7100000 192000 6000 7074000:3000 7140000:6000",
    ),
    (
        "inspect",
        "  fathomsdr inspect RECORDING.sigmf-meta [RECORDING.sigmf-data]

Shows the sample rate, frequency, length and gaps of a recording, and any
problems found in it.",
    ),
    (
        "scan",
        "  fathomsdr scan SOURCE FREQ:WIDTH:MODE[:GRID] [...] [OPTIONS]

Steps through frequencies, stops where there is a signal, and reports what it
heard and when.

  SOURCE             RECORDING.sigmf-meta [RECORDING.sigmf-data], or live:rtl,
                     live:kiwi or live:soapy. See fathomsdr help live
  FREQ:WIDTH:MODE    Frequency and filter width in Hz, and the mode: am, fm,
                     usb, lsb or cw. For example 7074000:3000:usb
  GRID               Grid square of the transmitter, if known

Options:
  --bank FILE        Also scan the memories in this file. Can be repeated
  --group NAME       Only the memories of this group
  --dwell SECONDS    How long to wait on a silent frequency
  --hang SECONDS     How long to stay after a signal ends
  --open DB          Signal over noise that opens the squelch
  --close DB         Signal over noise below which it closes
  --tunes            Also report each frequency change
  --publish [ADDRESS]
                     Show signals with a known grid square on the station's map.
                     Default 127.0.0.1:7311

Example:
  fathomsdr scan live:rtl 7030000:500:cw 145500000:12000:fm --rate-in 1024000",
    ),
    (
        "audio",
        "  fathomsdr audio SOURCE FREQ:WIDTH:MODE OUT.wav [OPTIONS]

Writes the audio of one signal to OUT.wav and its timing to OUT.json. A live
receiver needs --seconds.

  SOURCE             RECORDING.sigmf-meta [RECORDING.sigmf-data], or live:rtl,
                     live:kiwi or live:soapy. See fathomsdr help live
  FREQ:WIDTH:MODE    Frequency and filter width in Hz, and the mode: am, fm,
                     usb, lsb or cw. For example 7074000:3000:usb

Options:
  --squelch          Only audio while a signal is there
  --open DB          Signal over noise that opens the squelch
  --close DB         Signal over noise below which it closes
  --fixed-level      Audio as strong as the signal is in the recording. Default:
                     weak and strong signals about equally loud
  --blanker          Remove impulse noise, such as ignition noise
  --reduce DB        Lower steady noise by up to this much. 12 suits most
                     listening. Leave it off for a decoder",
    ),
    (
        "stations",
        "  fathomsdr stations SOURCE fm|fm-200|am|am-10|sw [--bank FILE]

Searches a band for broadcast stations.

  SOURCE             RECORDING.sigmf-meta [RECORDING.sigmf-data], or live:rtl,
                     live:kiwi or live:soapy. See fathomsdr help live
  fm, fm-200         FM every 100 kHz, or every 200 kHz as in the Americas
  am, am-10          AM every 9 kHz, or every 10 kHz as in the Americas
  sw                 Shortwave, AM every 5 kHz in the broadcast bands from
                     2300 to 26100 kHz

Options:
  --bank FILE        Save the stations as memories in a new file",
    ),
    (
        "broadcast",
        "  fathomsdr broadcast SOURCE FREQ OUT.wav [--75us] [--mono] [--width HZ]
                     [--fixed-level]

Writes one broadcast station to OUT.wav, in stereo when it is strong enough, and
prints the name, program and text it sends. A live receiver needs
--seconds. Below 30 MHz it writes an AM station.

  SOURCE             RECORDING.sigmf-meta [RECORDING.sigmf-data], or live:rtl,
                     live:kiwi or live:soapy. See fathomsdr help live

Options:
  --75us             Treble setting for the Americas. Default 50 us
  --mono             Always mono
  --fixed-level      An AM station as strong as it is in the recording
  --width HZ         Filter width for an AM station. Default 10000",
    ),
    (
        "schedule",
        "  fathomsdr schedule RECORDING.sigmf-meta [RECORDING.sigmf-data]
                     SCHEDULE OUT_DIR [--check] [--station ADDRESS]

Copies timed parts of a recording into recordings of their own.

  SCHEDULE           A file with one part on each line:
                     NAME START SECONDS [every=SECONDS] [count=N] [center=HZ]
  OUT_DIR            Folder for the new recordings

Options:
  --check            List the plan and write nothing
  --station ADDRESS  Also add each recording to the station's activity list,
                     such as 127.0.0.1:7311",
    ),
    (
        "pipe",
        "  fathomsdr pipe SOURCE FREQ:WIDTH:MODE [OPTIONS]

Sends the audio of one signal to standard output as raw 16-bit little-endian
mono samples, for a decoder. Messages go to standard error.

  SOURCE             RECORDING.sigmf-meta [RECORDING.sigmf-data], or a live
                     source: live:test, live:sound, live:rtl, live:kiwi or
                     live:soapy. See fathomsdr help live
  FREQ:WIDTH:MODE    Frequency and filter width in Hz, and the mode: am, fm,
                     usb, lsb or cw. For example 7074000:3000:usb
                     The mode can also be iq: the filtered signal as I and Q

Options:
  --squelch          Only audio while a signal is there
  --open DB          Signal over noise that opens the squelch
  --close DB         Signal over noise below which it closes
  --fixed-level      Audio as strong as the signal is in the recording. Default:
                     weak and strong signals about equally loud
  --blanker          Remove impulse noise, such as ignition noise
  --reduce DB        Lower steady noise by up to this much. 12 suits most
                     listening. Leave it off for a decoder
  --speed TIMES      How many times real time to send at. 1 is real time.
                     Without it, a recording is sent as fast as it is read
  --rate HZ          Audio sample rate
  --udp ADDRESS      Send to a program on this computer instead, in real time,
                     such as 127.0.0.1:7355

Example:
  fathomsdr pipe live:rtl 7074000:3000:usb --rate-in 1024000 --rate 48000 \\
    | aplay -t raw -f S16_LE -c 1 -r 48000",
    ),
    (
        "serve",
        "  fathomsdr serve SOURCE [FREQ:WIDTH:MODE] [OPTIONS]

Offers the I/Q of a recording or receiver, and the audio of one signal when you
name it, to the Fathom apps on this computer.

  SOURCE             RECORDING.sigmf-meta [RECORDING.sigmf-data], or a live
                     source: live:test, live:sound, live:rtl, live:kiwi or
                     live:soapy. See fathomsdr help live
  FREQ:WIDTH:MODE    Frequency and filter width in Hz, and the mode: am, fm,
                     usb, lsb or cw. For example 7074000:3000:usb

Options:
  --listen ADDRESS   Where the apps connect. Default 127.0.0.1:7312
  --as NAME          Name of the stream in the apps. The port is then chosen
                     automatically
  --clients N        Wait for this many apps before starting. Default 1
  --speed TIMES      How many times real time to send at. 1 is real time.
                     Default 1
  --squelch          Only audio while a signal is there
  --open DB          Signal over noise that opens the squelch
  --close DB         Signal over noise below which it closes
  --blanker          Remove impulse noise, such as ignition noise
  --reduce DB        Lower steady noise by up to this much. 12 suits most
                     listening. Leave it off for a decoder",
    ),
    (
        "hunt",
        "  fathomsdr hunt LIVE_SOURCE [OPTIONS]

Listens on the frequency of every station listed in FathomLogger that the
receiver can reach, and tells the logger where there is a signal. The logger can
then skip the silent ones.

  LIVE_SOURCE        live:test, live:sound, live:rtl, live:kiwi or
                     live:soapy. See fathomsdr help live

Options:
  --as NAME          Name of the stream in the apps
  --station ADDRESS  Default 127.0.0.1:7311",
    ),
    (
        "radios",
        "  fathomsdr radios FILE

Offers several receivers to the Fathom apps at once. None starts unless all can.
One that fails later leaves the others running.

  FILE               One receiver on each line: NAME = and what would follow
                     fathomsdr serve",
    ),
    (
        "window",
        "  fathomsdr window LIVE_SOURCE [--listen ADDRESS] [--page DIR] [OPTIONS]

Shows a live receiver in the browser of this computer, as a waterfall with up to
eight receivers on it. Open the address it prints. The last ten minutes, or the
last 256 MB, can be heard again. No other computer can reach it. Ctrl+C ends it.

  LIVE_SOURCE        live:test, live:sound, live:rtl, live:kiwi or
                     live:soapy. See fathomsdr help live

Options:
  --listen ADDRESS   Address and port. Default 127.0.0.1:43122
  --page DIR         Where the built page is. Default: page beside the program,
                     or dist here

Example:
  fathomsdr window live:rtl --center 7100000 --rate-in 1024000",
    ),
    (
        "record",
        "  fathomsdr record LIVE_SOURCE OUT.sigmf-meta [OPTIONS]

Records a live receiver to a SigMF file, and adds it to the list of recordings
that all Fathom apps on this computer share.

  LIVE_SOURCE        live:test, live:sound, live:rtl, live:kiwi or
                     live:soapy. See fathomsdr help live

Options:
  --seconds N        How long to record. Without it, until Ctrl+C
  --station ADDRESS  Also add it to the station's activity list, such as
                     127.0.0.1:7311

Example:
  fathomsdr record live:rtl 40m.sigmf-meta --center 7100000 --rate-in 1024000",
    ),
    (
        "import",
        "  fathomsdr import IQ.wav OUT.sigmf-meta [OPTIONS]

Turns an I/Q recording that another program wrote as WAV into a SigMF one,
which all other commands and the app open. The WAV file is not changed, and
the copy needs about as much space again, or a third more from 24 bits.

The center and the start are taken from the file, or else from its name when
it is like NAME_20270101_120000Z_7100kHz.wav. Some programs write local time,
so compare the start that is shown and put it right with --start.

Options:
  --center HZ        Where the receiver was tuned
  --start UTC        When the recording began, such as 2027-01-01T12:00:00Z
  --order iq|qi      Which of I and Q is the left channel. With qi, a
                     recording that has upper and lower sideband exchanged
                     is put right. Default iq

Example:
  fathomsdr import evening.wav evening.sigmf-meta --center 7100000",
    ),
    (
        "recordings",
        "  fathomsdr recordings

Lists the recordings of all Fathom apps on this computer.",
    ),
    (
        "inputs",
        "  fathomsdr inputs [live:rtl[=HOST:PORT]|live:kiwi=HOST[:PORT]|
                    live:soapy[=ARGS]]

Lists the sound inputs with two channels and their sample rates. With a
receiver, shows what it is, what it can do, and where it was last used.",
    ),
    (
        "simulate",
        "  fathomsdr simulate modes|fm OUT.sigmf-meta [--seconds N]

Writes a test recording with made-up signals and lists them.

  modes              AM, FM, both sidebands and Morse code
  fm                 Three broadcast stations",
    ),
    (
        "draft",
        "  fathomsdr draft RECORDING.sigmf-meta FREQ:MODE CALL [OPTIONS]

Opens a contact in FathomLogger for you to check, with the frequency and the
time in the recording. Nothing is saved until you save it there.

Options:
  --at SECONDS       Where in the recording the contact was
  --note TEXT        A note for the contact
  --station ADDRESS  Default 127.0.0.1:7311",
    ),
    (
        "memories",
        "  fathomsdr memories list FILE [...] [--find TEXT] [--group NAME]
  fathomsdr memories add FILE LABEL FREQ:WIDTH:MODE[:GRID]
                         [--group NAME] [--lockout]
  fathomsdr memories import CHIRP.csv FILE
  fathomsdr memories export FILE CHIRP.csv

Keeps lists of frequencies for scan. add makes the file if there is none. import
and export exchange lists with CHIRP. Exported rows cannot transmit.

Options:
  --find TEXT        Only memories whose label holds this text
  --group NAME       Only this group, or the group to add to
  --lockout          Skip this memory when scanning",
    ),
    (
        "live",
        "  fathomsdr record|serve|pipe|window|hunt|scan|stations|audio|broadcast
      LIVE_SOURCE ... --rate-in HZ [--center HZ] [OPTIONS]

Live sources take the place of a recording. scan, stations, audio and broadcast
take live:rtl, live:kiwi and live:soapy. There --center can be left out, as in
pipe.

  live:test          Signals made on this computer, for trying things out
  live:sound[=NAME]  I and Q on the left and right channel of a sound input
  live:rtl[=HOST:PORT]
                     An RTL-SDR, through its program rtl_tcp. Start that first.
                     Default 127.0.0.1:1234
  live:kiwi=HOST[:PORT]
                     A KiwiSDR on the network, 12 kHz of it. Default port 8073.
                     Leave --rate-in out. A password goes into the environment
                     variable FATHOMSDR_KIWI_PASSWORD
  live:soapy[=ARGS]  Airspy, HackRF, SDRplay and others, in a build with
                     SoapySDR. ARGS choose one: driver=airspy

Tuning:
  --center HZ        Frequency in the middle of the capture
  --center dial      Follow the radio of the station on this computer
  --center last      Where the receiver was last used
  --offset HZ        How far the middle of the capture is above the radio's
                     frequency, with --center dial
  --dial-of ADDRESS  Station to follow. Default 127.0.0.1:7311
  --converter HZ     How far a converter before the receiver moves signals up.
                     Negative when it moves them down

Receiver:
  --rate-in HZ       Samples per second
  --gain DB          Without it, the receiver sets its own
  --seconds N        Stop after this time
  --order iq|qi      Swap I and Q with qi when the spectrum is mirrored
  --ppm N            Correct the oscillator, in parts per million
  --antenna NAME     Antenna socket, for live:soapy
  --direct i|q       Shortwave without the tuner, for an RTL-SDR wired for it
  --bias-tee on      Power an amplifier through the antenna socket until the
                     program ends. Never with an antenna that is a short circuit

While it runs:
  --control stdin    Take changes from the keyboard, one on each line:
                     gain DB, gain auto, center HZ. In pipe also dial HZ,
                     mute and unmute. Not in window, which has fields for it",
    ),
];

fn page(command: &str) -> Option<&'static str> {
    COMMANDS
        .iter()
        .find(|(name, _)| *name == command)
        .map(|(_, page)| *page)
}

pub fn version() -> String {
    format!("fathomsdr {VERSION}")
}

/// The page of a command, or the overview.
pub fn help(command: Option<&str>) -> Result<String, String> {
    match command {
        None => Ok(format!("{}\n{OVERVIEW}", version())),
        Some(name) => page(name)
            .map(|page| format!("{}\n\nUsage:\n{page}", version()))
            .ok_or_else(|| misused(name)),
    }
}

/// What to say when a command is unknown or its arguments do not fit: only
/// that command's lines, where the whole list would scroll the reason away.
pub fn misused(command: &str) -> String {
    match page(command) {
        Some(page) => {
            let usage = page.split("\n\n").next().unwrap_or(page);
            format!("fathomsdr: the arguments of {command} do not fit\nUsage:\n{usage}\nSee fathomsdr {command} --help")
        }
        None => format!("fathomsdr: there is no command {command:?}. See fathomsdr --help"),
    }
}

/// An error of a command, with the way to its help where that says more.
pub fn explain(command: &str, error: String) -> String {
    if error == USAGE {
        misused(command)
    } else if error.starts_with("unknown option") || error.ends_with("does not apply here") {
        format!("fathomsdr: {error}. See fathomsdr {command} --help")
    } else {
        format!("fathomsdr: {error}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_page_and_a_line_in_the_overview() {
        for (name, page) in COMMANDS {
            let listed = format!("\n  {name} ");
            assert!(OVERVIEW.contains(&listed) || *name == "live", "{name}");
            let own = format!("  fathomsdr {name}");
            assert!(page.contains(&own) || *name == "live", "{name}");
            assert!(page.contains("\n\n"), "{name}");
        }
    }

    #[test]
    fn lines_fit_a_terminal() {
        let pages = COMMANDS.iter().map(|(_, page)| *page).chain([OVERVIEW]);
        for line in pages.flat_map(str::lines) {
            assert!(line.chars().count() <= 80, "{line}");
        }
    }

    #[test]
    fn a_misused_command_shows_its_own_usage() {
        assert!(misused("bogus").contains("there is no command \"bogus\""));
        let own = misused("scan");
        assert!(own.contains("  fathomsdr scan "));
        assert_eq!(own.matches("\n  fathomsdr ").count(), 1);
        assert_eq!(explain("scan", USAGE.into()), own);
    }
}
