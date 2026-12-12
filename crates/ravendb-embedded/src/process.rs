//! Ports of `Raven.Embedded/ProcessHelper.cs` and `ServerProcessExitedEventArgs.cs`: reading
//! the server's output and noticing when it exits.
//!
//! C# reads standard output until the server prints its URL and then stops reading it. Here a
//! thread per stream keeps reading for the life of the process, so the server never blocks on
//! a full pipe, and the last lines of each stream are kept for error messages.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::process::ExitStatus;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

/// The line the server prints once it listens (`Program.cs`); the URL follows it.
const URL_PREFIX: &str = "Server available on: ";

/// How many lines of each stream are kept for error messages.
const KEPT_LINES: usize = 200;

/// Port of `ServerProcessExitedEventArgs`: passed to the
/// [`on_process_exited`](crate::EmbeddedServer::on_process_exited) callbacks when the server
/// process exits, whether it was stopped or it crashed.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ServerProcessExited {
    /// The server's process ID.
    pub process_id: u32,
    /// How the process exited, if the operating system reported it.
    pub exit_status: Option<ExitStatus>,
}

/// The last lines a stream produced.
#[derive(Debug, Clone, Default)]
pub(crate) struct OutputLog(Arc<Mutex<VecDeque<String>>>);

impl OutputLog {
    fn push(&self, line: String) {
        let mut lines = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if lines.len() == KEPT_LINES {
            lines.pop_front();
        }
        lines.push_back(line);
    }

    /// The kept lines, one per line.
    pub(crate) fn text(&self) -> String {
        let lines = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut text = String::new();
        for line in lines.iter() {
            text.push_str(line);
            text.push('\n');
        }
        text
    }
}

/// What reading standard output during startup found.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Startup {
    /// The server printed its URL.
    Url(String),
    /// Standard output ended before the server printed a URL: the process exited.
    Ended,
}

/// Reads standard output on a thread: sends the URL once the server prints it, then keeps
/// draining. Every line is kept in the returned log and traced at debug level.
pub(crate) fn read_stdout(
    stdout: impl Read + Send + 'static,
    process_id: u32,
) -> (OutputLog, oneshot::Receiver<Startup>) {
    let log = OutputLog::default();
    let (tx, rx) = oneshot::channel();
    let kept = log.clone();
    std::thread::Builder::new()
        .name(format!("ravendb-server-{process_id}-stdout"))
        .spawn(move || {
            let mut tx = Some(tx);
            for line in lines(stdout) {
                tracing::debug!(target: "ravendb_embedded::server", pid = process_id, "{line}");
                if tx.is_some()
                    && let Some(url) = parse_server_url(&line)
                    && let Some(tx) = tx.take()
                {
                    let _ = tx.send(Startup::Url(url));
                }
                kept.push(line);
            }
            if let Some(tx) = tx {
                let _ = tx.send(Startup::Ended);
            }
        })
        .expect("spawning a thread to read the server's output");
    (log, rx)
}

/// Reads standard error on a thread until it ends, keeping its last lines.
pub(crate) fn read_stderr(
    stderr: impl Read + Send + 'static,
    process_id: u32,
) -> (OutputLog, std::thread::JoinHandle<()>) {
    let log = OutputLog::default();
    let kept = log.clone();
    let handle = std::thread::Builder::new()
        .name(format!("ravendb-server-{process_id}-stderr"))
        .spawn(move || {
            for line in lines(stderr) {
                tracing::debug!(target: "ravendb_embedded::server", pid = process_id, "{line}");
                kept.push(line);
            }
        })
        .expect("spawning a thread to read the server's errors");
    (log, handle)
}

/// The lines of a stream, decoded lossily (the server writes UTF-8), without line endings or
/// terminal color codes.
fn lines(stream: impl Read) -> impl Iterator<Item = String> {
    let mut reader = BufReader::new(stream);
    let mut buffer = Vec::new();
    std::iter::from_fn(move || {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(strip_ansi(String::from_utf8_lossy(&buffer).trim_end())),
        }
    })
}

