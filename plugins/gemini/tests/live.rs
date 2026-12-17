//! Live tests for `taji-gemini` against Google's real Gemini Live endpoint.
//!
//! Run from the repo root with:
//! `cargo test -p taji-gemini --test live -- --ignored --test-threads=1 --nocapture`

use std::collections::VecDeque;
use std::process::Command;
use std::time::Duration;

use taji_gemini::Gemini;
use taji_plugin::voice::{Failed, INSTRUCTIONS, Input, Output, Secret, Setup, Voice};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const TEST_TIMEOUT: Duration = Duration::from_secs(60);

fn secret() -> Secret {
    let key = taji_live::env::secret("GEMINI_API_KEY")
        .expect("GEMINI_API_KEY must be set in env or .env");
    Secret::from([("key".to_string(), key)])
}

/// Extract raw PCM bytes from a WAV container (scanning RIFF chunks for `data`), or pass raw PCM through.
fn extract_pcm(bytes: &[u8]) -> Vec<u8> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        let mut pos = 12;
        while pos + 8 <= bytes.len() {
            let id = &bytes[pos..pos + 4];
            let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
            pos += 8;
            if id == b"data" {
                let end = (pos + size).min(bytes.len());
                return bytes[pos..end].to_vec();
            }
            pos = pos.saturating_add(size + (size & 1));
        }
        panic!("WAV had no data chunk");
    }
    bytes.to_vec()
}

fn question_pcm(question: &str) -> Vec<u8> {
    if let Ok(path) = std::env::var("VOICE_LIVE_PCM") {
        let bytes = std::fs::read(&path).expect("read VOICE_LIVE_PCM");
        return extract_pcm(&bytes);
    }
    let dir = tempfile::tempdir().expect("temp dir for say");
    let wav = dir.path().join("question.wav");
    let status = Command::new("say")
        .args(["-o"])
        .arg(&wav)
        .args(["--data-format=LEI16@16000", question])
        .status()
        .expect("run macOS say (or set VOICE_LIVE_PCM)");
    assert!(status.success(), "macOS say exited with {status}");
    let bytes = std::fs::read(&wav).expect("read generated wav");
    let pcm = extract_pcm(&bytes);
    assert!(!pcm.is_empty(), "generated PCM is empty");
    pcm
}

#[tokio::test]
#[ignore = "GEMINI_API_KEY"]
async fn link_proves_key() {
    let result = tokio::time::timeout(TEST_TIMEOUT, Gemini::default().link(&secret()))
        .await
        .expect("link timed out");
    assert!(result.is_ok(), "link failed: {result:?}");
    taji_live::cell("gemini", "voice", "link", "PASS");
}

/// 40 ms of 16 kHz PCM16 mono.
const CHUNK: usize = 1_280;

/// The open microphone: one 40 ms chunk at real-time pace, of queued speech, else silence.
struct Mic {
    speech: mpsc::UnboundedSender<Vec<u8>>,
    task: JoinHandle<()>,
}

impl Mic {
    fn open(hears: mpsc::Sender<Input>) -> Self {
        let (speech, mut queued) = mpsc::unbounded_channel::<Vec<u8>>();
        let task = tokio::spawn(async move {
            let mut buffer = VecDeque::new();
            let mut tick = tokio::time::interval(Duration::from_millis(40));
            loop {
                tick.tick().await;
                while let Ok(pcm) = queued.try_recv() {
                    buffer.extend(pcm);
                }
                let mut chunk: Vec<u8> = buffer.drain(..buffer.len().min(CHUNK)).collect();
                chunk.resize(CHUNK, 0);
                if hears.send(Input::Audio(chunk)).await.is_err() {
                    return;
                }
            }
        });
        Self { speech, task }
    }

    fn say(&self, pcm: Vec<u8>) {
        self.speech.send(pcm).expect("the microphone is open");
    }
}

