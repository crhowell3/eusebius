//! Logging to files in the app's log folder.
//!
//! - One file per day (`eusebius.YYYY-MM-DD.log`); only the newest
//!   [`KEEP_DAYS`] are kept, older ones are deleted automatically.
//! - At most [`DAILY_LIMIT_BYTES`] are written per day. Past that, one
//!   line says so and the rest of the day's messages are dropped, so a
//!   runaway loop can't fill the disk. The folder never holds much more
//!   than `KEEP_DAYS × DAILY_LIMIT_BYTES` (about 140 MB).
//! - Lines are written straight to the file, not buffered, so the last
//!   messages before a crash aren't lost. Panics are logged too.
//! - Every command logs its name and duration when it finishes, and its
//!   error if it fails (see the `#[tracing::instrument]` on each command).
//!   Command arguments are never logged: they hold members' names,
//!   addresses and phone numbers, and users may send these files to
//!   someone for help.
//!
//! The level defaults to `info`. Set `RUST_LOG` (e.g. `RUST_LOG=debug`,
//! or `RUST_LOG=eusebius_lib=debug,sqlx=warn`) to change it.

use std::io::{self, Write};
use std::path::Path;
use std::sync::Mutex;

use chrono::{NaiveDate, Utc};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::FmtSpan;
use tracing_subscriber::prelude::*;

/// How many daily log files are kept.
pub const KEEP_DAYS: usize = 14;

/// Most bytes written to the log in one day.
pub const DAILY_LIMIT_BYTES: u64 = 10 * 1024 * 1024;

/// Log level when `RUST_LOG` isn't set. sqlx logs every query at `info`,
/// which would drown out everything else, so it's limited to warnings.
const DEFAULT_FILTER: &str = "info,sqlx=warn";

/// Wraps a writer and stops writing once `limit` bytes have been written
/// on the current day (UTC, the same day boundary the daily files use).
pub struct DailyLimit<W> {
    inner: W,
    limit: u64,
    today: fn() -> NaiveDate,
    day: NaiveDate,
    written: u64,
    noted: bool,
}

impl<W: Write> DailyLimit<W> {
    pub fn new(inner: W, limit: u64) -> Self {
        Self::with_clock(inner, limit, || Utc::now().date_naive())
    }

    fn with_clock(inner: W, limit: u64, today: fn() -> NaiveDate) -> Self {
        Self {
            inner,
            limit,
            today,
            day: today(),
            written: 0,
            noted: false,
        }
    }
}

impl<W: Write> Write for DailyLimit<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let today = (self.today)();
        if today != self.day {
            self.day = today;
            self.written = 0;
            self.noted = false;
        }

        let len = u64::try_from(buf.len()).unwrap_or(u64::MAX);
        if self.written.saturating_add(len) > self.limit {
            if !self.noted {
                self.noted = true;
                let note = format!(
                    "{} WARN eusebius: today's log reached {} MB; further messages are dropped until tomorrow\n",
                    Utc::now().to_rfc3339(),
                    self.limit / (1024 * 1024)
                );
                self.inner.write_all(note.as_bytes())?;
                self.inner.flush()?;
            }
            // Report success so the logger doesn't treat it as a failure.
            return Ok(buf.len());
        }

        self.inner.write_all(buf)?;
        self.written = self.written.saturating_add(len);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Sends log lines to daily files in `dir` (and, in debug builds, to the
/// terminal too). Call once, as early as possible.
///
/// # Errors
///
/// Returns an error if the log folder can't be created or a global logger
/// is already set.
pub fn init(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;

    let files = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("eusebius")
        .filename_suffix("log")
        .max_log_files(KEEP_DAYS)
        .build(dir)?;
    let writer = Mutex::new(DailyLimit::new(files, DAILY_LIMIT_BYTES));

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));

    let file_layer = tracing_subscriber::fmt::layer()
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
        // One line when each command finishes, with how long it took.
        .with_span_events(FmtSpan::CLOSE);

    let terminal_layer = cfg!(debug_assertions).then(|| {
        tracing_subscriber::fmt::layer()
            .with_writer(io::stderr)
            .with_span_events(FmtSpan::CLOSE)
    });

    tracing_subscriber::registry()
        .with(filter)
        .with(file_layer)
        .with(terminal_layer)
        .try_init()?;

    log_panics();
    Ok(())
}

/// Logs panics (with where they happened) before the usual panic handling.
fn log_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info
            .payload()
            .downcast_ref::<&str>()
            .map(ToString::to_string)
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".to_string());
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        tracing::error!(%location, "panic: {message}");
        previous(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static DAY: AtomicU32 = AtomicU32::new(1);

    fn fake_today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, DAY.load(Ordering::SeqCst)).unwrap_or_default()
    }

    #[test]
    fn stops_at_the_daily_limit_with_one_note_and_resumes_the_next_day() {
        DAY.store(1, Ordering::SeqCst);
        let mut log = DailyLimit::with_clock(Vec::new(), 10, fake_today);

        log.write_all(b"12345\n").expect("first line");
        log.write_all(b"abcde\n").expect("over the limit is dropped, not an error");
        log.write_all(b"fghij\n").expect("still dropped");

        let text = String::from_utf8(log.inner.clone()).expect("utf8");
        assert!(text.starts_with("12345\n"));
        assert_eq!(text.matches("further messages are dropped").count(), 1);
        assert!(!text.contains("abcde") && !text.contains("fghij"));

        DAY.store(2, Ordering::SeqCst);
        log.write_all(b"next day\n").expect("new day");
        let text = String::from_utf8(log.inner.clone()).expect("utf8");
        assert!(text.ends_with("next day\n"));
    }

    /// Stands in for a command: arguments skipped, errors logged.
    #[tracing::instrument(skip_all, fields(ids = ids.len()), err)]
    fn delete_things(member_name: &str, ids: &[i64]) -> Result<(), String> {
        let _ = member_name;
        Err("Delete failed: database is locked".to_string())
    }

    #[test]
    fn commands_are_logged_to_a_daily_file_without_their_arguments() {
        let dir = std::env::temp_dir().join(format!("eusebius-log-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        init(&dir).expect("logging starts");

        tracing::info!("hello from the test");
        let _ = delete_things("Grace Rivera", &[1, 2, 3]);

        let file = std::fs::read_dir(&dir)
            .expect("log dir")
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("log")))
            .expect("a daily log file");
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        assert!(name.starts_with("eusebius."), "{name}");

        let text = std::fs::read_to_string(&file).expect("read log");
        assert!(text.contains("hello from the test"), "{text}");
        // The error, the command's name, how many ids, and how long it took.
        assert!(text.contains("ERROR") && text.contains("Delete failed: database is locked"), "{text}");
        assert!(text.contains("delete_things{ids=3}"), "{text}");
        assert!(text.contains("close time.busy="), "{text}");
        // But never the arguments themselves.
        assert!(!text.contains("Grace Rivera"), "{text}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_everything_under_the_limit() {
        DAY.store(1, Ordering::SeqCst);
        let mut log = DailyLimit::with_clock(Vec::new(), 1024, fake_today);
        for i in 0..10 {
            writeln!(log, "line {i}").expect("write");
        }
        let text = String::from_utf8(log.inner).expect("utf8");
        assert_eq!(text.lines().count(), 10);
    }
}