/// Removes ANSI escape sequences (`ESC [ … letter`), which the server may write around the URL
/// to color it.
fn strip_ansi(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// The URL in the line the server prints once it listens (`Server available on: <url>`),
/// without a trailing slash.
pub(crate) fn parse_server_url(line: &str) -> Option<String> {
    let url = line.strip_prefix(URL_PREFIX)?.trim();
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host().is_none() {
        return None;
    }
    Some(url.trim_end_matches('/').to_owned())
}

/// Port of `EmbeddedServer.BuildStartupExceptionMessage`.
pub(crate) fn startup_error_message(reason: &str, output: &str, error: &str) -> String {
    let mut message = format!("Unable to start the RavenDB Server: {reason}");
    if !error.trim().is_empty() {
        message.push_str("\nError:\n");
        message.push_str(error.trim_end());
    }
    if !output.trim().is_empty() {
        message.push_str("\nOutput:\n");
        message.push_str(output.trim_end());
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_url_line() {
        assert_eq!(
            parse_server_url("Server available on: http://127.0.0.1:53412"),
            Some("http://127.0.0.1:53412".to_owned())
        );
        assert_eq!(
            parse_server_url("Server available on: https://a.ravendb.local:8443/"),
            Some("https://a.ravendb.local:8443".to_owned())
        );
        assert_eq!(parse_server_url("Tcp listening on 127.0.0.1:38888"), None);
        assert_eq!(parse_server_url("Server available on: "), None);
        assert_eq!(parse_server_url("Server available on: not a url"), None);
        assert_eq!(parse_server_url("  Server available on: http://x:1"), None);
    }

    #[test]
    fn strips_colors_and_line_endings() {
        let raw = "Server available on: \u{1b}[32mhttp://127.0.0.1:8080\u{1b}[0m\r\n".as_bytes();
        let lines: Vec<_> = lines(raw).collect();
        assert_eq!(lines, ["Server available on: http://127.0.0.1:8080"]);
        assert_eq!(
            parse_server_url(&lines[0]),
            Some("http://127.0.0.1:8080".to_owned())
        );
    }

    #[tokio::test]
    async fn stdout_reader_reports_the_url_and_keeps_draining() {
        let output = "RavenDB (c) Hibernating Rhinos\n\
                      Server available on: http://127.0.0.1:61001\n\
                      Tcp listening on 127.0.0.1:61002\n\
                      Server started, listening to requests...\n";
        let (log, startup) = read_stdout(std::io::Cursor::new(output.to_owned()), 1);
        assert_eq!(
            startup.await.unwrap(),
            Startup::Url("http://127.0.0.1:61001".to_owned())
        );
        // The reader keeps going after the URL; wait for it to reach the end.
        for _ in 0..100 {
            if log.text().contains("listening to requests") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(log.text(), output);
    }

    #[tokio::test]
    async fn stdout_reader_reports_the_end_without_a_url() {
        let output = "Unable to start the server.\nSystem.IO.IOException: port in use\n";
        let (log, startup) = read_stdout(std::io::Cursor::new(output.to_owned()), 1);
        assert_eq!(startup.await.unwrap(), Startup::Ended);
        assert_eq!(log.text(), output);
    }

    #[test]
    fn stderr_reader_keeps_the_last_lines() {
        let output: String = (0..KEPT_LINES + 5).map(|i| format!("line {i}\n")).collect();
        let (log, handle) = read_stderr(std::io::Cursor::new(output), 1);
        handle.join().unwrap();
        let text = log.text();
        assert!(text.starts_with("line 5\n"), "{text}");
        assert!(text.ends_with(&format!("line {}\n", KEPT_LINES + 4)));
    }

    #[test]
    fn startup_errors_include_both_streams() {
        let message = startup_error_message("the process exited", "out 1\nout 2\n", "boom\n");
        assert_eq!(
            message,
            "Unable to start the RavenDB Server: the process exited\nError:\nboom\nOutput:\nout 1\nout 2"
        );
        assert_eq!(
            startup_error_message("timed out", " ", ""),
            "Unable to start the RavenDB Server: timed out"
        );
    }
}
