//! What `--help` prints: an overview, and a page for each command.

/// The arguments of a command do not fit. `run` turns it into its usage lines.
pub const USAGE: &str = "the arguments do not fit";

const VERSION: &str = env!("CARGO_PKG_VERSION");

const OVERVIEW: &str = "\
Keeps a log of radio contacts. This is the command line of FathomLogger.

Usage: fathomlogger COMMAND [ARGUMENTS] [OPTIONS]

Log:
  search         Find contacts
  import         Add the contacts of an ADIF file
  export         Save all contacts as an ADIF file
  profile        Show or change your callsign, grid square and equipment
  path           Print where the logbook of FathomLogger is

Other Fathom apps and spots:
  listen         Store contacts that other Fathom apps log
  review         Look at contacts that differ from the stored ones
  station        Say whether Fathom Station is running
  telnet         Show the spots of FathomCW on this computer

Parks and summits:
  parks          Import or search a list of parks (POTA)
  summits        Import or search a list of summits (SOTA)

Contest and file tools:
  cabrillo       Turn an ADIF file into a Cabrillo contest log
  from-cabrillo  Turn a Cabrillo contest log into ADIF
  check-adif     Check an ADIF file and count its contacts
  validate       Check one contact without saving it

Shared logs:
  field          Exchange a log between computers with an encrypted file

Options:
  -h, --help     Show this help. fathomlogger COMMAND --help explains a command
  -V, --version  Show the version

LOG is a logbook file. fathomlogger path prints where yours is. Nothing here
transmits.

Examples:
  fathomlogger search \"$(fathomlogger path)\" call:N0CALL
  fathomlogger export \"$(fathomlogger path)\" backup.adi";

