// SPDX-License-Identifier: GPL-2.0-or-later

//! `fathom-netaudio`: receive audio over a private network, in and out.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use fathom_netaudio::card::{Channels, Ear, Input};
use fathom_netaudio::net::{place, Own};
use fathom_netaudio::run::{
    sessions, tcp_send, Heard, Receive, Receiver, SendTo, Sender, Tcp, TcpReceiver,
};
use fathom_netaudio::sdp::{plain, Session};
use fathom_netaudio::transmit::{transmit, Way};
use fathom_netaudio::vban;
use fathom_netaudio::{Coding, Format, LAW_RATE};
use fathom_stream::{find_stream, named_streams, streams_dir, Listing};

const HELP: &str = concat!(
    "fathom-netaudio ",
    env!("CARGO_PKG_VERSION"),
    "\n",
    "\
Carries receiver and transmitter audio over a private network.

Nothing is encrypted, and anyone on the network can listen or send. Use it only
on a network you trust. This program cannot tune the radio or start a
transmission.

Usage: fathom-netaudio COMMAND [OPTIONS]

RTP audio:
  receive --own ADDRESS:PORT --rate HZ [--channels N] [--coding NAME]
          [--channel N] [--type N] [--group ADDRESS] [--from ADDRESS]
  receive --own ADDRESS --description FILE [--from ADDRESS]
      Receive audio from the network and offer it to the apps here
  send --own ADDRESS --to ADDRESS:PORT [--name TEXT] [--coding NAME]
       [--description FILE] [--announce]
      Send a receive stream to one computer or a group
  sessions --own ADDRESS
      List audio that others announce. This can take a few minutes

VBAN audio:
  vban-receive --own ADDRESS[:PORT] --name STREAM --rate HZ [--channel N]
               [--from ADDRESS]
  vban-send --own ADDRESS --to ADDRESS[:PORT] --name STREAM [--coding NAME]
      Receive or send a VBAN stream. Default port 6980
  vban-streams --own ADDRESS[:PORT]
      List the VBAN streams arriving at this computer

Plain 16-bit samples over TCP:
  tcp-receive --at ADDRESS:PORT --rate HZ --channels N [--channel N]
              [--big-endian] [--wait]
  tcp-send --at ADDRESS:PORT [--big-endian] [--wait]
      Read from or write to a sound server. With --wait the server connects
      here, and --at is this computer's address

Transmit audio:
  transmit --input NAME --own ADDRESS --to ADDRESS:PORT [--rate HZ]
           [--coding NAME] [--type N] [--station ADDRESS]
  tcp-transmit --input NAME --at ADDRESS:PORT [--rate HZ] [--big-endian]
               [--wait] [--station ADDRESS]
      Send a sound input to a radio on the network, only while the station here
      is transmitting. Choose the monitor of the virtual sound card that your
      app plays to, never a microphone in the room

Lists and channels:
  streams
      List the receive streams on this computer
  inputs
      List the sound inputs
  channels --input NAME [--left-as NAME] [--right-as NAME] [--rate HZ]
      Offer the left and right channel of a sound input as separate streams,
      for a radio with a receiver on each

Options:
  --own ADDRESS      This computer's address on the network. For IPv6 groups and
                     fe80 addresses add the interface, such as %2
  --stream ADDRESS   Receive stream to send, by address or name. Default
                     127.0.0.1:7312
  --as NAME          Name of the stream offered to the apps. Each stream needs
                     its own name. The port is then chosen automatically
  --coding NAME      L8, L16 or L24 for 8, 16 or 24-bit samples, or PCMU or PCMA
                     (G.711, 8000 Hz, not for VBAN). Default L16
  --channel N        Channel to use, counted from 1. Default 1
  --type N           RTP payload type. Default 96, or 0 for PCMU and 8 for PCMA
                     at 8000 Hz with one channel
  -h, --help         Show this help
  -V, --version      Show the version
"
);

/// The options that stand alone.
const SWITCHES: [&str; 3] = ["announce", "big-endian", "wait"];

fn folder() -> Result<PathBuf, String> {
    streams_dir().ok_or_else(|| "this user has no data folder".into())
}

struct Options(HashMap<String, String>);

