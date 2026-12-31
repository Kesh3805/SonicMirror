use std::fs;
use std::time::Instant;

use sonic_core::dsp::synth;
use sonic_core::media::wav;

use super::*;

/// A temporary music folder and application data directory.
struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("sonicmirror-ingest-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("music")).unwrap();
        Self { root }
    }

    fn music(&self) -> PathBuf {
        self.root.join("music")
    }

    /// A tone of `seconds` at `hz`, under the music folder.
    fn tone(&self, name: &str, hz: f64, seconds: f64) {
        let path = self.music().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let samples = synth::sine(8_000, seconds, hz, 0.5);
        fs::write(path, wav::encode_pcm16(&samples, 1, 8_000)).unwrap();
    }

    fn library(&self) -> Arc<LibraryService> {
        Arc::new(LibraryService::open(&self.root.join("data")).unwrap())
    }

    fn start(&self) -> Ingest {
        Ingest::with_workers(self.library(), 2, |_| {}).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn wait_until(ingest: &Ingest, what: &str, done: impl Fn(&Activity) -> bool) -> Activity {
    let start = Instant::now();
    loop {
        let a = ingest.activity().unwrap();
        if done(&a) {
            return a;
        }
        assert!(start.elapsed().as_secs() < 60, "{what}: {a:?}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn scanned(ingest: &Ingest) -> ScanReport {
    wait_until(ingest, "scan", |a| {
        a.scan.is_none() && a.last_scan.is_some() && lock(&ingest.inner.state).requests.is_empty()
    })
    .last_scan
    .unwrap()
}

fn rescan(ingest: &Ingest, fx: &Fixture) -> ScanReport {
    lock(&ingest.inner.state).last_scan = None;
    ingest.add_folder(&fx.music()).unwrap();
    scanned(ingest)
}

fn idle(ingest: &Ingest) -> Activity {
    wait_until(ingest, "analysis", |a| {
        a.scan.is_none() && a.jobs.queued + a.jobs.running == 0
    })
}

fn states(ingest: &Ingest) -> Vec<(String, String)> {
    let tracks = ingest.inner.library.tracks().unwrap();
    tracks
        .into_iter()
        .map(|t| (t.title, t.analysis_state))
        .collect()
}

fn all(ingest: &Ingest, state: &str) -> bool {
    states(ingest).iter().all(|(_, s)| s == state)
}

#[test]
fn a_folder_is_listed_at_once_and_measured_in_the_background() {
    let fx = Fixture::new("folder");
    fx.tone("a.wav", 440.0, 1.0);
    fx.tone("deep/er/b.WAV", 220.0, 1.0);
    fs::copy(fx.music().join("a.wav"), fx.music().join("copy.wav")).unwrap();
    fs::write(fx.music().join("notes.txt"), "not audio").unwrap();
    fs::write(fx.music().join("broken.mp3"), b"nope".repeat(500)).unwrap();

    let ingest = fx.start();
    ingest.set_paused(true).unwrap();
    let report = rescan(&ingest, &fx);
    assert_eq!(report.outcome, ScanOutcome::Complete);
    assert_eq!(report.folder.as_deref(), Some("music"));
    assert_eq!((report.added, report.skipped), (3, 1));
    assert_eq!(report.skipped_files[0].file_name, "broken.mp3");
    // Nothing is measured yet, but every track is known and playable.
    let library = Arc::clone(&ingest.inner.library);
    let tracks = library.tracks().unwrap();
    assert_eq!(tracks.len(), 3);
    for t in &tracks {
        assert_eq!(
            (t.analysis_state.as_str(), t.duration_ms),
            ("queued", Some(1000))
        );
        assert_eq!(t.availability, "available");
    }

    ingest.set_paused(false).unwrap();
    idle(&ingest);
    assert!(all(&ingest, "ready"), "{:?}", states(&ingest));
    let run = |title: &str| {
        let t = tracks.iter().find(|t| t.title == title).unwrap();
        library.analysis(&t.id).unwrap().unwrap().analysis_id
    };
    assert_eq!(run("a"), run("copy"), "identical audio shares one analysis");
    assert_ne!(run("a"), run("b"));
}

#[test]
fn scanning_again_finds_changes_and_confirmed_losses_only() {
    let fx = Fixture::new("rescan");
    fx.tone("keep.wav", 440.0, 1.0);
    fx.tone("edit.wav", 440.0, 1.0);
    fx.tone("lose.wav", 330.0, 1.0);
    let ingest = fx.start();
    rescan(&ingest, &fx);
    idle(&ingest);

    fx.tone("edit.wav", 880.0, 2.0);
    fs::remove_file(fx.music().join("lose.wav")).unwrap();
    let r = rescan(&ingest, &fx);
    assert_eq!((r.added, r.updated, r.unchanged, r.missing), (0, 1, 1, 1));
    idle(&ingest);
    let tracks = ingest.inner.library.tracks().unwrap();
    let find = |title: &str| tracks.iter().find(|t| t.title == title).unwrap();
    assert_eq!(find("edit").duration_ms, Some(2000));
    assert_eq!(find("lose").availability, "missing");
    assert_eq!(
        find("lose").analysis_state,
        "ready",
        "measurements are kept"
    );

    // The whole folder going away is not proof that its files were deleted.
    let elsewhere = fx.root.join("unplugged");
    let canonical = fx.music().canonicalize().unwrap();
    fs::rename(fx.music(), &elsewhere).unwrap();
    let source = ingest
        .inner
        .library
        .catalog()
        .request_scan(&canonical)
        .unwrap();
    lock(&ingest.inner.state).last_scan = None;
    ingest
        .inner
        .change(|s| s.requests.push_back(Request::Folder(source)));
    assert_eq!(scanned(&ingest).outcome, ScanOutcome::Unavailable);
    let kept = ingest.inner.library.tracks().unwrap();
    assert_eq!(
        kept.iter().filter(|t| t.availability == "missing").count(),
        1
    );
}

#[test]
fn work_cut_off_by_a_crash_is_finished_at_the_next_start() {
    let fx = Fixture::new("crash");
    for i in 0..6 {
        fx.tone(&format!("{i}.wav"), 200.0 + f64::from(i) * 50.0, 1.0);
    }
    {
        // What a killed process leaves behind: a pending scan, and a job that
        // still says it is running.
        let library = fx.library();
        library
            .register(&fx.music().join("0.wav").canonicalize().unwrap())
            .unwrap();
        let mut catalog = library.catalog();
        catalog
            .request_scan(&fx.music().canonicalize().unwrap())
            .unwrap();
        assert!(matches!(catalog.claim_job().unwrap(), Claim::Job(_)));
    }
    let ingest = fx.start();
    let report = scanned(&ingest);
    assert_eq!((report.added, report.unchanged), (5, 1));
    idle(&ingest);
    assert!(all(&ingest, "ready"), "{:?}", states(&ingest));
    assert_eq!(
        ingest.inner.library.catalog().pending_scans().unwrap(),
        Vec::new()
    );
}

#[test]
fn quitting_keeps_the_queue_and_loses_no_attempts() {
    let fx = Fixture::new("quit");
    for i in 0..4 {
        fx.tone(&format!("{i}.wav"), 200.0 + f64::from(i) * 50.0, 30.0);
    }
    let ingest = fx.start();
    ingest.add_folder(&fx.music()).unwrap();
    wait_until(&ingest, "start", |a| a.jobs.running == 2);
    let quit = Instant::now();
    drop(ingest);
    assert!(quit.elapsed().as_secs() < 5, "{:?}", quit.elapsed());

    let library = fx.library();
    let jobs = library.catalog().queue_counts().unwrap();
    assert_eq!((jobs.running, jobs.failed, jobs.cancelled), (0, 0, 0));
    drop(library);
    let ingest = fx.start();
    idle(&ingest);
    assert_eq!(states(&ingest).len(), 4);
    assert!(all(&ingest, "ready"), "{:?}", states(&ingest));
}

#[test]
fn cancelled_tracks_stay_and_can_be_measured_later() {
    let fx = Fixture::new("cancel");
    for i in 0..4 {
        fx.tone(&format!("{i}.wav"), 200.0 + f64::from(i) * 50.0, 20.0);
    }
    let ingest = fx.start();
    rescan(&ingest, &fx);
    wait_until(&ingest, "start", |a| a.jobs.running == 2);
    ingest.cancel().unwrap();
    let after = idle(&ingest);
    assert!(after.jobs.cancelled >= 2, "{after:?}");
    assert_eq!(states(&ingest).len(), 4);
    for t in ingest.inner.library.tracks().unwrap() {
        let measured = ingest.inner.library.analysis(&t.id).unwrap().is_some();
        assert_eq!(measured, t.analysis_state == "ready");
    }
    ingest.retry().unwrap();
    idle(&ingest);
    assert!(all(&ingest, "ready"), "{:?}", states(&ingest));
}

#[test]
fn a_file_that_cannot_be_decoded_fails_alone_and_says_why() {
    let fx = Fixture::new("fail");
    fx.tone("good.wav", 440.0, 1.0);
    // A valid header with no audio behind it.
    fs::write(
        fx.music().join("empty.wav"),
        wav::encode_pcm16(&[], 1, 8_000),
    )
    .unwrap();
    let ingest = fx.start();
    rescan(&ingest, &fx);
    let after = idle(&ingest);
    assert_eq!(after.jobs.failed, 1);
    let tracks = ingest.inner.library.tracks().unwrap();
    let empty = tracks.iter().find(|t| t.title == "empty").unwrap();
    assert_eq!(empty.analysis_state, "failed");
    assert_eq!(
        empty.analysis_error.as_deref(),
        Some("the file contains no audio samples")
    );
}

#[test]
fn activity_is_reported_and_ends_with_the_final_state() {
    let fx = Fixture::new("report");
    fx.tone("a.wav", 440.0, 1.0);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let ingest = Ingest::with_workers(fx.library(), 1, move |a| {
        lock(&sink).push(a.clone());
    })
    .unwrap();
    rescan(&ingest, &fx);
    idle(&ingest);
    let start = Instant::now();
    loop {
        let last = lock(&seen).last().cloned();
        if last.is_some_and(|a| a.scan.is_none() && a.jobs == QueueCounts::default()) {
            break;
        }
        assert!(start.elapsed().as_secs() < 10, "{:?}", lock(&seen));
        thread::sleep(Duration::from_millis(5));
    }
    let seen = lock(&seen);
    assert!(seen.windows(2).all(|w| w[0].revision < w[1].revision));
}

#[test]
fn workers_leave_room_for_the_interface_and_playback() {
    assert_eq!([1, 2, 4, 6, 32].map(worker_count), [1, 1, 2, 4, 4]);
}

#[test]
fn a_renamed_folder_keeps_its_tracks() {
    let fx = Fixture::new("move");
    fx.tone("old/a.wav", 440.0, 1.0);
    fx.tone("old/b.wav", 330.0, 1.0);
    let ingest = fx.start();
    rescan(&ingest, &fx);
    idle(&ingest);
    let ids = || {
        let mut all: Vec<_> = ingest.inner.library.tracks().unwrap();
        all.sort_by(|a, b| a.title.cmp(&b.title));
        all.into_iter()
            .map(|t| (t.id, t.availability, t.analysis_state))
            .collect::<Vec<_>>()
    };
    let before = ids();
    fs::rename(fx.music().join("old"), fx.music().join("new")).unwrap();
    rescan(&ingest, &fx);
    idle(&ingest);
    assert_eq!(ids(), before);
    let path = ingest.inner.library.track(&before[0].0).unwrap().path;
    assert!(path.ends_with("new/a.wav"), "{}", path.display());
}

#[test]
fn everything_is_searchable_by_texture_before_it_is_measured() {
    let fx = Fixture::new("scout");
    for (i, hz) in [220.0, 230.0, 1800.0, 1900.0].into_iter().enumerate() {
        fx.tone(&format!("{i}.wav"), hz, 61.0);
    }
    fx.tone("short.wav", 440.0, 1.0);
    let ingest = fx.start();
    rescan(&ingest, &fx);
    let library = Arc::clone(&ingest.inner.library);
    // Hold analysis once every quick pass has landed, and look at what is there.
    let heard = |t: &sonic_catalog::TrackRecord| t.title == "short" || t.texture_coverage != "none";
    wait_until(&ingest, "quick pass", |_| {
        let tracks = library.tracks().unwrap();
        tracks.len() == 5 && tracks.iter().all(heard)
    });
    ingest.set_paused(true).unwrap();
    wait_until(&ingest, "pause", |a| a.jobs.running == 0);
    let tracks = library.tracks().unwrap();
    if let Some(t) = tracks.iter().find(|t| t.texture_coverage == "preview") {
        let preview = library.preview(&t.id).unwrap().unwrap();
        assert_eq!(preview.windows.len(), 4);
        assert!(library.analysis(&t.id).unwrap().is_none());
    }
    let first = tracks.iter().find(|t| t.title == "0").unwrap();
    let search = library.texture_search(&first.id, 1).unwrap();
    assert!(search.compared >= 3, "{search:?}");
    assert_eq!(search.matches[0].title, "1");

    ingest.set_paused(false).unwrap();
    idle(&ingest);
    for t in library.tracks().unwrap() {
        assert_eq!(t.texture_coverage, "full", "{}", t.title);
        assert_eq!(library.preview(&t.id).unwrap(), None);
    }
    let search = library.texture_search(&first.id, 1).unwrap();
    assert_eq!((search.coverage.as_str(), search.compared), ("full", 4));
    assert_eq!(search.matches[0].title, "1");
}
