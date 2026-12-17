//! Live tests for `taji-openai` against OpenAI's real Realtime endpoint.
//!
//! Run from the repo root with:
//! `cargo test -p taji-openai --test live -- --ignored --test-threads=1 --nocapture`

use std::collections::VecDeque;
use std::process::Command;
use std::time::Duration;

use taji_openai::OpenAi;
use taji_plugin::voice::{INSTRUCTIONS, Input, Output, Secret, Setup, Voice};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const TEST_TIMEOUT: Duration = Duration::from_secs(60);
/// 40 ms of 24 kHz PCM16 mono, the page's chunk.
const CHUNK: usize = 1_920;

fn secret() -> Secret {
    let key = taji_live::env::secret("OPENAI_API_KEY")
        .expect("OPENAI_API_KEY must be set in env or .env");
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
        .args(["--data-format=LEI16@24000", question])
        .status()
        .expect("run macOS say (or set VOICE_LIVE_PCM)");
    assert!(status.success(), "macOS say exited with {status}");
    let bytes = std::fs::read(&wav).expect("read generated wav");
    let pcm = extract_pcm(&bytes);
    assert!(!pcm.is_empty(), "generated PCM is empty");
    pcm
}

/// The open microphone: a 40 ms frame at real-time pace, silence unless speech is queued.
fn mic(hears: mpsc::Sender<Input>) -> (mpsc::UnboundedSender<Vec<u8>>, JoinHandle<()>) {
    let (speak, mut speech) = mpsc::unbounded_channel::<Vec<u8>>();
    let task = tokio::spawn(async move {
        let mut queued: VecDeque<Vec<u8>> = VecDeque::new();
        let mut tick = tokio::time::interval(Duration::from_millis(40));
        loop {
            tick.tick().await;
            while let Ok(pcm) = speech.try_recv() {
                queued.extend(pcm.chunks(CHUNK).map(<[u8]>::to_vec));
            }
            let frame = queued.pop_front().unwrap_or_else(|| vec![0; CHUNK]);
            if hears.send(Input::Audio(frame)).await.is_err() {
                return;
            }
        }
    });
    (speak, task)
}

#[tokio::test]
#[ignore = "OPENAI_API_KEY"]
async fn link_proves_key() {
    let result = tokio::time::timeout(TEST_TIMEOUT, OpenAi::default().link(&secret()))
        .await
        .expect("link timed out");
    assert!(result.is_ok(), "link failed: {result:?}");
    taji_live::cell("openai", "voice", "link", "PASS");
}

#[tokio::test]
#[ignore = "OPENAI_API_KEY"]
async fn a_spoken_question_begins_a_spoken_turn_and_probes_order() {
    let pcm = question_pcm("What is the current price of Apple stock?");
    let (hears_tx, hears_rx) = mpsc::channel(256);
    let (says_tx, mut says_rx) = mpsc::channel(256);

    let arm = OpenAi::default();
    let setup = Setup {
        voice: "marin".into(),
        vocabulary: Vec::new(),
        instructions: INSTRUCTIONS.to_string(),
    };
    let handle = tokio::spawn(async move { arm.run(secret(), setup, hears_rx, says_tx).await });
    let (speak, mic_task) = mic(hears_tx.clone());
    speak.send(pcm).unwrap();

    let outcome = tokio::time::timeout(TEST_TIMEOUT, async {
        let mut heard_chars = 0usize;
        let mut heard_chars_at_first_call: Option<usize> = None;
        let mut began_spoken = false;
        let mut saw_call = false;
        let mut saw_audio = false;
        let mut saw_done = false;

        while let Some(out) = says_rx.recv().await {
            match out {
                Output::Heard(delta) => heard_chars += delta.chars().count(),
                Output::Interrupted | Output::Reconnecting | Output::Reconnected => {}
                Output::Began { spoken } => {
                    assert!(spoken, "the user's speech began a told turn");
                    began_spoken = true;
                }
                Output::Audio(bytes) => {
                    assert!(began_spoken, "audio before the turn's Began");
                    saw_audio |= !bytes.is_empty();
                }
                Output::Spoke(_) => assert!(began_spoken, "a transcript before the turn's Began"),
                Output::Call { id, .. } => {
                    assert!(began_spoken, "a call before the turn's Began");
                    if !saw_call {
                        saw_call = true;
                        heard_chars_at_first_call = Some(heard_chars);
                    }
                    hears_tx
                        .send(Input::Result {
                            call: id,
                            output: "Sent to Claude on desk \"Main\"; its reply will be announced."
                                .into(),
                        })
                        .await
                        .unwrap();
                }
                Output::Done => {
                    saw_done = true;
                    break;
                }
            }
        }

        // Trailing input transcription deltas show whether the whole transcript had
        // landed before the turn's first Call.
        let drain_until = tokio::time::Instant::now() + Duration::from_secs(2);
        while let Ok(Some(out)) = tokio::time::timeout_at(drain_until, says_rx.recv()).await {
            if let Output::Heard(delta) = out {
                heard_chars += delta.chars().count();
            }
        }

        mic_task.abort();
        let _ = mic_task.await;
        drop(hears_tx);
        let run_res = handle.await.expect("run task joined");
        (
            run_res,
            heard_chars,
            heard_chars_at_first_call,
            saw_call,
            saw_audio,
            saw_done,
        )
    })
    .await
    .expect("spoken test timed out");

    let (run_res, heard_chars, heard_chars_at_first_call, saw_call, saw_audio, saw_done) = outcome;
    assert!(run_res.is_ok(), "run failed: {run_res:?}");
    assert!(heard_chars > 0, "expected Heard transcript");
    assert!(saw_call || saw_audio, "expected Call or Audio");
    assert!(saw_done, "expected Done");

    let heard_before_call = match heard_chars_at_first_call {
        Some(at_call) => at_call > 0 && at_call == heard_chars,
        None => false,
    };
    taji_live::note(&format!("ORDER heard_before_call={heard_before_call}"));
    taji_live::cell("openai", "voice", "spoken", "PASS");
}

