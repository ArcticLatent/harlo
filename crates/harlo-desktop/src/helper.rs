//! The desktop helper process: its loop ([`serve`]) and the window's handle
//! on it ([`Helper`]).

// Rust guideline compliant 2026-10-09

#[cfg(target_os = "linux")]
pub use linux::{serve, serve_stdio};

#[cfg(target_os = "linux")]
mod linux {
    use std::io::{self, BufRead, BufReader, Read, Write};

    use crate::desktop::Desktop;
    use crate::wire::{Ask, Tell};

    /// Answers each [`Ask`] line read from `input` with a [`Tell`] line on
    /// `output`, until `input` ends.
    ///
    /// # Errors
    ///
    /// When `input` can't be read or `output` written.
    pub fn serve(
        input: impl Read,
        mut output: impl Write,
        desktop: &mut Desktop,
    ) -> io::Result<()> {
        for line in BufReader::new(input).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let tell = match serde_json::from_str::<Ask>(&line) {
                Ok(ask) => desktop.answer(ask),
                Err(error) => Tell::Failed {
                    message: format!("Harlo's desktop helper did not understand that: {error}"),
                },
            };
            serde_json::to_writer(&mut output, &tell)?;
            output.write_all(b"\n")?;
            output.flush()?;
        }
        Ok(())
    }

    /// Serves the window on this process's standard input and output, as the
    /// desktop helper process does. The process that started it (Harlo's
    /// window) and this one are never read.
    ///
    /// # Errors
    ///
    /// When standard input can't be read or standard output written.
    pub fn serve_stdio() -> io::Result<()> {
        let mut owners = vec![std::process::id()];
        #[cfg(unix)]
        owners.push(std::os::unix::process::parent_id());
        let mut desktop = Desktop::new(owners);
        serve(io::stdin().lock(), io::stdout().lock(), &mut desktop)
    }
}

#[cfg(unix)]
pub use unix::{Helper, HelperError, Stopper};

#[cfg(unix)]
mod unix {
    use std::fmt;
    use std::io::{self, BufRead as _, BufReader, Write as _};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;

    use crate::wire::{Ask, Tell};

    /// The window's handle on a desktop helper process.
    ///
    /// Dropping it ends the process, and so does an answer that doesn't
    /// come in time: a helper stuck in an app's accessibility tree is not
    /// asked anything again.
    #[derive(Debug)]
    pub struct Helper {
        child: Child,
        reader: BufReader<UnixStream>,
        writer: UnixStream,
    }

    impl Helper {
        /// Starts `command` as a helper that reads asks on its standard
        /// input and writes tells on its standard output.
        ///
        /// # Errors
        ///
        /// When the socket can't be made or the program can't start.
        pub fn spawn(mut command: Command) -> io::Result<Self> {
            let (ours, theirs) = UnixStream::pair()?;
            let input = OwnedFd::from(theirs.try_clone()?);
            let child = command
                .stdin(Stdio::from(input))
                .stdout(Stdio::from(OwnedFd::from(theirs)))
                .spawn()?;
            Ok(Self {
                child,
                reader: BufReader::new(ours.try_clone()?),
                writer: ours,
            })
        }

        /// Asks the helper and waits up to `wait` for its answer.
        ///
        /// # Errors
        ///
        /// When the helper can't be reached, has gone, says something that
        /// isn't a [`Tell`], or doesn't answer within `wait`. After any of
        /// those the helper has been ended: start another.
        pub fn ask(&mut self, ask: &Ask, wait: Duration) -> Result<Tell, HelperError> {
            let answer = self.exchange(ask, wait);
            if answer.is_err() {
                self.end();
            }
            answer
        }

        /// A handle that cuts the helper off from another thread, even while
        /// [`Helper::ask`] waits: that ask then fails at once, with
        /// [`HelperError::Gone`], and ends the helper.
        ///
        /// # Errors
        ///
        /// When the socket can't be shared.
        pub fn stopper(&self) -> io::Result<Stopper> {
            Ok(Stopper(self.writer.try_clone()?))
        }

        /// Whether the helper is still running.
        pub fn running(&mut self) -> bool {
            matches!(self.child.try_wait(), Ok(None))
        }

        /// Ends the helper at once.
        pub fn end(&mut self) {
            if self.running() {
                let _ = self.child.kill();
            }
            let _ = self.child.wait();
        }