impl Options {
    fn read(args: impl Iterator<Item = String>, known: &[&str]) -> Result<Self, String> {
        let mut args = args;
        let mut all = HashMap::new();
        while let Some(arg) = args.next() {
            let name = arg
                .strip_prefix("--")
                .filter(|name| known.contains(name))
                .ok_or_else(|| format!("`{arg}` is not known here"))?;
            let value = if SWITCHES.contains(&name) {
                String::new()
            } else {
                args.next()
                    .ok_or_else(|| format!("--{name} needs a value"))?
            };
            if all.insert(name.to_string(), value).is_some() {
                return Err(format!("--{name} is given twice"));
            }
        }
        Ok(Self(all))
    }
    fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }
    fn text(&self, name: &str) -> Result<&str, String> {
        self.0
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| format!("--{name} is needed"))
    }
    fn number<T: std::str::FromStr>(&self, name: &str, usual: Option<T>) -> Result<T, String> {
        match (self.0.get(name), usual) {
            (None, Some(usual)) => Ok(usual),
            _ => {
                let text = self.text(name)?;
                text.parse()
                    .map_err(|_| format!("--{name} cannot be `{text}`"))
            }
        }
    }
    fn address(&self, name: &str) -> Result<Option<IpAddr>, String> {
        if self.has(name) {
            self.number(name, None).map(Some)
        } else {
            Ok(None)
        }
    }
    /// The stream to read, by address or by name.
    fn stream(&self) -> Result<SocketAddr, String> {
        let Some(text) = self.0.get("stream") else {
            return Ok(fathom_stream::default_addr());
        };
        if let Ok(addr) = text.parse() {
            return Ok(addr);
        }
        find_stream(&folder()?, text)
            .map(|one| one.addr)
            .map_err(|e| e.to_string())
    }
    /// Where to offer a stream. One with a name needs no fixed port.
    fn offered(&self) -> Result<SocketAddr, String> {
        let mut usual = fathom_stream::default_addr();
        if self.has("as") {
            usual.set_port(0);
        }
        self.number("stream", Some(usual))
    }
    /// List what is offered under its name, when it was given one.
    fn listed(
        &self,
        name_it: impl FnOnce(&Path, &str) -> Result<Listing, String>,
    ) -> Result<Option<Listing>, String> {
        match self.0.get("as") {
            Some(name) => name_it(&folder()?, name).map(Some),
            None => Ok(None),
        }
    }
    fn coding(&self) -> Result<Coding, String> {
        self.number("coding", Some(Coding::L16))
            .map_err(|_| "--coding is L8, L16, L24, PCMU or PCMA".into())
    }
    /// The rate to open a sound input at, when one is given.
    fn rate(&self) -> Result<Option<u32>, String> {
        (self.has("rate").then(|| self.number("rate", None))).transpose()
    }
    fn payload_type(&self, format: Format) -> Result<u8, String> {
        match self.number("type", Some(format.payload_type()))? {
            all @ 0..=127 => Ok(all),
            _ => Err("--type is a number from 0 to 127".into()),
        }
    }
    /// The channel to take, counted from 0.
    fn channel(&self, format: Format) -> Result<u16, String> {
        let channel: u16 = self.number("channel", Some(1))?;
        if (1..=format.channels).contains(&channel) {
            Ok(channel - 1)
        } else {
            Err(format!(
                "there is no channel {channel} of {}",
                format.channels
            ))
        }
    }
}

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let action = args.next().unwrap_or_default();
    let result = match action.as_str() {
        "receive" => Options::read(
            args,
            &[
                "own",
                "coding",
                "rate",
                "channels",
                "channel",
                "type",
                "group",
                "from",
                "description",
                "stream",
                "as",
            ],
        )
        .and_then(|o| receive(&o)),
        "send" => Options::read(
            args,
            &[
                "own",
                "to",
                "name",
                "coding",
                "description",
                "announce",
                "stream",
            ],
        )
        .and_then(|o| send(&o)),
        "streams" => Options::read(args, &[]).and_then(|_| streams()),
        "sessions" => Options::read(args, &["own"]).and_then(|o| list(&o)),
        "tcp-receive" => Options::read(
            args,
            &[
                "at",
                "rate",
                "channels",
                "channel",
                "big-endian",
                "wait",
                "stream",
                "as",
            ],
        )
        .and_then(|o| tcp_in(&o)),
        "tcp-send" => {
            Options::read(args, &["at", "big-endian", "wait", "stream"]).and_then(|o| tcp_out(&o))
        }
        "vban-receive" => Options::read(
            args,
            &["own", "name", "rate", "channel", "from", "stream", "as"],
        )
        .and_then(|o| vban_in(&o)),
        "vban-send" => Options::read(args, &["own", "to", "name", "coding", "stream"])
            .and_then(|o| vban_out(&o)),
        "vban-streams" => Options::read(args, &["own"]).and_then(|o| vban_list(&o)),
        "transmit" => Options::read(
            args,
            &["input", "own", "to", "rate", "coding", "type", "station"],
        )
        .and_then(|o| on_air(&o, false)),
        "tcp-transmit" => Options::read(
            args,
            &["input", "at", "rate", "big-endian", "wait", "station"],
        )
        .and_then(|o| on_air(&o, true)),
        "channels" => Options::read(args, &["input", "left-as", "right-as", "rate"])
            .and_then(|o| channels(&o)),
        "inputs" => Options::read(args, &[]).and_then(|_| inputs()),
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        "--version" | "-V" => {
            println!("fathom-netaudio {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        "" => {
            eprint!("{HELP}");
            return ExitCode::from(2);
        }
        other => {
            eprintln!("fathom-netaudio: unknown command {other}. See fathom-netaudio --help");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("fathom-netaudio: {err}");
            ExitCode::from(1)
        }
    }
}

