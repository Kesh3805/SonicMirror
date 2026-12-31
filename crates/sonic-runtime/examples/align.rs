//! Line one recording up with another and print the evidence:
//! `cargo run --release -p sonic-runtime --example align -- a.flac b.flac [--drift] [out.json]`
//!
//! Uses a throwaway library; the files are only read.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use sonic_runtime::LibraryService;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (flags, args): (Vec<_>, Vec<_>) =
        std::env::args().skip(1).partition(|a| a.starts_with("--"));
    let [a, b, rest @ ..] = args.as_slice() else {
        return Err("give two audio files".into());
    };
    let data = std::env::temp_dir().join(format!("sonicmirror-align-{}", std::process::id()));
    let library = LibraryService::open(&data)?;
    let never = AtomicBool::new(false);
    let a = library.import_and_analyze(Path::new(a), &never)?;
    let b = library.import_and_analyze(Path::new(b), &never)?;
    let begun = Instant::now();
    let found = library.compare_signals(&a, &b, None, flags.iter().any(|f| f == "--drift"))?;
    let took = begun.elapsed();
    let m = &found.alignment;
    println!(
        "withheld {:?}; offset {:.4} ms, gain {:.3} dB, inverted {}, drift {:.2} ppm (measured {:?})",
        m.withheld, m.offset_ms, m.gain_db, m.inverted, m.drift_ppm, m.measured_drift_ppm
    );
    println!(
        "validated {:.1} of {:.1} s; lag spread {:?} samples; next best {:.2}; residual {:?} dB",
        m.validated_ms / 1000.0,
        (m.examined.end_ms - m.examined.start_ms) / 1000.0,
        m.lag_spread_samples,
        m.ambiguity,
        found.difference.as_ref().map(|d| d.residual_db)
    );
    println!("took {took:.2?}");
    if let [out, ..] = rest {
        std::fs::write(out, serde_json::to_string(&found)?)?;
    }
    drop(library);
    std::fs::remove_dir_all(&data)?;
    Ok(())
}