        fn exchange(&mut self, ask: &Ask, wait: Duration) -> Result<Tell, HelperError> {
            let mut line = serde_json::to_vec(ask).map_err(HelperError::Garbled)?;
            line.push(b'\n');
            self.writer.write_all(&line).map_err(HelperError::Io)?;
            self.writer.flush().map_err(HelperError::Io)?;
            self.reader
                .get_ref()
                .set_read_timeout(Some(wait.max(Duration::from_millis(1))))
                .map_err(HelperError::Io)?;
            let mut answer = String::new();
            match self.reader.read_line(&mut answer) {
                Ok(0) => Err(HelperError::Gone),
                Ok(_) => serde_json::from_str(&answer).map_err(HelperError::Garbled),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    Err(HelperError::TimedOut)
                }
                Err(error) => Err(HelperError::Io(error)),
            }
        }
    }

    /// Cuts a [`Helper`] off from another thread: see [`Helper::stopper`].
    #[derive(Debug)]
    pub struct Stopper(UnixStream);

    impl Stopper {
        /// Cuts the helper off. Its ask under way, if any, fails at once.
        pub fn stop(&self) {
            // Fails only when the socket is closed already.
            let _ = self.0.shutdown(std::net::Shutdown::Both);
        }
    }

    impl Drop for Helper {
        fn drop(&mut self) {
            self.end();
        }
    }

    /// Why a [`Helper`] gave no answer.
    #[derive(Debug)]
    pub enum HelperError {
        /// The socket to it failed.
        Io(io::Error),
        /// It ended without answering.
        Gone,
        /// It took longer than it was given.
        TimedOut,
        /// What it said, or was to be told, isn't a message.
        Garbled(serde_json::Error),
    }

    impl fmt::Display for HelperError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                Self::Io(error) => write!(f, "Harlo couldn't reach its desktop helper: {error}"),
                Self::Gone => f.write_str("Harlo's desktop helper stopped."),
                Self::TimedOut => {
                    f.write_str("The app took too long to answer, so Harlo stopped asking it.")
                }
                Self::Garbled(error) => {
                    write!(f, "Harlo's desktop helper said something garbled: {error}")
                }
            }
        }
    }

    impl std::error::Error for HelperError {
        fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
            match self {
                Self::Io(error) => Some(error),
                Self::Garbled(error) => Some(error),
                Self::Gone | Self::TimedOut => None,
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use std::time::Instant;

        use super::*;
        use crate::wire::Refusal;

        fn shell(script: &str) -> Helper {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            Helper::spawn(command).expect("sh starts")
        }

        #[test]
        fn carries_an_ask_and_its_answer() {
            let mut helper = shell(
                r#"read -r line; case "$line" in *'"ask":"apps"'*) echo '{"tell":"refused","refusal":"off_limits"}';; esac; read -r rest"#,
            );
            let tell = helper.ask(&Ask::Apps, Duration::from_secs(5));
            assert_eq!(
                tell.ok(),
                Some(Tell::Refused {
                    refusal: Refusal::OffLimits
                })
            );
            assert!(helper.running());
        }

        #[test]
        fn ends_a_helper_that_does_not_answer_in_time() {
            let mut helper = shell("sleep 30");
            let started = Instant::now();
            let tell = helper.ask(&Ask::Apps, Duration::from_millis(200));
            assert!(matches!(tell, Err(HelperError::TimedOut)), "{tell:?}");
            assert!(started.elapsed() < Duration::from_secs(5));
            assert!(!helper.running());
        }

        #[test]
        fn a_stopper_cuts_off_an_ask_under_way() {
            let mut helper = shell("sleep 30");
            let stopper = helper.stopper().expect("the socket is shared");
            let started = Instant::now();
            let stopping = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(200));
                stopper.stop();
            });
            let tell = helper.ask(&Ask::Apps, Duration::from_secs(20));
            stopping.join().expect("the stopper ends");
            assert!(
                matches!(tell, Err(HelperError::Gone | HelperError::Io(_))),
                "{tell:?}"
            );
            assert!(started.elapsed() < Duration::from_secs(5));
            assert!(!helper.running());
        }

        #[test]
        fn says_when_the_helper_has_gone() {
            let mut helper = shell("exit 0");
            let tell = helper.ask(&Ask::Apps, Duration::from_secs(5));
            assert!(
                matches!(tell, Err(HelperError::Gone | HelperError::Io(_))),
                "{tell:?}"
            );
        }
    }
}