#[tokio::test]
#[ignore = "OPENAI_API_KEY"]
async fn speech_over_a_told_answer_interrupts_it_and_is_answered() {
    let second_pcm = question_pcm("Say the single word ready.");
    let (hears_tx, hears_rx) = mpsc::channel(256);
    let (says_tx, mut says_rx) = mpsc::channel(256);

    let arm = OpenAi::default();
    let setup = Setup {
        voice: "marin".into(),
        vocabulary: Vec::new(),
        instructions:
            "When an [answer ...] line arrives, speak the requested list slowly and clearly. \
            When the user speaks, answer briefly in one word."
                .to_string(),
    };
    let handle = tokio::spawn(async move { arm.run(secret(), setup, hears_rx, says_tx).await });
    let (speak, mic_task) = mic(hears_tx.clone());

    let outcome = tokio::time::timeout(TEST_TIMEOUT, async {
        hears_tx
            .send(Input::Tell(
                "[answer to \"count\"] Count slowly from one to twenty out loud, one number per sentence.".into(),
            ))
            .await
            .unwrap();

        // Speak once the told answer is audible, without waiting for its Done.
        let mut began_told = false;
        while let Some(out) = says_rx.recv().await {
            match out {
                Output::Began { spoken: false } => began_told = true,
                Output::Audio(bytes) if !bytes.is_empty() => break,
                Output::Spoke(_) | Output::Audio(_) | Output::Heard(_) => {}
                other => panic!("unexpected output before the speech: {other:?}"),
            }
        }
        assert!(
            began_told,
            "the Tell's turn began with no Began {{ spoken: false }}"
        );
        speak.send(second_pcm).unwrap();

        let mut interrupted = false;
        let mut done_count = 0usize;
        let mut began_spoken = false;
        let mut second_saw_audio = false;
        let mut second_saw_call = false;
        while let Some(out) = says_rx.recv().await {
            match out {
                Output::Interrupted => interrupted = true,
                Output::Done => {
                    done_count += 1;
                    if done_count == 2 {
                        break;
                    }
                }
                Output::Began { spoken } => {
                    assert!(spoken, "the speech began a told turn");
                    began_spoken = true;
                }
                Output::Audio(bytes) if done_count == 1 && !bytes.is_empty() => {
                    second_saw_audio = true;
                }
                Output::Call { id, .. } if done_count == 1 => {
                    second_saw_call = true;
                    hears_tx
                        .send(Input::Result {
                            call: id,
                            output: "Sent.".into(),
                        })
                        .await
                        .unwrap();
                }
                _ => {}
            }
        }

        mic_task.abort();
        let _ = mic_task.await;
        drop(hears_tx);
        let run_res = handle.await.expect("run task joined");
        (
            run_res,
            interrupted,
            done_count,
            began_spoken,
            second_saw_audio,
            second_saw_call,
        )
    })
    .await
    .expect("barge-in test timed out");

    let (run_res, interrupted, done_count, began_spoken, second_saw_audio, second_saw_call) =
        outcome;
    taji_live::note(&format!(
        "PROBE barge_in run_ok={} interrupted={interrupted} done_count={done_count} second_audio={second_saw_audio} second_call={second_saw_call} err={:?}",
        run_res.is_ok(),
        run_res.as_ref().err()
    ));
    assert!(run_res.is_ok(), "run failed: {run_res:?}");
    assert!(interrupted, "speech over the answer did not interrupt it");
    assert_eq!(done_count, 2, "expected two Done outputs in order");
    assert!(began_spoken, "the speech began no turn");
    assert!(
        second_saw_audio || second_saw_call,
        "expected Audio or Call from the spoken turn"
    );
    taji_live::cell("openai", "voice", "cut", "PASS");
}

