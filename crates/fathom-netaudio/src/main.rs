// SPDX-License-Identifier: MIT

//! `fathom-netaudio`: receive audio over a private network, in and out.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::net::{IpAddr, SocketAddr};
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;

use fathom_netaudio::net::{place, Own};
use fathom_netaudio::run::{
    sessions, tcp_send, Heard, Receive, Receiver, SendTo, Sender, Tcp, TcpReceiver, PAYLOAD_TYPE,
};
use fathom_netaudio::sdp::{plain, Session};
use fathom_netaudio::{Coding, Format};

const HELP: &str = "\
fathom-netaudio carries receive audio over a private network. It cannot key or
tune a radio. Nothing it sends or hears is encrypted, and anyone on the network
can listen or send in its place, so use it only on a network you trust.

  fathom-netaudio receive --own ADDRESS:PORT --rate HZ [--channels N]
      [--coding NAME] [--channel N] [--type N] [--group ADDRESS]
      [--from ADDRESS]
  fathom-netaudio receive --own ADDRESS --description FILE [--from ADDRESS]
      Offer RTP audio from the network to the apps on this computer.
  fathom-netaudio send --own ADDRESS --to ADDRESS:PORT [--name TEXT]
      [--coding NAME] [--description FILE] [--announce]
      Send a receive stream as RTP to one computer, or to a group.
  fathom-netaudio sessions --own ADDRESS
      List the audio that others announce. This can take some minutes.
  fathom-netaudio tcp-receive --at ADDRESS:PORT --rate HZ --channels N
      [--channel N] [--big-endian] [--wait]
  fathom-netaudio tcp-send --at ADDRESS:PORT [--big-endian] [--wait]
      Read from or write to a sound server that takes plain 16-bit samples.
      With --wait the server connects here, and --at is this computer's address.

  --own ADDRESS      this computer's address on the network to use. With IPv6,
                     %2 after it names the network, for groups and fe80
  --stream ADDRESS   the receive stream here (127.0.0.1:7312)
  --coding NAME      L8, L16 or L24, for samples of 8, 16 or 24 bits (L16)
  --channel N        the channel to take, from 1 (1)
  --type N           the RTP payload type of the audio (96)
";

/// The options that stand alone.
const SWITCHES: [&str; 3] = ["announce", "big-endian", "wait"];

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
    fn stream(&self) -> Result<SocketAddr, String> {
        self.number("stream", Some(fathom_stream::default_addr()))
    }
    fn coding(&self) -> Result<Coding, String> {
        self.number("coding", Some(Coding::L16))
            .map_err(|_| "--coding is L8, L16 or L24".into())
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
            ],
        )
        .and_then(|o| tcp_in(&o)),
        "tcp-send" => {
            Options::read(args, &["at", "big-endian", "wait", "stream"]).and_then(|o| tcp_out(&o))
        }
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprint!("{HELP}");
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
            stream: o.stream()?,
        }
    } else {
        let (own, port) = place(o.text("own")?)?;
        let format = Format::new(
            o.coding()?,
            o.number("rate", None)?,
            o.number("channels", Some(1))?,
        )?;
        let payload_type = o.number("type", Some(PAYLOAD_TYPE))?;
        if payload_type > 127 {
            return Err("--type is a number from 0 to 127".into());
        }
        Receive {
            own,
            port,
            group: o.address("group")?,
            from,
            payload_type,
            format,
            channel: o.channel(format)?,
            stream: o.stream()?,
        }
    };
    let format = want.format;
    let at = want.group.unwrap_or(want.own.ip);
    let mut receiver = Receiver::bind(want)?;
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

fn tcp(o: &Options) -> Result<Tcp, String> {
    let (at, port) = place(o.text("at")?)?;
    at.check(None)?;
    Ok(Tcp {
        at: at.at(at.ip, port),
        waits: o.has("wait"),
        big: o.has("big-endian"),
        stream: o.stream()?,
    })
}

fn tcp_in(o: &Options) -> Result<(), String> {
    let format = Format::new(
        Coding::L16,
        o.number("rate", None)?,
        o.number("channels", None)?,
    )?;
    let mut receiver = TcpReceiver::bind(tcp(o)?, format, o.channel(format)?)?;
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
    let want = tcp(o)?;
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
