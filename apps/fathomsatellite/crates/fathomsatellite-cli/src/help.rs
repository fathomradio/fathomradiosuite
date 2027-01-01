//! What `--help` prints: an overview, and a page for each command.

/// The arguments of a command do not fit. `run` turns it into its usage lines.
pub const USAGE: &str = "the arguments do not fit";

const VERSION: &str = env!("CARGO_PKG_VERSION");

const OVERVIEW: &str = "\
Predicts satellite passes, Doppler and antenna pointing for amateur radio.

Usage: fathomsatellite COMMAND [ARGUMENTS] [OPTIONS]

App:
  app       Offer the app page to your browser, with downloads and tracking

Passes:
  next      List the coming passes of every satellite in time order
  passes    List the passes of each satellite with AOS, maximum and LOS
  watch     Keep running and announce each pass before it starts

Planning:
  doppler   Work out uplink and downlink frequencies through a pass
  route     Plan how a rotator follows a pass
  track     List the points on the ground below a satellite
  preview   Check one pass and one Doppler shift from numbers you give

Data:
  fetch     Download orbital data and transmitter lists once

Options:
  -h, --help       Show this help, or the help of the command before it
  -V, --version    Show the version

Examples:
  fathomsatellite app
  fathomsatellite fetch
  fathomsatellite next amateur.tle 41.5 -73 0 1222038000 12 --min-peak 20
  fathomsatellite help doppler

Nothing here transmits. The radio and the antenna move only for a pass that you
start tracking in the app and allow at the station.";

