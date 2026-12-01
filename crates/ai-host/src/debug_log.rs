//! The assistant's debug log: what each provider request was and how it ended.
//!
//! One redacted text line per event under `<data_dir>/assistant.log`, rotated
//! to `assistant.1.log` at 5 MiB. A failure line carries the provider's status,
//! machine code, request id, selected headers and the start of the response
//! body, so a 402 or a rejected model is diagnosable without a proxy. Keys
//! never reach the file: every line passes a [`Redactor`] that knows the
//! request's own key, then the provider patterns. Each tool call adds a
//! `tool.call` line with its name, arguments and result size. Prompts, file
//! contents and tool results are never logged.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::redact::Redactor;

/// The most bytes the current debug log may reach before rotation.
pub const DEBUG_LOG_LIMIT: u64 = 5 * 1024 * 1024;

/// The most response-body bytes one failure line keeps.
pub const BODY_LIMIT: usize = 2048;

/// The append-only debug log. Cloning shares the file and its write lock.
#[derive(Debug, Clone)]
pub struct DebugLog {
    root: PathBuf,
    // Concurrent turns and tests append whole lines; the lock keeps lines
    // from interleaving and serialises rotation.
    lock: Arc<Mutex<()>>,
}

impl DebugLog {
    /// A log under `<data_dir>/assistant.log`.
    pub fn new(data_dir: impl AsRef<Path>) -> Self {
        Self {
            root: data_dir.as_ref().to_path_buf(),
            lock: Arc::new(Mutex::new(())),
        }
    }

    /// The current file.
    pub fn current_path(&self) -> PathBuf {
        self.root.join("assistant.log")
    }

    /// The rotated file.
    pub fn rotated_path(&self) -> PathBuf {
        self.root.join("assistant.1.log")
    }

    /// Appends `event` and its `fields` as one redacted line.
    ///
    /// A write failure is ignored: debugging output must never fail a turn.
    pub fn record(&self, redactor: &Redactor, event: &str, fields: &[(&str, String)]) {
        let mut line = format!("{} {event}", timestamp(SystemTime::now()));
        for (name, value) in fields {
            let value = redactor.redact(value);
            line.push(' ');
            line.push_str(name);
            line.push('=');
            line.push_str(&quote(&value));
        }
        line.push('\n');
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = self.append(&line);
    }

    fn append(&self, line: &str) -> std::io::Result<()> {
        fs::create_dir_all(&self.root)?;
        let current = self.current_path();
        if fs::metadata(&current).map(|meta| meta.len()).unwrap_or(0) >= DEBUG_LOG_LIMIT {
            let rotated = self.rotated_path();
            if rotated.exists() {
                fs::remove_file(&rotated)?;
            }
            fs::rename(&current, &rotated)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&current)?;
        file.write_all(line.as_bytes())
    }
}

/// A value as one token: bare when it has no spaces or quotes, else quoted
/// with escaped quotes, backslashes and line breaks.
fn quote(value: &str) -> String {
    let plain = !value.is_empty()
        && !value
            .chars()
            .any(|c| c.is_whitespace() || c == '"' || c == '\\' || c.is_control());
    if plain {
        return value.to_owned();
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Cuts `body` to [`BODY_LIMIT`] bytes on a character boundary.
pub fn body_excerpt(body: &str) -> String {
    if body.len() <= BODY_LIMIT {
        return body.to_owned();
    }
    let mut end = BODY_LIMIT;
    while !body.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}… ({} more bytes)", &body[..end], body.len() - end)
}

/// `time` as an RFC 3339 UTC timestamp with milliseconds.
fn timestamp(time: SystemTime) -> String {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let secs = since.as_secs();
    let (year, month, day) = civil_from_days((secs / 86_400) as i64);
    let rest = secs % 86_400;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
        since.subsec_millis()
    )
}

/// Converts days since 1970-01-01 to a proleptic Gregorian date
/// (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn lines_are_redacted_quoted_and_timestamped() {
        let dir = tempfile::tempdir().expect("temp dir");
        let log = DebugLog::new(dir.path());
        let key = "oc_sk_1a2b3c4d5e6f7g8h9i0j".to_owned();
        let redactor = Redactor::new([key.clone()]);
        log.record(
            &redactor,
            "turn.failed",
            &[
                ("status", "402".to_owned()),
                (
                    "body",
                    format!("{{\"error\":\"no credit\",\"key\":\"{key}\"}}"),
                ),
            ],
        );

        let text = fs::read_to_string(log.current_path()).expect("read");
        assert!(
            !text.contains(&key),
            "the key never reaches the file: {text}"
        );
        assert!(text.contains(" turn.failed status=402 body=\""), "{text}");
        assert!(text.ends_with('\n'));
        assert_eq!(text.lines().count(), 1);
    }

    #[test]
    fn a_full_log_rotates_before_the_next_line() {
        let dir = tempfile::tempdir().expect("temp dir");
        let log = DebugLog::new(dir.path());
        fs::write(log.current_path(), vec![b'x'; DEBUG_LOG_LIMIT as usize]).expect("fill");
        log.record(&Redactor::new(Vec::new()), "test.started", &[]);
        assert!(log.rotated_path().exists());
        let text = fs::read_to_string(log.current_path()).expect("read");
        assert!(text.contains("test.started"));
    }

    #[test]
    fn long_bodies_are_cut_on_a_character_boundary() {
        let body = "é".repeat(BODY_LIMIT);
        let excerpt = body_excerpt(&body);
        assert!(excerpt.contains("more bytes"));
        assert!(excerpt.len() < body.len());
    }

    #[test]
    fn timestamps_are_rfc_3339_utc() {
        let time = UNIX_EPOCH + Duration::from_millis(1_796_063_356_123);
        assert_eq!(timestamp(time), "2026-11-30T18:29:16.123Z");
        assert_eq!(timestamp(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
    }
}
