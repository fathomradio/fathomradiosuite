//! What `--help` prints: an overview, and a page for each command.

/// The arguments of a command do not fit. `run` turns it into its usage lines.
pub const USAGE: &str = "the arguments do not fit";

const VERSION: &str = env!("CARGO_PKG_VERSION");

const OVERVIEW: &str = "\
Decodes and sends RTTY, PSK31, FT8, packet, pictures and other digital modes.

Usage: fathomdigital COMMAND [ARGUMENTS] [OPTIONS]

Receive and transmit:
  listen        Decode live audio from a sound input or a receive stream
  send          Transmit one message. This puts your radio on the air
  split         Show or set a separate transmit frequency at the station
  devices       List the sound inputs and outputs

Files and recordings:
  decode        Decode a WAV file
  encode        Write a message as audio to a WAV file
  picture       Write a picture as SSTV or HamDRM audio to a WAV file
  ssdv          Write the pictures in SSDV packets to a folder

Messages:
  packet        Show APRS and packet traffic. Receives only
  mail          Write, send and read APRS messages
  winlink       Write, send and read Winlink messages
  files         Send and receive files through FathomModem
  form          Write or read an ICS 213 general message
  macro         Keep message texts, and your callsign and grid square

Information:
  modes         List every mode with its status
  mode-options  Explain the options of each mode
  version       Show the version

Options:
  -h, --help       Show this help, or the help of the command before it
  -V, --version    Show the version

Examples:
  fathomdigital devices
  fathomdigital listen --mode ft8
  fathomdigital listen --find psk
  fathomdigital decode recording.wav --mode psk31
  fathomdigital macro set mycall N0CALL
  fathomdigital help send";