/// Every action goes on until the operator ends the program.
static NEVER: AtomicBool = AtomicBool::new(false);

fn say(text: String) {
    eprintln!("{text}");
}

fn trust() {
    say("Nothing here is encrypted, and nothing proves who the other end is. Use it only on a network you trust".into());
}

fn receive(o: &Options) -> Result<(), String> {
    let from = o.address("from")?;
    let want = if o.has("description") {
        for name in ["coding", "rate", "channels", "type", "group"] {
            if o.has(name) {
                return Err(format!("--{name} is in the description already"));
            }
        }
        let file = o.text("description")?;
        let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        let session =
            Session::read(&text).map_err(|why| format!("{file} cannot be used: {why}"))?;
        let own: Own = o.text("own")?.parse()?;
        if !session.to.is_multicast() && session.to != own.ip {
            return Err(format!(
                "that audio goes to {}, and not to {own}",
                session.to
            ));
        }
        Receive {
            own,
            port: session.port,
            group: session.to.is_multicast().then_some(session.to),
            from,
            payload_type: session.payload_type,
            format: session.format,
            channel: o.channel(session.format)?,
            stream: o.offered()?,
        }
    } else {
        let (own, port) = place(o.text("own")?)?;
        let coding = o.coding()?;
        let format = Format::new(
            coding,
            o.number("rate", coding.is_law().then_some(LAW_RATE))?,
            o.number("channels", Some(1))?,
        )?;
        let payload_type = o.payload_type(format)?;
        Receive {
            own,
            port,
            group: o.address("group")?,
            from,
            payload_type,
            format,
            channel: o.channel(format)?,
            stream: o.offered()?,
        }
    };
    let format = want.format;
    let at = want.group.unwrap_or(want.own.ip);
    let mut receiver = Receiver::bind(want)?;
    let _listing = o.listed(|dir, name| receiver.name(dir, name))?;
    trust();
    say(format!(
        "Waiting at {at} port {} for {} at {} Hz, {} channel(s)",
        receiver.port(),
        format.coding.name(),
        format.rate,
        format.channels
    ));
    say(format!(
        "The apps read it as the receive stream {}",
        receiver.stream()
    ));
    receiver.run(&NEVER, &mut say).map(|_| ())
}

