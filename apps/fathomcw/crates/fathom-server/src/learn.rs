//! `fathom practice`: make a lesson, score a copy of it and keep the course
//! level. Files in, files out. No radio, network or sound device is used.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use clap::{Args, Subcommand, ValueEnum};
use fathom_core::{
    course_characters, next_level, practice_audio, practice_text, read_wav, score_copy,
    score_practice, CharacterScore, Material, Score, SendSpeed, COURSE, FIRST_LEVEL,
};
use serde::{Deserialize, Serialize};

const AUDIO_RATE: u32 = 8_000;

#[derive(Subcommand)]
pub enum PracticeCommand {
    /// Write a lesson as Morse audio, with its answer beside it.
    Lesson(LessonArgs),
    /// Compare what you wrote, or a recording of what you sent, with the answer.
    Score {
        /// The lesson's answer file.
        answer: PathBuf,
        /// Your copy as text, or a WAV recording of your own sending.
        copy: PathBuf,
        /// Add the result to this progress file, which is made if needed.
        #[arg(long)]
        progress: Option<PathBuf>,
    },
}

#[derive(Args)]
pub struct LessonArgs {
    /// Audio file to write. The answer goes to the same name ending in .txt.
    out: PathBuf,
    #[arg(long, value_enum, default_value = "groups")]
    kind: Kind,
    /// Send your own text from this file instead.
    #[arg(long, conflicts_with_all = ["kind", "count", "progress", "characters"])]
    text: Option<PathBuf>,
    /// How many groups, words, calls or exchanges, or words in a message.
    #[arg(long, default_value_t = 20)]
    count: usize,
    /// Use the characters reached in this progress file.
    #[arg(long, conflicts_with = "characters")]
    progress: Option<PathBuf>,
    /// Use this many characters of the course.
    #[arg(long)]
    characters: Option<usize>,
    /// Speed of each character.
    #[arg(long, default_value_t = 20.0)]
    wpm: f32,
    /// Overall speed. Lower than --wpm adds time between characters.
    #[arg(long)]
    effective: Option<f32>,
    #[arg(long, default_value_t = 600.0)]
    pitch_hz: f32,
    /// Repeat a lesson by giving the seed it was made with.
    #[arg(long)]
    seed: Option<u64>,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Kind {
    Groups,
    Words,
    Calls,
    Exchanges,
    Message,
}

/// What the learner has done so far.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Progress {
    version: u32,
    /// Course characters in use.
    characters: usize,
    lessons: u32,
    /// (sent, copied) for each character over all lessons.
    totals: BTreeMap<String, (u32, u32)>,
    /// Answer of the last lesson counted, so one is not counted twice.
    last_answer: String,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            version: 1,
            characters: FIRST_LEVEL,
            lessons: 0,
            totals: BTreeMap::new(),
            last_answer: String::new(),
        }
    }
}

impl Progress {
    /// `None` when there is no file yet.
    fn load(path: &Path) -> Result<Option<Self>, String> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(at(path, err)),
        };
        let progress: Self = serde_json::from_str(&text).map_err(|err| at(path, err))?;
        if progress.version != 1 {
            return Err(at(path, "made by a newer version"));
        }
        if !(FIRST_LEVEL..=COURSE.len()).contains(&progress.characters) {
            return Err(at(path, "the character count is out of range"));
        }
        Ok(Some(progress))
    }

    /// Replace the file in one step, so a failure keeps the old one.
    fn save(&self, path: &Path) -> Result<(), String> {
        let mut partial = path.as_os_str().to_owned();
        partial.push(".partial");
        let partial = PathBuf::from(partial);
        let text = serde_json::to_string_pretty(self).map_err(|err| at(path, err))? + "\n";
        fs::write(&partial, text).map_err(|err| at(&partial, err))?;
        fs::rename(&partial, path).map_err(|err| {
            let _ = fs::remove_file(&partial);
            at(path, err)
        })
    }

    fn add(&mut self, answer: &str, score: &Score) {
        for (name, CharacterScore { sent, copied }) in &score.characters {
            let total = self.totals.entry(name.clone()).or_default();
            total.0 = total.0.saturating_add(*sent);
            total.1 = total.1.saturating_add(*copied);
        }
        self.lessons = self.lessons.saturating_add(1);
        self.characters = next_level(self.characters, score);
        answer.clone_into(&mut self.last_answer);
    }
}

fn at(path: &Path, err: impl std::fmt::Display) -> String {
    format!("{}: {err}", path.display())
}

fn is_wav(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
}

/// Run a practice command and return what to print.
pub fn run(command: PracticeCommand) -> Result<String, String> {
    match command {
        PracticeCommand::Lesson(args) => lesson(&args),
        PracticeCommand::Score {
            answer,
            copy,
            progress,
        } => score(&answer, &copy, progress.as_deref()),
    }
}