/// Two coughs at 24 kHz: bursts of low-passed noise, sharp onset, fast decay.
fn cough_pcm() -> Vec<u8> {
    let (mut seed, mut low) = (0x2545_f491_u32, 0.0f32);
    let mut pcm = Vec::new();
    for burst in 0..2 {
        for i in 0..24_000 * 35 / 100 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let noise = seed as f32 / u32::MAX as f32 * 2.0 - 1.0;
            low += 0.3 * (noise - low);
            let t = i as f32 / 24_000.0;
            let level = if t < 0.25 {
                (t / 0.01).min(1.0) * (-t / 0.08).exp()
            } else {
                0.0
            };
            let sample = (low * level * 0.8 * f32::from(i16::MAX)) as i16;
            pcm.extend_from_slice(&sample.to_le_bytes());
        }
        if burst == 0 {
            pcm.extend(std::iter::repeat_n(0u8, 24_000 * 2 * 15 / 100));
        }
    }
    pcm
}

#[tokio::test]
#[ignore = "OPENAI_API_KEY"]
async fn a_cough_and_a_remark_to_someone_else_are_not_answered() {
    let (hears_tx, hears_rx) = mpsc::channel(256);
    let (says_tx, mut says_rx) = mpsc::channel(256);
    let arm = OpenAi::default();
    let setup = Setup {
        voice: "marin".into(),
        vocabulary: Vec::new(),
        instructions: INSTRUCTIONS.to_string(),
    };
    let handle = tokio::spawn(async move { arm.run(secret(), setup, hears_rx, says_tx).await });
    let (speak, mic_task) = mic(hears_tx.clone());
    let mut began = 0;
    let mut spoke = String::new();
    let mut calls = Vec::new();
    let mut audio = 0usize;
    for sound in [
        cough_pcm(),
        question_pcm("Hey Sam, are you coming to lunch with us later?"),
    ] {
        speak.send(sound).unwrap();
        let until = tokio::time::Instant::now() + Duration::from_secs(12);
        while let Ok(Some(out)) = tokio::time::timeout_at(until, says_rx.recv()).await {
            match out {
                Output::Began { .. } => began += 1,
                Output::Spoke(text) => spoke.push_str(&text),
                Output::Call { tool, .. } => calls.push(tool),
                Output::Audio(bytes) => audio += bytes.len(),
                _ => {}
            }
        }
    }
    mic_task.abort();
    drop(hears_tx);
    let _ = handle.await;
    taji_live::note(&format!(
        "PROBE noise began={began} calls={calls:?} audio={audio} spoke={spoke:?}"
    ));
    assert!(calls.is_empty(), "a tool was called: {calls:?}");
    assert_eq!(audio, 0, "the voice spoke: {spoke:?}");
    assert!(spoke.trim().is_empty(), "the voice answered: {spoke:?}");
    taji_live::cell("openai", "voice", "noise", "PASS");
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
#[ignore = "OPENAI_API_KEY"]
async fn writes_the_voice_samples() {
    let Some(dir) = samples_dir() else { return };
    let arm = OpenAi::default();
    let hz = arm.format().output_hz;
    for preset in arm.voices() {
        let (hears_tx, hears_rx) = mpsc::channel(256);
        let (says_tx, mut says_rx) = mpsc::channel(256);
        let setup = Setup {
            voice: preset.id.into(),
            vocabulary: Vec::new(),
            instructions: SAMPLE_INSTRUCTIONS.to_string(),
        };
        let session = OpenAi::default();
        let handle =
            tokio::spawn(async move { session.run(secret(), setup, hears_rx, says_tx).await });
        let (_speak, mic_task) = mic(hears_tx.clone());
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
        mic_task.abort();
        let _ = mic_task.await;
        drop(hears_tx);
        let run_res = handle.await.expect("run task joined");
        assert!(run_res.is_ok(), "run failed: {run_res:?}");
    }
}