impl Drop for Mic {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// What `run` said, audio bytes dropped.
fn logged(out: Output) -> Output {
    match out {
        Output::Audio(_) => Output::Audio(Vec::new()),
        other => other,
    }
}

fn count(log: &[Output], what: impl Fn(&Output) -> bool) -> usize {
    log.iter().filter(|o| what(o)).count()
}

fn began(o: &Output) -> bool {
    matches!(o, Output::Began { .. })
}

/// Reads until a turn has begun, every `Began` has its `Done` and nothing comes
/// for 6 s (speech, the provider's end-of-speech wait and its first answer),
/// answering each call.
async fn settle(
    says: &mut mpsc::Receiver<Output>,
    hears: &mpsc::Sender<Input>,
    log: &mut Vec<Output>,
) {
    loop {
        let begun = count(log, began);
        let open = begun == 0 || begun > count(log, |o| *o == Output::Done);
        let quiet = if open {
            TEST_TIMEOUT
        } else {
            Duration::from_secs(6)
        };
        let Ok(Some(out)) = tokio::time::timeout(quiet, says.recv()).await else {
            return;
        };
        if let Output::Call { id, .. } = &out {
            hears
                .send(Input::Result {
                    call: id.clone(),
                    output: "Sent to Claude on desk \"Main\"; its reply will be announced.".into(),
                })
                .await
                .unwrap();
        }
        log.push(logged(out));
    }
}

/// Every `Began` has one `Done`, and after each `Interrupted` nothing of a turn
/// begun before it comes but `Done`s.
fn assert_turns(log: &[Output]) {
    assert_eq!(
        count(log, began),
        count(log, |o| *o == Output::Done),
        "{log:?}"
    );
    for (at, _) in log
        .iter()
        .enumerate()
        .filter(|(_, o)| **o == Output::Interrupted)
    {
        let open = count(&log[..at], began) - count(&log[..at], |o| *o == Output::Done);
        let mut ends = 0;
        for o in &log[at + 1..] {
            if ends == open || began(o) {
                break;
            }
            match o {
                Output::Done => ends += 1,
                Output::Heard(_) => {}
                other => panic!("{other:?} of a cut turn after Interrupted: {log:?}"),
            }
        }
    }
}

type Run = JoinHandle<Result<(), Failed>>;

fn start(setup: Setup) -> (Mic, mpsc::Sender<Input>, mpsc::Receiver<Output>, Run) {
    let (hears_tx, hears_rx) = mpsc::channel(256);
    let (says_tx, says_rx) = mpsc::channel(256);
    let arm = Gemini::default();
    let run = tokio::spawn(async move { arm.run(secret(), setup, hears_rx, says_tx).await });
    (Mic::open(hears_tx.clone()), hears_tx, says_rx, run)
}

#[tokio::test]
#[ignore = "GEMINI_API_KEY"]
async fn spoken_question_begins_spoken_and_ends_with_its_done() {
    let pcm = question_pcm("What is the current price of Apple stock?");
    let (mic, hears_tx, mut says_rx, run) = start(Setup {
        voice: "Kore".into(),
        vocabulary: Vec::new(),
        instructions: INSTRUCTIONS.to_string(),
    });

    let (run_res, log) = tokio::time::timeout(TEST_TIMEOUT, async {
        mic.say(pcm);
        let mut log = Vec::new();
        settle(&mut says_rx, &hears_tx, &mut log).await;
        drop(mic);
        drop(hears_tx);
        (run.await.expect("run task joined"), log)
    })
    .await
    .expect("spoken test timed out");

    assert!(run_res.is_ok(), "run failed: {run_res:?}");
    assert_turns(&log);
    let first = log.iter().find(|o| !matches!(o, Output::Heard(_)));
    assert_eq!(first, Some(&Output::Began { spoken: true }), "{log:?}");
    assert!(
        count(&log, |o| matches!(o, Output::Heard(_))) > 0,
        "{log:?}"
    );
    assert!(
        count(&log, |o| matches!(
            o,
            Output::Call { .. } | Output::Audio(_)
        )) > 0,
        "{log:?}"
    );

    let first_call = log.iter().position(|o| matches!(o, Output::Call { .. }));
    let heard_after_call =
        first_call.is_some_and(|at| log[at..].iter().any(|o| matches!(o, Output::Heard(_))));
    taji_live::note(&format!(
        "ORDER call={} heard_after_call={heard_after_call}",
        first_call.is_some()
    ));
    taji_live::cell("gemini", "voice", "spoken", "PASS");
}

#[tokio::test]
#[ignore = "GEMINI_API_KEY"]
async fn speech_mid_answer_interrupts_it_and_is_answered() {
    let second_pcm = question_pcm("Say the single word ready.");
    let (mic, hears_tx, mut says_rx, run) = start(Setup {
        voice: "Kore".into(),
        vocabulary: Vec::new(),
        instructions:
            "When an [answer ...] line arrives, speak the requested list slowly and clearly. \
            When the user speaks, answer briefly in one word."
                .to_string(),
    });

    let (run_res, log) = tokio::time::timeout(TEST_TIMEOUT, async {
        hears_tx
            .send(Input::Tell(
                "[answer to \"count\"] Count slowly from one to twenty out loud, one number per sentence.".into(),
            ))
            .await
            .unwrap();
        let mut log = Vec::new();
        while let Some(out) = says_rx.recv().await {
            let audio = matches!(&out, Output::Audio(b) if !b.is_empty());
            log.push(logged(out));
            if audio {
                break;
            }
        }
        mic.say(second_pcm);
        settle(&mut says_rx, &hears_tx, &mut log).await;
        drop(mic);
        drop(hears_tx);
        (run.await.expect("run task joined"), log)
    })
    .await
    .expect("barge-in test timed out");

    let interrupted = log.iter().position(|o| *o == Output::Interrupted);
    taji_live::note(&format!(
        "PROBE barge_in run_ok={} interrupted={} log={log:?}",
        run_res.is_ok(),
        interrupted.is_some()
    ));
    assert!(run_res.is_ok(), "run failed: {run_res:?}");
    assert_eq!(log.first(), Some(&Output::Began { spoken: false }));
    assert_turns(&log);
    let at = interrupted.expect("speech over the answer interrupts it");
    assert!(
        log[at..].contains(&Output::Began { spoken: true }),
        "the speech begins a spoken turn: {log:?}"
    );
    taji_live::cell("gemini", "voice", "cut", "PASS");
}

#[tokio::test]
#[ignore = "GEMINI_API_KEY"]
async fn speech_while_a_call_waits_ends_every_turn() {
    let first_pcm = question_pcm("What is the current price of Apple stock?");
    let second_pcm = question_pcm("Never mind.");
    let (mic, hears_tx, mut says_rx, run) = start(Setup {
        voice: "Kore".into(),
        vocabulary: Vec::new(),
        instructions: INSTRUCTIONS.to_string(),
    });

    let mut log = Vec::new();
    let mut held = None;
    let ran = tokio::time::timeout(TEST_TIMEOUT, async {
        mic.say(first_pcm);
        while let Some(out) = says_rx.recv().await {
            let end = matches!(out, Output::Done);
            if let Output::Call { id, .. } = &out {
                held = Some(id.clone());
            }
            log.push(logged(out));
            if end || held.is_some() {
                break;
            }
        }
        // The call keeps running while the user speaks, as the session's does; it lands after.
        mic.say(second_pcm);
        let speech_ends = tokio::time::Instant::now() + Duration::from_secs(5);
        // Every call gets its result, as the session gives one: one made while the user speaks included.
        let mut waiting: Vec<String> = held.iter().cloned().collect();
        while let Ok(Some(out)) = tokio::time::timeout_at(speech_ends, says_rx.recv()).await {
            if let Output::Call { id, .. } = &out {
                waiting.push(id.clone());
            }
            log.push(logged(out));
        }
        for call in waiting {
            hears_tx
                .send(Input::Result {
                    call,
                    output: "Sent.".into(),
                })
                .await
                .unwrap();
        }
        settle(&mut says_rx, &hears_tx, &mut log).await;
        drop(mic);
        drop(hears_tx);
        run.await.expect("run task joined")
    })
    .await;
    let run_res = ran.unwrap_or_else(|_| panic!("a turn was left without its Done: {log:?}"));

    taji_live::note(&format!(
        "PROBE paused_cut call={} interrupted={} log={log:?}",
        held.is_some(),
        log.contains(&Output::Interrupted)
    ));
    assert!(run_res.is_ok(), "run failed: {run_res:?}");
    assert_turns(&log);
    taji_live::cell("gemini", "voice", "paused_cut", "PASS");
}

/// Two coughs at 16 kHz: bursts of low-passed noise, sharp onset, fast decay.
fn cough_pcm() -> Vec<u8> {
    let (mut seed, mut low) = (0x2545_f491_u32, 0.0f32);
    let mut pcm = Vec::new();
    for burst in 0..2 {
        for i in 0..16_000 * 35 / 100 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
            low += 0.4 * (noise - low);
            let t = i as f32 / 16_000.0;
            let level = if t < 0.25 {
                (t / 0.01).min(1.0) * (-t / 0.08).exp()
            } else {
                0.0
            };
            let sample = (low * level * 0.8 * f32::from(i16::MAX)) as i16;
            pcm.extend_from_slice(&sample.to_le_bytes());
        }
        if burst == 0 {
            pcm.extend(std::iter::repeat_n(0u8, 16_000 * 2 * 15 / 100));
        }
    }
    pcm
}

