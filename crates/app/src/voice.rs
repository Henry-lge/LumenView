//! Reads alarms aloud with the voice of the computer, by `spd-say` of Speech Dispatcher.
//!
//! The window cannot do it itself: WebKitGTK knows the interface for it, but
//! brings no voices.

use std::io;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::process::{Child, Command};
use tokio::time::timeout;

/// Nobody listens to more than this one after the other.
const MOST_WAITING: usize = 4;
const LONGEST: usize = 300;
/// Two open windows find the same alarm at about the same time.
const SAME: Duration = Duration::from_secs(10);
/// Speaking takes a while, but never this long.
const LIMIT: Duration = Duration::from_secs(40);

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    De,
    En,
}

/// Which voice, as far as the computer has it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speaker {
    #[default]
    System,
    Female,
    Male,
}

/// How something is read. `rate` and `volume` go from 0 to 100.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Manner {
    pub speaker: Speaker,
    /// 50 is how fast the voice speaks by itself.
    pub rate: u8,
    pub volume: u8,
    /// Also if the same was just said: the user tries how it sounds.
    pub again: bool,
}

impl Default for Manner {
    fn default() -> Self {
        Self { speaker: Speaker::System, rate: 50, volume: 70, again: false }
    }
}

/// Speech Dispatcher counts from -100 to 100.
fn scale(share: u8) -> String {
    (i32::from(share.min(100)) * 2 - 100).to_string()
}

/// Cheap to clone.
#[derive(Clone)]
pub struct Voice {
    program: PathBuf,
    /// What is or was just said. The newest at the end.
    recent: Arc<Mutex<Vec<(Instant, String)>>>,
    turn: Arc<tokio::sync::Semaphore>,
    waiting: Arc<tokio::sync::Semaphore>,
}

impl Voice {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            recent: Arc::default(),
            turn: Arc::new(tokio::sync::Semaphore::new(1)),
            waiting: Arc::new(tokio::sync::Semaphore::new(MOST_WAITING)),
        }
    }

    /// Whether the text is taken care of. `false`: there is no voice here, so
    /// the page may try its own. Answers when it was read.
    pub async fn say(&self, text: &str, language: Language, manner: Manner) -> bool {
        let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(LONGEST).collect();
        if text.trim().is_empty() || !(self.is_new(&text) || manner.again) {
            return true;
        }
        // The alarm still shows in the window.
        let Ok(_place) = self.waiting.try_acquire() else { return true };
        let Ok(_turn) = self.turn.acquire().await else { return true };
        let Ok(mut child) = self.start(&text, language, manner) else { return false };
        matches!(timeout(LIMIT, child.wait()).await, Ok(Ok(status)) if status.success())
    }

    fn is_new(&self, text: &str) -> bool {
        let mut recent = self.recent.lock().unwrap_or_else(PoisonError::into_inner);
        recent.retain(|(at, _)| at.elapsed() < SAME);
        let new = recent.iter().all(|(_, t)| t != text);
        if new {
            recent.push((Instant::now(), text.to_owned()));
        }
        new
    }

    fn start(&self, text: &str, language: Language, manner: Manner) -> io::Result<Child> {
        let language = match language {
            Language::De => "de",
            Language::En => "en",
        };
        let speaker: &[&str] = match manner.speaker {
            Speaker::System => &[],
            Speaker::Female => &["--voice-type", "female1"],
            Speaker::Male => &["--voice-type", "male1"],
        };
        Command::new(&self.program)
            .args(speaker)
            // One argument each: a value can begin with a minus.
            .args([format!("--rate={}", scale(manner.rate)), format!("--volume={}", scale(manner.volume))])
            // The text is one argument and no option, whatever it begins with.
            .args(["--wait", "--application-name", "LumenView", "--language", language, "--", text])
            // It may start a service that goes on running. That must not know how to sign in.
            .env_remove("MT5_SERVER")
            .env_remove("MT5_LOGIN")
            .env_remove("MT5_PASSWORD")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;

    use super::*;

    /// Writes down what it should say.
    fn stand_in(end: &str) -> (tempfile::TempDir, Voice) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("say");
        let out = dir.path().join("said");
        let script = format!("#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done >> '{}'\n{end}\n", out.display());
        // Another process writes it. A file that is open for writing cannot be run, and
        // a program that another test starts meanwhile would keep ours open.
        let done = std::process::Command::new("sh")
            .args(["-c", "printf %s \"$2\" > \"$1\" && chmod 755 \"$1\"", "sh"])
            .args([path.as_os_str(), script.as_ref()])
            .status();
        assert!(done.unwrap().success());
        (dir, Voice::new(path))
    }

    fn said(dir: &tempfile::TempDir) -> Vec<String> {
        let all = fs::read_to_string(dir.path().join("said")).unwrap_or_default();
        all.lines().map(str::to_owned).collect()
    }

    #[tokio::test]
    async fn text_is_never_an_option_or_a_command() {
        let (dir, voice) = stand_in("");
        assert!(voice.say("--stop $(touch x)\n`id`", Language::De, Manner::default()).await);
        assert_eq!(said(&dir)[5..], ["--language", "de", "--", "--stop $(touch x) `id`"]);
    }

    #[tokio::test]
    async fn speaks_the_way_the_user_wants() {
        let (dir, voice) = stand_in("");
        let manner = Manner { speaker: Speaker::Female, rate: 25, volume: 200, again: true };
        assert!(voice.say("a", Language::De, manner).await);
        assert!(voice.say("a", Language::De, manner).await);
        assert_eq!(said(&dir).len(), 2 * 11);
        assert_eq!(said(&dir)[..4], ["--voice-type", "female1", "--rate=-50", "--volume=100"]);
    }

    #[tokio::test]
    async fn the_same_is_said_once_and_long_texts_are_cut() {
        let (dir, voice) = stand_in("");
        assert!(
            voice.say("a", Language::En, Manner::default()).await
                && voice.say("a", Language::En, Manner::default()).await
                && voice.say(" ", Language::En, Manner::default()).await
        );
        assert_eq!(said(&dir).len(), 9);
        voice.say(&"ä".repeat(1000), Language::En, Manner::default()).await;
        assert_eq!(said(&dir).last().unwrap().chars().count(), LONGEST);
    }

    #[tokio::test]
    async fn one_after_the_other_and_not_too_many() {
        let (dir, voice) = stand_in("sleep 0.05; echo end >> \"$(dirname \"$0\")/said\"");
        let all: Vec<_> = (0..20)
            .map(|i| {
                let voice = voice.clone();
                tokio::spawn(async move { voice.say(&format!("text {i}"), Language::De, Manner::default()).await })
            })
            .collect();
        for one in all {
            assert!(one.await.unwrap());
        }
        let said: Vec<_> = said(&dir).into_iter().filter(|l| l.starts_with("text") || l == "end").collect();
        assert_eq!(said.len(), 2 * MOST_WAITING);
        assert!(said.chunks(2).all(|c| c[0].starts_with("text") && c[1] == "end"), "{said:?}");
    }

    #[tokio::test]
    async fn without_a_voice_it_says_so() {
        assert!(!Voice::new("/nowhere/spd-say").say("a", Language::De, Manner::default()).await);
        let (_dir, voice) = stand_in("exit 1");
        assert!(!voice.say("a", Language::De, Manner::default()).await);
    }
}
