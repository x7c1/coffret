//! Tests that a secret typed at a real terminal is not shown on it.
//!
//! What hides the typing is the terminal, told to stop echoing, so a prompt
//! handed its input from memory shows nothing whether or not it ever tells the
//! terminal so. These tests give each prompt a pseudo-terminal instead, type at
//! the far end of it, and read everything it displayed.
//!
//! A prompt reads the controlling terminal of its process, so each one runs in
//! a process of its own: this test binary again, running only
//! [`asking_process`] in a session whose controlling terminal is the
//! pseudo-terminal.

use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rustix::fs::OFlags;
use rustix::process::{ioctl_tiocsctty, setsid};
use rustix::pty::{grantpt, openpt, ptsname, unlockpt, OpenptFlags};
use rustix::termios::{tcgetattr, LocalModes};

use crate::{passphrase, recovery_code};

/// What is typed. Its spelling appears in no prompt.
const SECRET: &str = "sentinel-7c2e94b1-typed-at-a-terminal";

/// What the asking process writes to its terminal once it has its answer, so
/// that everything displayed before it has been read when it is.
const ANSWERED: &str = "[answered]";

/// Names the question for the asking process, and is how it knows it is one.
const QUESTION: &str = "COFFRET_TEST_QUESTION";
/// Names the pseudo-terminal the asking process takes as its own.
const TERMINAL: &str = "COFFRET_TEST_TERMINAL";

/// Far longer than any step takes, so that only a step that never happens
/// reaches it.
const PATIENCE: Duration = Duration::from_secs(20);

// DK-10: the prompt for a Passphrase does not echo.
#[test]
fn entering_a_passphrase_does_not_show_it() {
    assert_hidden("entering", &["Enter the Passphrase: "]);
}

// DK-10: nor does either of the two readings that choose one.
#[test]
fn choosing_a_passphrase_shows_neither_reading() {
    assert_hidden("choosing", &["Choose a Passphrase: ", "Enter it again: "]);
}

// DK-10, SA-9: nor does the one for a Library that already uses the account.
#[test]
fn entering_the_passphrase_of_a_referencing_library_does_not_show_it() {
    assert_hidden(
        "referencing",
        &[
            "The Passphrase given does not open a Library that already uses this account. \
 Enter the Passphrase of the Library \"books\": ",
        ],
    );
}

// DK-10: nor does the prompt for a Recovery Code.
#[test]
fn entering_a_recovery_code_does_not_show_it() {
    assert_hidden("recovery-code", &["Enter the Recovery Code: "]);
}

// What makes the tests above mean anything: a reading that leaves the terminal
// echoing is one this terminal displays.
#[test]
fn a_reading_that_leaves_the_terminal_echoing_shows_what_is_typed() {
    let mut terminal = Terminal::asking("echoing");
    terminal.wait_until_shown("Echoing: ");
    terminal.type_line(SECRET);
    let shown = terminal.finish();
    assert!(shown.contains(SECRET), "{shown:?}");
}

/// Answers each of `prompts` with the secret, and asserts that the terminal
/// displayed the prompts and nothing of the answers.
fn assert_hidden(question: &str, prompts: &[&str]) {
    let mut terminal = Terminal::asking(question);
    for prompt in prompts {
        terminal.wait_until_shown(prompt);
        // The prompt is displayed before the echo is turned off, and what is
        // typed between the two would be shown.
        terminal.wait_until_silent();
        terminal.type_line(SECRET);
    }
    // Exactly the prompts, so that not even the length of an answer shows. The
    // line breaks that end each answer are the prompt's to write or not.
    let shown = terminal.finish().replace(['\r', '\n'], "");
    assert_eq!(shown, prompts.concat() + ANSWERED);
}

/// The asking process. Run as an ordinary test it asks nothing.
///
/// It also asserts what only it can see: that the prompt read what was typed,
/// and that it left the terminal echoing again.
#[test]
fn asking_process() {
    let Ok(question) = std::env::var(QUESTION) else {
        return;
    };
    let path = std::env::var_os(TERMINAL).expect("the terminal is named beside the question");
    setsid().expect("a process just started leads no process group");
    let mut terminal = open_terminal(&PathBuf::from(path));
    ioctl_tiocsctty(&terminal).expect("a new session takes the terminal as its own");

    let answer = match question.as_str() {
        "entering" => passphrase::entering(false)()
            .expect("the Passphrase is read")
            .as_bytes()
            .to_vec(),
        "choosing" => passphrase::choosing(false)()
            .expect("the Passphrase is read twice alike")
            .as_bytes()
            .to_vec(),
        "referencing" => passphrase::ask_referencing(&coffret_device::LibraryRef::named("books"))
            .expect("the Passphrase is read")
            .as_bytes()
            .to_vec(),
        "recovery-code" => recovery_code::entering(false)()
            .expect("the Recovery Code is read")
            .as_bytes()
            .to_vec(),
        "echoing" => {
            write!(terminal, "Echoing: ").expect("the terminal is writable");
            let mut line = String::new();
            BufReader::new(&terminal)
                .read_line(&mut line)
                .expect("the terminal is readable");
            line.trim_end().as_bytes().to_vec()
        }
        other => panic!("no question is called {other}"),
    };

    assert_eq!(answer, SECRET.as_bytes());
    assert!(echoes(&terminal), "the terminal was left without its echo");
    write!(terminal, "{ANSWERED}").expect("the terminal is writable");
}