#[tokio::test]
#[ignore = "GEMINI_API_KEY"]
async fn a_cough_and_a_remark_to_someone_else_are_not_answered() {
    let (mic, hears_tx, mut says_rx, run) = start(Setup {
        voice: "Kore".into(),
        vocabulary: Vec::new(),
        instructions: INSTRUCTIONS.to_string(),
    });
    let mut log = Vec::new();
    let mut spoke = String::new();
    for sound in [
        cough_pcm(),
        question_pcm("Hey Sam, are you coming to lunch with us later?"),
    ] {
        mic.say(sound);
        let until = tokio::time::Instant::now() + Duration::from_secs(12);
        while let Ok(Some(out)) = tokio::time::timeout_at(until, says_rx.recv()).await {
            if let Output::Spoke(text) = &out {
                spoke.push_str(text);
            }
            log.push(logged(out));
        }
    }
    drop(mic);
    drop(hears_tx);
    let _ = run.await;
    let calls = count(&log, |o| matches!(o, Output::Call { .. }));
    let audio = count(&log, |o| matches!(o, Output::Audio(_)));
    taji_live::note(&format!(
        "PROBE noise began={} calls={calls} audio={audio} spoke={spoke:?}",
        count(&log, began)
    ));
    assert_eq!(calls, 0, "{log:?}");
    assert_eq!(audio, 0, "the voice spoke: {spoke:?}");
    taji_live::cell("gemini", "voice", "noise", "PASS");
}