fn lesson(args: &LessonArgs) -> Result<String, String> {
    if !is_wav(&args.out) {
        return Err(at(&args.out, "the lesson's name must end in .wav"));
    }
    let speed = SendSpeed::farnsworth(args.wpm, args.effective.unwrap_or(args.wpm));
    let seed = args.seed.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |t| t.as_secs())
    });
    let (text, about) = if let Some(path) = &args.text {
        let text = fs::read_to_string(path).map_err(|err| at(path, err))?;
        (text.trim().to_owned(), "your text".to_owned())
    } else {
        let level = match (&args.progress, args.characters) {
            (Some(path), _) => Progress::load(path)?.unwrap_or_default().characters,
            (None, Some(n)) if (FIRST_LEVEL..=COURSE.len()).contains(&n) => n,
            (None, Some(_)) => {
                return Err(format!(
                    "--characters must be {FIRST_LEVEL} to {}",
                    COURSE.len()
                ))
            }
            (None, None) => COURSE.len(),
        };
        let characters = course_characters(level);
        let (material, about) = match args.kind {
            Kind::Groups => (Material::Groups, format!("groups of {characters}")),
            Kind::Words => (Material::Words, format!("words from {characters}")),
            Kind::Calls => (Material::Calls, "made-up callsigns".to_owned()),
            Kind::Exchanges => (Material::Exchanges, "contest exchanges".to_owned()),
            Kind::Message => (Material::Message, "a numbered message".to_owned()),
        };
        let text =
            practice_text(material, characters, args.count, seed).map_err(|err| err.to_string())?;
        (text, format!("{about} | seed {seed}"))
    };
    let audio =
        practice_audio(&text, speed, args.pitch_hz, AUDIO_RATE).map_err(|err| err.to_string())?;
    let answer = args.out.with_extension("txt");
    // The answer first: audio without one cannot be scored. Neither ever
    // replaces a file.
    write_new(&answer, (text + "\n").as_bytes())?;
    if let Err(err) = write_new(&args.out, &fathom_core::encode_wav(AUDIO_RATE, &audio)) {
        let _ = fs::remove_file(&answer);
        return Err(err);
    }
    Ok(format!(
        "{about}\n{:.0} s at {} WPM, {} WPM overall | {} | answer in {}",
        audio.len() as f32 / AUDIO_RATE as f32,
        speed.char_wpm,
        speed.effective_wpm,
        args.out.display(),
        answer.display()
    ))
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::File::create_new(path)
        .and_then(|mut file| file.write_all(bytes))
        .map_err(|err| at(path, err))
}