fn send(o: &Options) -> Result<(), String> {
    let (to, port) = place(o.text("to")?)?;
    let mut own: Own = o.text("own")?.parse()?;
    if own.network == 0 {
        own.network = to.network;
    }
    let sender = Sender::open(SendTo {
        own,
        to: to.ip,
        port,
        name: o.number("name", Some("Receive audio".to_string()))?,
        announce: o.has("announce"),
        coding: o.coding()?,
        stream: o.stream()?,
    })?;
    let session = sender.session();
    if o.has("description") {
        let file = o.text("description")?;
        fs::write(file, session.write()).map_err(|e| format!("{file}: {e}"))?;
        say(format!("The description for a receiver is in {file}"));
    }
    trust();
    say(format!("Sending {}", session_text(session)));
    if o.has("announce") {
        say("It is announced for the first time in 3 to 7 minutes, and then about every 5".into());
    }
    sender.run(&NEVER, &mut say).map(|_| ())
}

fn session_text(s: &Session) -> String {
    format!(
        "`{}` to {} port {} as type {}, {} at {} Hz, {} channel(s)",
        plain(&s.name),
        s.to,
        s.port,
        s.payload_type,
        s.format.coding.name(),
        s.format.rate,
        s.format.channels
    )
}

fn inputs() -> Result<(), String> {
    for one in fathom_audio::input_devices().map_err(|e| e.to_string())? {
        println!("{}", one.name);
    }
    Ok(())
}

/// Offer the channels of a sound input under their names.
fn channels(o: &Options) -> Result<(), String> {
    let name = o.text("input")?;
    let ear = Input::open(name, o.rate()?, true)?;
    let names = ["left-as", "right-as"].map(|side| o.0.get(side).map(String::as_str));
    let mut channels = Channels::offer(&folder()?, names, ear.rate())?;
    say(format!(
        "The sound input `{name}` runs at {} Hz. The apps can read {}",
        ear.rate(),
        names
            .into_iter()
            .flatten()
            .map(|name| format!("`{name}`"))
            .collect::<Vec<_>>()
            .join(" and ")
    ));
    channels.run(ear, &NEVER)
}

/// Send to a radio while the station has it keyed.
fn on_air(o: &Options, by_tcp: bool) -> Result<(), String> {
    let name = o.text("input")?;
    let rate = o.rate()?;
    let nowhere = fathom_stream::default_addr();
    let way = if by_tcp {
        Way::Tcp(tcp(o, nowhere)?)
    } else {
        let (to, port) = place(o.text("to")?)?;
        let mut own: Own = o.text("own")?.parse()?;
        if own.network == 0 {
            own.network = to.network;
        }
        // As it is sent: with one channel, and G.711 at its own rate.
        let sent = Format::new(o.coding()?, LAW_RATE, 1)?;
        Way::Rtp {
            to: SendTo {
                own,
                to: to.ip,
                port,
                name: "Transmit audio".into(),
                announce: false,
                coding: o.coding()?,
                stream: nowhere,
            },
            payload_type: o.payload_type(sent)?,
        }
    };
    let usual = SocketAddr::from(([127, 0, 0, 1], fathom_ipc::DEFAULT_PORT));
    let station = o.number("station", Some(usual))?;
    let ear = Input::open(name, rate, false)?;
    trust();
    say(format!(
        "The sound input `{name}` runs at {} Hz",
        ear.rate()
    ));
    transmit(
        ear,
        way,
        station,
        &NEVER,
        |text| {
            say(format!(
                "Sends while the station has the radio keyed: {text}"
            ))
        },
        &mut say,
    )
}

/// An address with a port, or with the usual one of VBAN.
fn vban_place(text: &str) -> Result<(Own, u16), String> {
    match text.parse() {
        Ok(own) => Ok((own, vban::PORT)),
        Err(_) => place(text),
    }
}

fn vban_in(o: &Options) -> Result<(), String> {
    let (own, port) = vban_place(o.text("own")?)?;
    let channel: u16 = o.number("channel", Some(1))?;
    let mut receiver = vban::Receiver::bind(vban::Receive {
        own,
        port,
        name: o.text("name")?.into(),
        from: o.address("from")?,
        rate: o.number("rate", None)?,
        channel: (channel.checked_sub(1)).ok_or("the first channel is 1")?,
        stream: o.offered()?,
    })?;
    let _listing = o.listed(|dir, name| receiver.name(dir, name))?;
    trust();
    say(format!(
        "Waiting at {own} port {} for the VBAN stream `{}`",
        receiver.port(),
        o.text("name")?
    ));
    say(format!(
        "The apps read it as the receive stream {}",
        receiver.stream()
    ));
    receiver.run(&NEVER, &mut say).map(|_| ())
}