/// Taji's own lines, which each voice's clips say.
const SAMPLE_LINES: [&str; 3] = [
    "I'll check that now.",
    "Still working on it.",
    "It's waiting for your approval in Taji's window.",
];

/// Pipes `pcm` (s16le mono at `hz`) through ffmpeg into a 24 kHz mono 48 kbps mp3 at `path`.
fn write_mp3(pcm: &[u8], hz: u32, path: &std::path::Path) {
    use std::io::Write;
    use std::process::Stdio;
    let mut ffmpeg = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-y", "-f", "s16le", "-ar"])
        .arg(hz.to_string())
        .args([
            "-ac", "1", "-i", "-", "-ar", "24000", "-ac", "1", "-b:a", "48k",
        ])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("spawn ffmpeg");
    ffmpeg
        .stdin
        .take()
        .expect("ffmpeg stdin")
        .write_all(pcm)
        .expect("pipe PCM to ffmpeg");
    let status = ffmpeg.wait().expect("wait for ffmpeg");
    assert!(status.success(), "ffmpeg exited with {status}");
}

/// `TAJI_VOICE_SAMPLES` when set and ffmpeg is on `PATH`; otherwise says why the test skips.
fn samples_dir() -> Option<std::path::PathBuf> {
    let Ok(dir) = std::env::var("TAJI_VOICE_SAMPLES") else {
        eprintln!("skipped: TAJI_VOICE_SAMPLES names no directory");
        return None;
    };
    if Command::new("ffmpeg").arg("-version").output().is_err() {
        eprintln!("skipped: ffmpeg is not on PATH");
        return None;
    }
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).expect("create TAJI_VOICE_SAMPLES");
    Some(dir)
}

const SAMPLE_INSTRUCTIONS: &str = "Each message you receive is one line to record. Say exactly that line, word for word, in a natural voice, and nothing else: no greeting, no addition, no tool call.";

#[tokio::test]
#[ignore = "GEMINI_API_KEY"]
async fn writes_the_voice_samples() {
    let Some(dir) = samples_dir() else { return };
    let hz = Gemini::default().format().output_hz;
    for preset in Gemini::default().voices() {
        let (mic, hears_tx, mut says_rx, run) = start(Setup {
            voice: preset.id.into(),
            vocabulary: Vec::new(),
            instructions: SAMPLE_INSTRUCTIONS.to_string(),
        });
        for (n, line) in SAMPLE_LINES.iter().enumerate() {
            hears_tx.send(Input::Tell((*line).into())).await.unwrap();
            let pcm = tokio::time::timeout(TEST_TIMEOUT, async {
                let mut pcm = Vec::new();
                while let Some(out) = says_rx.recv().await {
                    match out {
                        Output::Audio(bytes) => pcm.extend(bytes),
                        Output::Done => break,
                        _ => {}
                    }
                }
                pcm
            })
            .await
            .expect("sample timed out");
            assert!(!pcm.is_empty(), "{} said nothing for {line:?}", preset.id);
            write_mp3(&pcm, hz, &dir.join(format!("{}_{}.mp3", preset.id, n + 1)));
        }
        drop(mic);
        drop(hears_tx);
        let run_res = run.await.expect("run task joined");
        assert!(run_res.is_ok(), "run failed: {run_res:?}");
    }
}
