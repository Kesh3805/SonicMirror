//! Import a folder in the background, as the desktop app does, and time it.
//! Running it again after killing it continues where it stopped.
//!
//! ```sh
//! cargo run --release -p sonic-runtime --example import -- <data-dir> [folder]
//! ```

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::Instant;

use sonic_runtime::{Ingest, LibraryService};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let data_dir = args.next().ok_or("usage: import <data-dir> [folder]")?;
    let library = Arc::new(LibraryService::open(&data_dir)?);
    let before = library.tracks()?;
    let ready = before.iter().filter(|t| t.analysis_state == "ready");
    println!("start: {} tracks, {} measured", before.len(), ready.count());

    let start = Instant::now();
    let (tx, rx) = channel();
    let ingest = Ingest::start(Arc::clone(&library), move |a| {
        let _ = tx.send(a.clone());
    })?;
    if let Some(folder) = args.next() {
        ingest.add_folder(&folder)?;
    }
    let (mut listed, mut scanned) = (false, false);
    loop {
        let a = ingest.activity()?;
        let elapsed = start.elapsed().as_secs_f64();
        if !listed && a.jobs.queued + a.jobs.running > 0 {
            listed = true;
            println!("{elapsed:7.2} s  first tracks playable");
        }
        if let (false, None, Some(report)) = (scanned, &a.scan, &a.last_scan) {
            scanned = true;
            println!("{elapsed:7.2} s  scan ended: {report:?}");
        }
        if a.scan.is_none() && a.jobs.queued + a.jobs.running == 0 && (scanned || elapsed > 1.0) {
            println!("{elapsed:7.2} s  idle: {:?}", a.jobs);
            break;
        }
        // Wakes on the next report, or soon enough to time the first track.
        let _ = rx.recv_timeout(std::time::Duration::from_millis(20));
    }
    Ok(())
}