/// Each command, with its page: usage lines, a blank line, what it does.
const COMMANDS: &[(&str, &str)] = &[
    (
        "listen",
        "  fathomdigital listen [--input NAME | --stream [ADDRESS]] [OPTIONS]
                       [--find [rtty|psk|tones] | MODE OPTIONS]

Decodes live audio until you press Ctrl+C. It never transmits.

Options:
  --input NAME       Sound input. Without it, the system default. See
                     fathomdigital devices
  --stream [ADDRESS] Receive stream of another Fathom app, by address or name.
                     Default 127.0.0.1:7312
  --seconds N        Stop after this time
  --save FILE        Also record the audio to a WAV or Opus file
  --find [KIND]      Search for signals: rtty, psk or tones, which are DominoEX,
                     THOR and MFSK. Without KIND, every RTTY and PSK signal
  MODE OPTIONS       See fathomdigital help mode-options",
    ),
    (
        "decode",
        "  fathomdigital decode FILE.wav [--find [rtty|psk|tones] | MODE OPTIONS]

Decodes a recording and prints the text.

  --find [KIND]      Search for signals: rtty, psk or tones, which are DominoEX,
                     THOR and MFSK. Without KIND, every RTTY and PSK signal
  MODE OPTIONS       See fathomdigital help mode-options

Examples:
  fathomdigital decode recording.wav --find
  fathomdigital decode recording.wav --mode ft8",
    ),
    (
        "encode",
        "  fathomdigital encode FILE.wav TEXT [MODE OPTIONS] [--rsid]

Writes a message as audio to a new WAV file. Nothing is transmitted.

  --rsid             Begin with the mode ID (RSID)
  MODE OPTIONS       See fathomdigital help mode-options",
    ),
    (
        "send",
        "  fathomdigital send TEXT --output NAME|default|none [OPTIONS] [MODE OPTIONS]
  fathomdigital send --macro NAME [--with FIELD=VALUE]...
                     --output NAME [OPTIONS]
  fathomdigital send --form FILE --output NAME [OPTIONS]

Transmits one message. Fathom Station controls the transmitter, and you have to
allow transmitting there. Ctrl+C stops it.

Options:
  --output NAME      Sound output connected to the radio. default is the system
                     default, and none plays nothing
  --macro NAME       Transmit a saved message. See fathomdigital help macro
  --with FIELD=VALUE Fill in a field of it, such as call=K1ABC
  --form FILE        Transmit a message form
  --turn WHEN        FT8 and FT4: transmit in the next, even or odd period
  --rsid             Begin with the mode ID (RSID)
  --save FILE        Also write the audio to a WAV file
  --station ADDRESS  Default 127.0.0.1:7311
  --rigctld ADDRESS  Without a station, control the transmitter through rigctld
  --max-tx-s SECONDS Time limit of a transmission. Default 60
  --ptt-lead-ms MS   Wait between transmit on and the first sound. Default 100
  --ptt-tail-ms MS   Wait between the last sound and transmit off. Default 200
  MODE OPTIONS       See fathomdigital help mode-options",
    ),
    (
        "split",
        "  fathomdigital split show|off|MHZ [--station ADDRESS]

Shows or sets a separate transmit frequency (split) at the station.

  MHZ                Transmit frequency, such as 14.080
  --station ADDRESS  Default 127.0.0.1:7311",
    ),
    (
        "devices",
        "  fathomdigital devices

Lists the sound inputs and outputs with the names that --input and --output
take.",
    ),
    (
        "picture",
        "  fathomdigital picture FILE.wav --mode FORMAT [PICTURE.png]

Writes a picture as SSTV audio to a new WAV file. Without PICTURE.png it is a
test pattern. Nothing is transmitted.

  FORMAT             martin-1, scottie-1, robot-36, pd-120 and others

  fathomdigital picture FILE.wav --mode hamdrm --call CALL PICTURE [OPTIONS]

Writes a picture file of any kind as digital HamDRM audio.

  --robust a|b|e     e holds best on a poor path, a is fastest. Default b
  --points 4|16|64   More are faster and need a stronger signal. Default 16
  --spare 0..4       Parts to spare. With 4, half may be lost. Default 0",
    ),
    (
        "ssdv",
        "  fathomdigital ssdv FILE FOLDER

Writes the pictures in SSDV packets to FOLDER.

  FILE               The packets as bytes, as a satellite receiver saves them",
    ),
    (
        "packet",
        "  fathomdigital packet FILE.kiss|FILE.wav [OPTIONS]
  fathomdigital packet --audio [--input NAME | --stream [ADDRESS]] [OPTIONS]
  fathomdigital packet --kiss [ADDRESS] [OPTIONS]

Shows APRS and packet traffic from a file, from live audio or from a TNC. It
receives only.

Options:
  --input NAME       Sound input. Without it, the system default
  --stream [ADDRESS] Receive stream of another app. Default 127.0.0.1:7312
  --kiss [ADDRESS]   KISS TNC. Default 127.0.0.1:8302
  --baud RATE        300 for HF, 1200 for VHF and UHF. Default 1200
  --seconds N        Stop after this time
  --detail           Show every field and the raw bytes
  --pictures FOLDER  Save SSDV pictures in the frames there
  --publish [ADDRESS]
                     Show positions on the station's map.
                     Default 127.0.0.1:7311",
    ),
    (
        "mail",
        "  fathomdigital mail list
  fathomdigital mail queue TO TEXT
  fathomdigital mail listen --call CALL [--kiss ADDRESS] [--seconds N]
  fathomdigital mail send NUMBER --call CALL --kiss ADDRESS [--path CALLS]
                          [--wait SECONDS]
  fathomdigital mail ack NUMBER --kiss ADDRESS [--path CALLS]

Keeps APRS messages. queue only writes one. send and ack transmit through a TNC.
Anyone can read APRS messages.

  NUMBER             The number that list shows

Options:
  --call CALL        My callsign, with SSID
  --kiss ADDRESS     KISS TNC. listen uses 127.0.0.1:8302 by default
  --path CALLS       Digipeaters, such as WIDE1-1. Without it, direct
  --wait SECONDS     How long to wait for the acknowledgement. Default 30
  --file FILE        Another mailbox file",
    ),
    (
        "winlink",
        "  fathomdigital winlink list
  fathomdigital winlink write --call CALL --to ADDRESS[,ADDRESS] --subject TEXT
                              [--cc ADDRESS] [--attach FILE] TEXT
  fathomdigital winlink position --call CALL --lat DEGREES --lon DEGREES [TEXT]
  fathomdigital winlink show NUMBER
  fathomdigital winlink save NUMBER FILE_NUMBER PATH
  fathomdigital winlink again NUMBER
  fathomdigital winlink remove NUMBER
  fathomdigital winlink internet on|off
  fathomdigital winlink connect internet --call CALL [--server HOST:PORT]
  fathomdigital winlink connect packet GATEWAY --call CALL [--tnc ADDRESS]
                              [--port N] [--via CALL,CALL]
  fathomdigital winlink connect modem GATEWAY --call CALL [--modem ADDRESS]
  fathomdigital winlink wait packet --call CALL [--tnc ADDRESS] [--port N]
  fathomdigital winlink wait modem --call CALL [--modem ADDRESS]

Keeps Winlink messages. write only adds one to the outbox. connect sends the
outbox and fetches new messages. With packet or modem this transmits. wait
answers the next station that calls within an hour, which transmits too. That
station gets only messages addressed to itself alone. Winlink messages are not
encrypted.

  NUMBER             The number that list shows
  again              Put a message back in the outbox

Options:
  --dir FOLDER       Another message folder
  --password-file FILE
                     File with your Winlink password, for connect. Lines after
                     the first can be CALL PASSWORD, for --also
  --peer             The station is no gateway. It gets only messages addressed
                     to itself alone
  --also CALL,CALL   Fetch for these callsigns and tactical addresses too
  --tnc ADDRESS      AGWPE TNC. Default 127.0.0.1:8000
  --port N           Channel of the TNC. Default 0
  --modem ADDRESS    FathomModem. Default 127.0.0.1:8303",
    ),
    (
        "files",
        "  fathomdigital files list
  fathomdigital files listen [--seconds N]
  fathomdigital files send FILE --to CALL [--resumable]
  fathomdigital files broadcast FILE
  fathomdigital files resume NUMBER
  fathomdigital files save NUMBER FILE
  fathomdigital files delete NUMBER

Sends and receives files through a running FathomModem. send, broadcast and
resume transmit with the modem's radio. So does listen, to answer stations that
call while it runs. Files are not encrypted.

  NUMBER             The number that list shows

Options:
  --to CALL          Station that receives the file
  --resumable        Allow resuming after an interruption. Experimental
  --modem ADDRESS    Default 127.0.0.1:8303
  --dir FOLDER       Another folder for received files",
    ),
    (
        "form",
        "  fathomdigital form new --to TEXT --from TEXT --subject TEXT --message TEXT
                         [OPTIONS]
  fathomdigital form read FILE

Writes an ICS 213 general message as text, or shows one that was received.
Nothing is transmitted.

Options:
  --incident TEXT    Name of the incident
  --approved TEXT    Who approved the message
  --date YYYY-MM-DD  Default today
  --time HHMMZ       Default now, UTC
  --out FILE         Write to a new file instead of the screen",
    ),
    (
        "macro",
        "  fathomdigital macro list
  fathomdigital macro set mycall|mygrid|myname|myexchange VALUE
  fathomdigital macro save NAME TEXT
  fathomdigital macro remove NAME
  fathomdigital macro show NAME [--with FIELD=VALUE]...

Keeps message texts, and the details of your station that they use. The app uses
the same ones.

Options:
  --with FIELD=VALUE Fill in a field, such as call=K1ABC
  --macros FILE      Another message file

Example:
  fathomdigital macro save CQ \"CQ CQ de {mycall} {mycall} {mygrid} k\"",
    ),
    (
        "modes",
        "  fathomdigital modes

Lists every mode: its name for --mode, its family, whether it works yet, its
width in Hz and its full name.",
    ),
    (
        "version",
        "  fathomdigital version

Shows the version.",
    ),
    (
        "mode-options",
        "  fathomdigital listen|decode|encode|send ... --mode MODE [OPTIONS]

--center sets the audio frequency in Hz. --reverse swaps the tones, for a signal
on the other sideband.

Keyboard modes:
  rtty-45, rtty-50, rtty-75      [--center 2210] [--shift 170] [--reverse]
  psk31, qpsk31 and others       [--center 1000] [--reverse]
  dominoex-11, thor-16, mfsk16, olivia-8-250, contestia-8-250,
  mt63-1000-long and others      [--center 1500] [--reverse]
  hell, hell-smt, hell-cmt       [--center 1000]

Timed modes. Your clock must be right to about a second:
  ft8, ft4                       [--depth fast|normal|deep] [--up-to HZ]
  wspr
  jt65-a to jt65-c, jt9-a to jt9-h, jt4-a to jt4-g
  For encode and send, --center is where to transmit. Default 1500, or 1525
  for FT8 and FT4

  freedv                         Digital voice [--speech FOLDER]. encode takes a
                                 WAV file with speech in place of TEXT. To talk,
                                 use the window

Receive only:
  navtex                         [--center 1700] [--reverse] [--messages FOLDER]
  sitor-b                        [--center 1700] [--reverse]
  sstv                           [--pictures FOLDER]
  hamdrm                         Digital pictures [--pictures FOLDER]
  wefax                          [--charts FOLDER] [--start 120/576]
  pocsag                         [--as numeric|text]
  ale-2g                         Calls between ALE stations
  rsid                           The mode IDs in the audio
  funcube, ax100                 Satellite telemetry
  hades                          AMSAT-EA satellites [--pictures FOLDER]
  wwv                            Time signals of WWV and WWVH",
    ),
];