fn score(answer: &Path, copy: &Path, progress: Option<&Path>) -> Result<String, String> {
    let sent = fs::read_to_string(answer).map_err(|err| at(answer, err))?;
    let mut lines = Vec::new();
    let written = if is_wav(copy) {
        let recording = read_wav(copy).map_err(|err| at(copy, err))?;
        let heard = score_practice(&recording.samples, recording.sample_rate, &sent);
        lines.push(format!("heard at {:.0} WPM: {}", heard.wpm, heard.text));
        heard.text
    } else {
        fs::read_to_string(copy).map_err(|err| at(copy, err))?
    };
    let result = score_copy(&sent, &written).map_err(|err| err.to_string())?;
    lines.push(format!(
        "score {:.0}% | {} of {} right, {} missed, {} extra",
        // Rounded down, so 90% on screen is never short of the target.
        (result.accuracy() * 100.0).floor(),
        result.copied,
        result.sent,
        result.missed,
        result.extra
    ));
    let mut weak: Vec<_> = result
        .characters
        .iter()
        .filter(|(_, c)| c.copied < c.sent)
        .collect();
    weak.sort_by(|(_, a), (_, b)| {
        (u64::from(a.copied) * u64::from(b.sent)).cmp(&(u64::from(b.copied) * u64::from(a.sent)))
    });
    if !weak.is_empty() {
        let list: Vec<String> = weak
            .iter()
            .take(8)
            .map(|(name, c)| format!("{name} {}/{}", c.copied, c.sent))
            .collect();
        lines.push(format!("weakest: {}", list.join(", ")));
    }
    if !result.confused.is_empty() {
        let list: Vec<String> = result
            .confused
            .iter()
            .take(8)
            .map(|((sent, wrote), n)| format!("{sent} as {wrote} x{n}"))
            .collect();
        lines.push(format!("confused: {}", list.join(", ")));
    }
    if let Some(path) = progress {
        let mut progress = Progress::load(path)?.unwrap_or_default();
        if progress.last_answer == sent.trim() {
            lines.push("this lesson was already counted".to_owned());
        } else {
            let before = progress.characters;
            progress.add(sent.trim(), &result);
            progress.save(path)?;
            lines.push(if progress.characters > before {
                format!(
                    "new character: {}",
                    &course_characters(progress.characters)[before..]
                )
            } else {
                format!("staying at {}", course_characters(before))
            });
        }
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("fathom-learn-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }

        fn run(&self, words: &str) -> Result<String, String> {
            #[derive(clap::Parser)]
            struct Cli {
                #[command(subcommand)]
                command: PracticeCommand,
            }
            let args = words.split_whitespace().map(|w| match w.strip_prefix('@') {
                Some(name) => self.path(name).to_str().unwrap().to_owned(),
                None => w.to_owned(),
            });
            let cli = <Cli as clap::Parser>::try_parse_from(
                std::iter::once("practice".to_owned()).chain(args),
            )
            .map_err(|err| err.to_string())?;
            run(cli.command)
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_course_advances_one_lesson_at_a_time() {
        let dir = Dir::new("course");
        let made = dir
            .run("lesson @a.wav --progress @p.json --seed 4 --effective 10")
            .unwrap();
        assert!(made.starts_with("groups of KR | seed 4\n"), "{made}");
        let answer = fs::read_to_string(dir.path("a.txt")).unwrap();
        assert_eq!(answer.trim().replace(['K', 'R', ' '], ""), "");
        // The copy is the answer without spaces, in lower case.
        fs::write(dir.path("mine.txt"), answer.replace(' ', "").to_lowercase()).unwrap();
        let first = dir
            .run("score @a.txt @mine.txt --progress @p.json")
            .unwrap();
        assert_eq!(
            first,
            "score 100% | 100 of 100 right, 0 missed, 0 extra\nnew character: S"
        );
        let again = dir
            .run("score @a.txt @mine.txt --progress @p.json")
            .unwrap();
        assert!(
            again.ends_with("this lesson was already counted"),
            "{again}"
        );
        let progress = Progress::load(&dir.path("p.json")).unwrap().unwrap();
        assert_eq!((progress.characters, progress.lessons), (3, 1));
        assert_eq!(progress.totals.values().map(|t| t.0).sum::<u32>(), 100);

        dir.run("lesson @b.wav --progress @p.json --seed 5")
            .unwrap();
        let answer = fs::read_to_string(dir.path("b.txt")).unwrap();
        fs::write(dir.path("mine.txt"), answer.replace('S', "K")).unwrap();
        let poor = dir
            .run("score @b.txt @mine.txt --progress @p.json")
            .unwrap();
        assert!(poor.contains("weakest: S 0/"), "{poor}");
        assert!(poor.contains("confused: S as K x"), "{poor}");
        assert!(poor.ends_with("staying at KRS"), "{poor}");
        assert!(!dir.path("p.json.partial").exists());
    }

    #[test]
    fn a_recording_of_sending_is_scored() {
        let dir = Dir::new("sending");
        fs::write(dir.path("text.txt"), "PARIS STATION RADIO 73 <SK>\n").unwrap();
        dir.run("lesson @l.wav --text @text.txt --wpm 18 --pitch-hz 700")
            .unwrap();
        let out = dir.run("score @l.txt @l.wav").unwrap();
        assert!(out.contains("score 100%"), "{out}");
    }

    #[test]
    fn nothing_is_replaced_and_bad_input_is_refused() {
        let dir = Dir::new("refuse");
        fs::write(dir.path("a.txt"), "mine").unwrap();
        fs::write(dir.path("c.wav"), "mine").unwrap();
        for words in [
            "lesson @a.wav",
            "lesson @c.wav",
            "lesson @x.mp3",
            "lesson @x.wav --characters 1",
            "lesson @x.wav --kind words --characters 2",
            "lesson @x.wav --wpm 90",
            "lesson @x.wav --wpm 20 --effective 25",
            "lesson @x.wav --pitch-hz 5000",
            "lesson @x.wav --count 0",
            "lesson @x.wav --text @none.txt",
            "lesson @x.wav --text @a.txt --characters 5",
            "score @none.txt @a.txt",
            "score @a.txt @c.wav",
        ] {
            assert!(dir.run(words).is_err(), "{words}");
        }
        let mut names: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names, ["a.txt", "c.wav"]);
        assert_eq!(fs::read_to_string(dir.path("c.wav")).unwrap(), "mine");
        for bad in [
            "{}",
            "not json",
            r#"{"version":2,"characters":3,"lessons":0,"totals":{},"last_answer":""}"#,
            r#"{"version":1,"characters":99,"lessons":0,"totals":{},"last_answer":""}"#,
        ] {
            fs::write(dir.path("p.json"), bad).unwrap();
            assert!(dir.run("score @a.txt @a.txt --progress @p.json").is_err());
            assert_eq!(fs::read_to_string(dir.path("p.json")).unwrap(), bad);
        }
    }
}