/// A pseudo-terminal, seen from the side a person sits at, with a process
/// asking a question on the other.
struct Terminal {
    /// Where typing goes in.
    keyboard: File,
    /// The asking process's side, held open to see whether it echoes.
    line: File,
    shown: Arc<Mutex<Vec<u8>>>,
    asking: Child,
}

impl Terminal {
    fn asking(question: &str) -> Self {
        let keyboard =
            openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).expect("a pseudo-terminal opens");
        grantpt(&keyboard).expect("the pseudo-terminal is granted");
        unlockpt(&keyboard).expect("the pseudo-terminal unlocks");
        let path = ptsname(&keyboard, Vec::new()).expect("the pseudo-terminal has a name");
        let path = PathBuf::from(std::ffi::OsString::from_vec(path.into_bytes()));
        let keyboard = File::from(keyboard);
        let line = open_terminal(&path);
        assert!(echoes(&line), "a new terminal echoes");

        let shown = Arc::new(Mutex::new(Vec::new()));
        let mut screen = keyboard.try_clone().expect("the terminal is shared");
        let display = Arc::clone(&shown);
        // Ends with the terminal, when reading it fails or finds its end.
        thread::spawn(move || {
            let mut bytes = [0; 1024];
            while let Ok(read @ 1..) = screen.read(&mut bytes) {
                display
                    .lock()
                    .expect("no holder of the display panics")
                    .extend_from_slice(&bytes[..read]);
            }
        });

        let asking = Command::new(std::env::current_exe().expect("this test binary has a path"))
            .args(["--exact", "terminal_prompts::asking_process", "--nocapture"])
            .env(QUESTION, question)
            .env(TERMINAL, &path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .expect("this test binary runs");
        Self {
            keyboard,
            line,
            shown,
            asking,
        }
    }

    fn type_line(&mut self, line: &str) {
        self.keyboard
            .write_all(format!("{line}\n").as_bytes())
            .expect("the terminal takes typing");
    }

    fn wait_until_shown(&mut self, text: &str) {
        self.wait(&format!("the terminal to show {text:?}"), |terminal| {
            terminal.shown().contains(text)
        });
    }

    fn wait_until_silent(&mut self) {
        self.wait("the prompt to turn the terminal's echo off", |terminal| {
            !echoes(&terminal.line)
        });
    }

    /// Waits for the asking process to be satisfied with its answer, and
    /// returns everything the terminal displayed.
    fn finish(mut self) -> String {
        self.wait_until_shown(ANSWERED);
        let status = self
            .asking
            .wait()
            .expect("the asking process is waited for");
        assert!(status.success(), "the asking process failed: {status}");
        self.shown()
    }

    fn shown(&self) -> String {
        let shown = self
            .shown
            .lock()
            .expect("the display thread does not panic");
        String::from_utf8_lossy(&shown).into_owned()
    }

    fn wait(&mut self, what: &str, mut happened: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !happened(self) {
            let ended: Option<ExitStatus> = self
                .asking
                .try_wait()
                .expect("the asking process is watched");
            // What it displayed last may still be on its way when it ends.
            if ended.is_some_and(|status| !status.success()) || Instant::now() > deadline {
                panic!(
                    "waited for {what}; the asking process: {ended:?}; shown: {:?}",
                    self.shown()
                );
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        // A failed test leaves the process waiting at its prompt. One that has
        // already ended has nothing to kill, which is no failure.
        let _ = self.asking.kill();
        let _ = self.asking.wait();
    }
}

/// Opens a terminal without taking it as this process's own.
fn open_terminal(path: &PathBuf) -> File {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(OFlags::NOCTTY.bits() as i32)
        .open(path)
        .expect("the terminal opens")
}

fn echoes(terminal: &File) -> bool {
    tcgetattr(terminal)
        .expect("the terminal has settings")
        .local_modes
        .contains(LocalModes::ECHO)
}