fn vban_out(o: &Options) -> Result<(), String> {
    let (to, port) = vban_place(o.text("to")?)?;
    let mut own: Own = o.text("own")?.parse()?;
    if own.network == 0 {
        own.network = to.network;
    }
    let name = o.text("name")?;
    let coding = o.coding()?;
    let sender = vban::Sender::open(vban::SendTo {
        own,
        to: to.ip,
        port,
        name: name.into(),
        coding,
        stream: o.stream()?,
    })?;
    trust();
    say(format!(
        "Sending the VBAN stream `{name}` to {to} port {port}, {}-bit at {} Hz, 1 channel",
        8 * coding.octets(),
        sender.rate()
    ));
    sender.run(&NEVER, &mut say).map(|_| ())
}

fn vban_list(o: &Options) -> Result<(), String> {
    let (own, port) = vban_place(o.text("own")?)?;
    say(format!(
        "Waiting for VBAN streams at {own} port {port}. Each is listed once"
    ));
    vban::streams(own, port, &NEVER, &mut |found| println!("{found}"))
}

fn streams() -> Result<(), String> {
    let all = named_streams(&folder()?).map_err(|e| e.to_string())?;
    if all.is_empty() {
        say("No stream with a name runs on this computer".into());
    }
    for one in all {
        let audio = one.audio.map(|rate| format!("audio at {rate} Hz"));
        let iq = one.iq.map(|rate| format!("I/Q at {rate} Hz"));
        let what: Vec<_> = [audio, iq].into_iter().flatten().collect();
        println!(
            "{}: {} from {}, {}",
            one.name,
            what.join(" and "),
            one.from,
            one.addr
        );
    }
    Ok(())
}

fn list(o: &Options) -> Result<(), String> {
    let own: Own = o.text("own")?.parse()?;
    say("Waiting for announcements. Each comes about every 5 minutes".into());
    sessions(own, &NEVER, &mut |heard| match heard {
        Heard::New { from, session: s } => {
            println!("{from}: {}", session_text(&s));
            if s.to.is_multicast() {
                let own = if own.ip.is_ipv6() {
                    format!("[{own}]")
                } else {
                    own.to_string()
                };
                println!(
                    "  fathom-netaudio receive --own {own}:{} --group {} --type {} --coding {} --rate {} --channels {}",
                    s.port, s.to, s.payload_type, s.format.coding.name(), s.format.rate, s.format.channels
                );
            }
        }
        Heard::Unusable { from, why } => println!("{from}: a session that cannot be used: {why}"),
        Heard::Ended { from } => println!("{from}: a session ended"),
    })
}

fn tcp(o: &Options, stream: SocketAddr) -> Result<Tcp, String> {
    let (at, port) = place(o.text("at")?)?;
    at.check(None)?;
    Ok(Tcp {
        at: at.at(at.ip, port),
        waits: o.has("wait"),
        big: o.has("big-endian"),
        stream,
    })
}

fn tcp_in(o: &Options) -> Result<(), String> {
    let format = Format::new(
        Coding::L16,
        o.number("rate", None)?,
        o.number("channels", None)?,
    )?;
    let mut receiver = TcpReceiver::bind(tcp(o, o.offered()?)?, format, o.channel(format)?)?;
    let _listing = o.listed(|dir, name| receiver.name(dir, name))?;
    trust();
    if let Some(own) = receiver.own() {
        say(format!("A sound server can connect to {own}"));
    }
    say(format!(
        "The apps read it as the receive stream {}",
        receiver.stream()
    ));
    receiver.run(&NEVER, &mut say);
    Ok(())
}

fn tcp_out(o: &Options) -> Result<(), String> {
    let want = tcp(o, o.stream()?)?;
    trust();
    if want.waits {
        say(format!("A sound server can connect to {}", want.at));
    }
    let order = if want.big { "highest" } else { "lowest" };
    tcp_send(
        &want,
        &NEVER,
        |rate| {
            say(format!("The sound server must expect 1 channel of signed 16-bit samples, {order} octet first, at {rate} Hz"))
        },
        &mut say,
    )
}
