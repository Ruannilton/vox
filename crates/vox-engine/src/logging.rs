use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use tracing_subscriber::fmt::MakeWriter;

#[derive(Clone)]
struct TeeWriterFactory {
    log_file: Arc<Mutex<File>>,
}

struct TeeWriter {
    log_file: Arc<Mutex<File>>,
}

impl<'a> MakeWriter<'a> for TeeWriterFactory {
    type Writer = TeeWriter;

    fn make_writer(&'a self) -> Self::Writer {
        TeeWriter {
            log_file: Arc::clone(&self.log_file),
        }
    }
}

impl Write for TeeWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let _ = io::stdout().write_all(buffer);
        let mut guard = self.log_file.lock();
        guard.write_all(buffer)?;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let _ = io::stdout().flush();
        let mut guard = self.log_file.lock();
        guard.flush()
    }
}

pub struct LogGuard {
    log_file: Arc<Mutex<File>>,
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        let mut guard = self.log_file.lock();
        let _ = guard.flush();
    }
}

pub fn init_logging(log_path: &Path) -> io::Result<LogGuard> {
    let file = File::create(log_path)?;
    let shared_file = Arc::new(Mutex::new(file));
    let factory = TeeWriterFactory {
        log_file: Arc::clone(&shared_file),
    };
    let _ = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(factory)
        .try_init();
    Ok(LogGuard {
        log_file: shared_file,
    })
}