/// Each command, with its page: usage lines, a blank line, what it does.
const COMMANDS: &[(&str, &str)] = &[
    (
        "app",
        "  fathomsatellite app [--port N] [--data DIR] [--watch FILE] [--station ADDRESS]
                      [--recordings DIR] [--stream ADDRESS] [--page DIR]

Offers the app to browsers on this computer. Open http://127.0.0.1:43121.
It downloads only when you ask on the page or turn on daily refresh there.
While fathom-stationd runs, the page can track a pass with the receiver and
rotator that you allow at the station, and record what is received.

Options:
  --port N           Port of the page. Default 43121
  --data DIR         Folder for downloads and settings
  --watch FILE       Also use this orbital data, and reload it when it changes.
                     Can be repeated
  --station ADDRESS  Default 127.0.0.1:7311
  --recordings DIR   Folder for recorded passes
  --stream ADDRESS   Receive stream to record from. Default 127.0.0.1:7312
  --page DIR         Folder with the built page",
    ),
    (
        "next",
        "  fathomsatellite next FILE LAT LON HEIGHT START HOURS [MASK] [OPTIONS]

Lists the passes of every satellite in time order, one line each, with the time
left before each starts.

  FILE               TLE text, OMM JSON or OMM CSV
  LAT LON HEIGHT     Your location in degrees and meters above sea level
  START HOURS        When to begin, in Unix seconds UTC, and hours to search
  MASK               Lowest elevation in degrees that counts. Default 0

Options:
  --only NUMBERS     Only these satellites, by catalog number: 25544,43017
  --min-peak DEG     Leave out passes that peak lower
  --limit N          Show at most N passes
  --utc-offset +HH:MM
                     Show times at this offset instead of UTC

Example:
  fathomsatellite next amateur.tle 41.5 -73 0 1222038000 12 --min-peak 20",
    ),
    (
        "passes",
        "  fathomsatellite passes FILE LAT LON HEIGHT START HOURS [MASK] [OPTIONS]

Lists the passes of each satellite with AOS (rise), maximum and LOS (set), and
the azimuths to point at.

  FILE               TLE text, OMM JSON or OMM CSV
  LAT LON HEIGHT     Your location in degrees and meters above sea level
  START HOURS        When to begin, in Unix seconds UTC, and hours to search
  MASK               Lowest elevation in degrees that counts. Default 0

Options:
  --clock-uncertainty SECONDS
                     How far off your clock can be
  --publish [ADDRESS]
                     Send each pass to fathom-stationd as a predicted point on
                     the map. Default 127.0.0.1:7311",
    ),
    (
        "watch",
        "  fathomsatellite watch FILE LAT LON HEIGHT [MASK] [OPTIONS]

Keeps running, and prints a line before each pass starts and another when it has
ended. It reads FILE again when the file changes. Stop it with Ctrl+C.

  FILE               TLE text, OMM JSON or OMM CSV
  LAT LON HEIGHT     Your location in degrees and meters above sea level
  MASK               Lowest elevation in degrees that counts. Default 0

Options:
  --lead MINUTES     How long before a pass to announce it. Default 5
  --only NUMBERS     Only these satellites, by catalog number: 25544,43017
  --min-peak DEG     Leave out passes that peak lower
  --utc-offset +HH:MM
                     Show times at this offset instead of UTC
  --run PROGRAM      Also start PROGRAM for each line, with the line as its one
                     argument, such as notify-send
  --test START HOURS
                     Print the announcements for that time at once and stop
  --publish [ADDRESS]
                     Tell fathom-stationd every 15 seconds which satellites are
                     up, for the map and the logger. Default 127.0.0.1:7311",
    ),
    (
        "doppler",
        "  fathomsatellite doppler FILE LAT LON HEIGHT START HOURS UPLINK DOWNLINK LISTEN
                          [STEP] [OPTIONS]

Works out the uplink and downlink frequencies through the first pass.

  FILE               TLE text, OMM JSON or OMM CSV
  LAT LON HEIGHT     Your location in degrees and meters above sea level
  START HOURS        When to begin, in Unix seconds UTC, and hours to search
  UPLINK             Transponder uplink in Hz: 145900000-146000000
  DOWNLINK           Transponder downlink in Hz, starting at what the low end of
                     the uplink comes down on. Write it high to low for an
                     inverting transponder: 435900000-435800000
  LISTEN             Downlink frequency to listen on, in Hz at the satellite
  STEP               Seconds between lines

Options:
  --strategy satellite|downlink|uplink
                     What stays fixed: the frequency at the satellite, or your
                     downlink or uplink dial. Default satellite
  --down-offset HZ   How far your receive dial reads above the true frequency
  --up-offset HZ     How far your transmit dial reads above the true frequency",
    ),
    (
        "route",
        "  fathomsatellite route FILE LAT LON HEIGHT START HOURS MIN_AZ MAX_AZ
                        MIN_EL MAX_EL [OPTIONS]

Plans rotator positions for the first pass. Nothing is sent to a rotator.

  FILE               TLE text, OMM JSON or OMM CSV
  LAT LON HEIGHT     Your location in degrees and meters above sea level
  START HOURS        When to begin, in Unix seconds UTC, and hours to search
  MIN_AZ MAX_AZ      Azimuth range of the rotator in degrees: -180 180 for a
                     stop in the south, 0 360 in the north, 0 450 with overlap
  MIN_EL MAX_EL      Elevation range. Above 90 allows pointing past the zenith

Options:
  --step SECONDS     Time between lines. Default 60
  --az-rate DEG      How fast the rotator turns, in degrees per second
  --el-rate DEG      How fast it tilts, in degrees per second",
    ),
    (
        "track",
        "  fathomsatellite track FILE START MINUTES STEP [MASK]

Lists the points on the ground below each satellite, its altitude, and how far
around that point it can be seen.

  FILE               TLE text, OMM JSON or OMM CSV
  START              When to begin, in Unix seconds UTC
  MINUTES STEP       Minutes to cover, and seconds between points
  MASK               Lowest elevation in degrees that counts. Default 0",
    ),
    (
        "preview",
        "  fathomsatellite preview AOS LOS NOW DOWNLINK RANGE_RATE

Says whether a satellite is up and what its downlink is received on, from
numbers you give. Works without orbital data.

  AOS LOS NOW        Rise, set and the present, in Unix seconds UTC
  DOWNLINK           Transmitted frequency in Hz
  RANGE_RATE         Meters per second. Negative while the satellite approaches

Example:
  fathomsatellite preview 1700000000 1700000600 1700000300 145800000 -5000",
    ),
    (
        "fetch",
        "  fathomsatellite fetch [NAME ...] [--data DIR]

Downloads orbital data and transmitter lists once, and prints where each file is
kept. No site is asked again within 2 hours.

  NAME               celestrak, amsat, satnogs-elements or satnogs-transmitters.
                     Without a name, every list that is turned on in the app

Options:
  --data DIR         Folder for the files",
    ),
];

fn page(command: &str) -> Option<&'static str> {
    COMMANDS
        .iter()
        .find(|(name, _)| *name == command)
        .map(|(_, page)| *page)
}

pub fn version() -> String {
    format!("fathomsatellite {VERSION}")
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
            format!("fathomsatellite: the arguments of {command} do not fit\nUsage:\n{usage}\nSee fathomsatellite {command} --help")
        }
        None => {
            format!("fathomsatellite: there is no command {command:?}. See fathomsatellite --help")
        }
    }
}

/// An error of a command, with the way to its help where that says more.
pub fn explain(command: &str, error: String) -> String {
    if error == USAGE {
        misused(command)
    } else if error.starts_with("unknown option") || error.ends_with("does not apply here") {
        format!("fathomsatellite: {error}. See fathomsatellite {command} --help")
    } else {
        format!("fathomsatellite: {error}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_has_a_page_and_a_line_in_the_overview() {
        for (name, page) in COMMANDS {
            assert!(OVERVIEW.contains(&format!("\n  {name} ")), "{name}");
            assert!(
                page.contains(&format!("  fathomsatellite {name}")),
                "{name}"
            );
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
        let own = misused("next");
        assert!(own.contains("  fathomsatellite next "));
        assert_eq!(own.matches("\n  fathomsatellite ").count(), 1);
        assert_eq!(explain("next", USAGE.into()), own);
    }
}