/// Each command, with its page: usage lines, a blank line, what it does.
const COMMANDS: &[(&str, &str)] = &[
    (
        "search",
        "  fathomlogger search LOG [QUERY] [--limit N]

Prints contacts, newest first. QUERY is a callsign or terms such as call:K1*,
band:20m, mode:CW, date:2026-12, park:US-9998, grid:FN31 or confirmed:no. All of
them have to match.

Options:
  --limit N      Contacts to print. Default 50

Example:
  fathomlogger search log.sqlite band:20m mode:CW --limit 10",
    ),
    (
        "import",
        "  fathomlogger import LOG FILE.adi

Adds the contacts of an ADIF file. Contacts that are in the log already are
skipped, so a file can be imported twice. If one record is not a valid contact,
nothing is imported. Contacts that differ from a stored one wait for
fathomlogger review.

Example:
  fathomlogger import log.sqlite old-log.adi",
    ),
    (
        "export",
        "  fathomlogger export LOG FILE.adi [--force]

Saves every contact as an ADIF file, which other logging programs can read.

Options:
  --force        Replace FILE.adi if it exists

Example:
  fathomlogger export log.sqlite backup.adi",
    ),
    (
        "profile",
        "  fathomlogger profile LOG [OPTIONS]

Shows your station details, or changes those you give. New contacts carry them.

Options:
  --call CALL           Your callsign
  --operator CALL       Who operates, if it is someone else
  --grid GRID           Your grid square, such as FN31
  --power WATTS         Transmit power
  --antenna TEXT        Antenna
  --rig TEXT            Radio
  --park REF[,REF...]   You are at these parks, such as US-9998
  --summit REF          You are on this summit, such as W1/HA-001
  --home                You are at neither

Example:
  fathomlogger profile log.sqlite --call N0CALL --grid FN31",
    ),
    (
        "path",
        "  fathomlogger path

Prints where FathomLogger keeps its logbook. Set FATHOMLOGGER_DB to use another
file.",
    ),
    (
        "listen",
        "  fathomlogger listen LOG [--seconds N] [--station ADDRESS]

Stores the contacts that other Fathom apps log, until you press Ctrl+C. It only
receives: it never tunes or transmits.

Options:
  --seconds N         Stop after N seconds
  --station ADDRESS   Fathom Station on this computer. Default 127.0.0.1:7311",
    ),
    (
        "review",
        "  fathomlogger review LOG [--dismiss ID]

Lists contacts that came in again with other details than the stored contact.

Options:
  --dismiss ID   Keep the stored contact and drop this one from the list",
    ),
    (
        "station",
        "  fathomlogger station

Prints connected if Fathom Station is running on this computer, or standalone.",
    ),
    (
        "telnet",
        "  fathomlogger telnet CALL [--practice]

Connects to the spots of FathomCW on this computer, at 127.0.0.1:7300, and
prints them. CALL is your callsign. It only receives.

Options:
  --practice     Stop at the first call clicked in FathomCW and check that it
                 could be logged. Nothing is saved",
    ),
    (
        "parks",
        "  fathomlogger parks import LOG FILE.csv
  fathomlogger parks search LOG TEXT

Imports the list of parks from the Parks on the Air site, or searches it by
reference, name or place.",
    ),
    (
        "summits",
        "  fathomlogger summits import LOG FILE.csv
  fathomlogger summits search LOG TEXT

Imports the list of summits from the Summits on the Air site, or searches it by
reference, name or region.",
    ),
    (
        "cabrillo",
        "  fathomlogger cabrillo FILE.adi --call CALL --contest CONTEST
                        --operator CATEGORY --band BAND --power POWER [OPTIONS]

Prints a Cabrillo log, the file that contest sponsors take.

Options:
  --call CALL            The callsign you used
  --contest CONTEST      The contest, such as CQ-WW-CW
  --operator CATEGORY    SINGLE-OP, MULTI-OP or CHECKLOG
  --band BAND            ALL, or one band such as 20M
  --power POWER          HIGH, LOW or QRP
  --score N              The score you claim
  --grid GRID            Your grid square
  --operators CALLS      Everyone who operated, separated by spaces

Example:
  fathomlogger cabrillo log.adi --call N0CALL --contest CQ-WW-CW \\
    --operator SINGLE-OP --band ALL --power LOW > n0call.log",
    ),
    (
        "from-cabrillo",
        "  fathomlogger from-cabrillo FILE [--digital MODE]

Prints the contacts of a Cabrillo log as ADIF.

Options:
  --digital MODE   Mode of contacts marked only as digital (DG), such as FT8",
    ),
    (
        "check-adif",
        "  fathomlogger check-adif FILE.adi

Prints how many contacts the file holds, or what is wrong with it.",
    ),
    (
        "validate",
        "  fathomlogger validate --call CALL --date YYYYMMDD --time HHMMSS [OPTIONS]

Checks one contact and prints ok, or what is wrong with it. Nothing is saved.
Date and time are in UTC.

Options:
  --band BAND    Such as 20M
  --mode MODE    Such as CW
  --freq MHZ     Such as 14.025. It has to be in the band",
    ),
    (
        "field",
        "  fathomlogger field key KEY
  fathomlogger field sync LOG KEY FOLDER
  fathomlogger field export|import|verify LOG KEY FILE
  fathomlogger field conflicts LOG KEY
  fathomlogger field resolve LOG KEY CONTACT VERSION
  fathomlogger field id
  fathomlogger field save LOG KEY ID CONTACT.adi

Shares the log of one outing between computers without a network. Every computer
needs the same KEY file. Files are encrypted with it.

  key            Create the key file. Give it only to your own operators
  sync           Exchange contacts through a shared folder or memory stick
  export         Save an encrypted copy of the shared contacts
  import         Add the contacts of such a copy
  verify         Check that this log holds the same as the copy
  conflicts      List contacts that two computers changed differently
  resolve        Keep one VERSION of a contact, as conflicts lists them
  id, save       For scripts: get a number for a contact, then store it",
    ),
];

fn page(command: &str) -> Option<&'static str> {
    COMMANDS
        .iter()
        .find(|(name, _)| *name == command)
        .map(|(_, page)| *page)
}

pub fn version() -> String {
    format!("fathomlogger {VERSION}")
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
            format!("fathomlogger: the arguments of {command} do not fit\nUsage:\n{usage}\nSee fathomlogger {command} --help")
        }
        None => format!("fathomlogger: there is no command {command:?}. See fathomlogger --help"),
    }
}

/// An error of a command, with the way to its help where that says more.
pub fn explain(command: &str, error: String) -> String {
    if error == USAGE {
        misused(command)
    } else if error.starts_with("unknown option")
        || error.starts_with("missing ")
        || error.ends_with("does not apply here")
    {
        format!("fathomlogger: {error}. See fathomlogger {command} --help")
    } else {
        format!("fathomlogger: {error}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_page_and_a_line_in_the_overview() {
        for (name, page) in COMMANDS {
            assert!(OVERVIEW.contains(&format!("\n  {name} ")), "{name}");
            assert!(page.contains(&format!("  fathomlogger {name}")), "{name}");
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
        let own = misused("search");
        assert!(own.contains("  fathomlogger search "));
        assert_eq!(own.matches("\n  fathomlogger ").count(), 1);
        assert_eq!(explain("search", USAGE.into()), own);
    }
}