fn page(command: &str) -> Option<&'static str> {
    COMMANDS
        .iter()
        .find(|(name, _)| *name == command)
        .map(|(_, page)| *page)
}

pub fn version() -> String {
    format!("fathomdigital {VERSION}")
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
            format!("fathomdigital: the arguments of {command} do not fit\nUsage:\n{usage}\nSee fathomdigital {command} --help")
        }
        None => format!("fathomdigital: there is no command {command:?}. See fathomdigital --help"),
    }
}

/// An error of a command, with the way to its help where that says more.
pub fn explain(command: &str, error: String) -> String {
    if error == USAGE {
        misused(command)
    } else if error.starts_with("unknown option") || error.ends_with("does not apply here") {
        format!("fathomdigital: {error}. See fathomdigital {command} --help")
    } else {
        format!("fathomdigital: {error}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_page_and_a_line_in_the_overview() {
        for (name, page) in COMMANDS {
            assert!(OVERVIEW.contains(&format!("\n  {name} ")), "{name}");
            let own = format!("  fathomdigital {name}");
            assert!(page.contains(&own) || *name == "mode-options", "{name}");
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
        let own = misused("listen");
        assert!(own.contains("  fathomdigital listen "));
        assert_eq!(own.matches("\n  fathomdigital ").count(), 1);
        assert_eq!(explain("listen", USAGE.into()), own);
    }
}
