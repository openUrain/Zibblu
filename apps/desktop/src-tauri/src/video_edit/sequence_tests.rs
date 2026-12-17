use super::super::{ExportSource, VideoExportRegistry};
use super::*;
use uuid::Uuid;

fn clip(source: f64, at: f64, length: f64) -> Segment {
    Segment {
        source,
        at,
        length,
        fade_in: 0.,
        fade_out: 0.,
    }
}

fn plan() -> EditPlan {
    EditPlan {
        video: vec![clip(2., 0.16, 0.6), clip(0., 1.16, 0.8)],
        audio: vec![clip(0.04, 0.16, 0.8), clip(2.04, 1.76, 0.8)],
        linked: false,
        muted: false,
    }
}

#[test]
fn native_boundaries_reject_unknown_paths_bad_times_overlaps_or_wrong_streams() {
    let info = VideoProbeInfo {
        duration_sec: 3.,
        picture_duration: Some(3.),
        fps: 25.,
        width: 160,
        height: 90,
        has_audio: true,
    };
    let check = |p: EditPlan| p.validate(&info, ExportFormat::Mp4).is_err();
    assert!(
        serde_json::from_str::<EditPlan>(
            r#"{"video":[],"audio":[],"muted":true,"linked":false,"path":"any"}"#
        )
        .is_err()
    );
    for invalid in [
        clip(-0.1, 0., 0.2),
        clip(0., -0.1, 0.2),
        clip(0., 0., 0.),
        clip(1., 1., -0.1),
        clip(0., 0., 0.039),
        clip(2.8, 0., 0.21),
        clip(0., 2.8, 0.21),
        clip(f64::NAN, 0., 1.),
        clip(0., f64::INFINITY, 1.),
        clip(0., 0., f64::NAN),
    ] {
        assert!(check(EditPlan {
            video: vec![invalid],
            ..plan()
        }));
        assert!(check(EditPlan {
            audio: vec![invalid],
            ..plan()
        }));
    }
    assert!(check(EditPlan {
        video: vec![],
        ..plan()
    }));
    assert!(check(EditPlan {
        video: vec![clip(1., 1., 0.8), clip(0., 1.4, 0.4)],
        ..plan()
    }));
    assert!(check(EditPlan {
        audio: vec![clip(0., 1.9, 0.4), clip(1., 1., 0.2)],
        ..plan()
    }));
    assert!(check(EditPlan {
        audio: vec![clip(0., 0., 0.2); MAX_SEGMENTS + 1],
        ..plan()
    }));
    assert!(check(EditPlan {
        linked: true,
        ..plan()
    }));
    assert!(
        plan()
            .validate(
                &VideoProbeInfo {
                    has_audio: false,
                    ..info.clone()
                },
                ExportFormat::Mp4
            )
            .is_err()
    );
    assert!(
        EditPlan {
            audio: vec![],
            ..plan()
        }
        .validate(&info, ExportFormat::M4a)
        .is_err()
    );
    for (a, b) in [
        (-0.01, 0.),
        (0., -0.01),
        (0.5, 0.31),
        (f64::INFINITY, 0.),
        (0., f64::NAN),
    ] {
        let mut p = plan();
        p.audio[0].fade_in = a;
        p.audio[0].fade_out = b;
        assert!(check(p));
    }
    let mut p = plan();
    p.video[0].fade_in = 0.2;
    assert!(check(p));
    let old: Segment = serde_json::from_str(r#"{"source":0,"at":0,"length":0.8}"#).unwrap();
    assert_eq!((old.fade_in, old.fade_out), (0.0, 0.0));
    let seq = plan().validate(&info, ExportFormat::Mp4).unwrap();
    assert_eq!(
        seq.span(&seq.video, 0, 25.),
        Span {
            before: 0,
            kept: 15,
            total: 15
        }
    );
    assert_eq!(
        seq.span(&seq.video, 1, 25.),
        Span {
            before: 10,
            kept: 20,
            total: 45
        }
    );
    assert_eq!(
        seq.span(&seq.audio, 1, 48000.),
        Span {
            before: 38400,
            kept: 38400,
            total: 76800
        }
    );
    // Decimal rounding on the last frame must not reject a legal cut.
    assert!(!check(EditPlan {
        video: vec![clip(2.96, 2.96, 3. - 2.96)],
        ..plan()
    }));
}

async fn run(binary: &str, bundled: &Path, args: &[&str], path: &Path, tail: &[&str]) -> Vec<u8> {
    let out = new_media_command(binary, Some(bundled))
        .args(["-v", "error"])
        .args(args)
        .arg(path)
        .args(tail)
        .output()
        .await
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

async fn make_source(path: &Path, bundled: &Path) {
    run("ffmpeg",bundled,&["-f","lavfi","-i",
        "color=red:s=160x90:r=25:d=1[r];color=lime:s=160x90:r=25:d=1[g];color=blue:s=160x90:r=25:d=1[b];[r][g][b]concat=n=3:v=1:a=0",
        "-f","lavfi","-i","sine=f=440:r=48000:d=1[a];sine=f=660:r=48000:d=1[b];sine=f=880:r=48000:d=1[c];[a][b][c]concat=n=3:v=0:a=1",
        "-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac"],path,&[]).await;
}

async fn verify_audio(path: &Path, bundled: &Path) {
    let bytes = run(
        "ffmpeg",
        bundled,
        &["-i"],
        path,
        &[
            "-map", "0:a:0", "-vn", "-ac", "1", "-ar", "8000", "-f", "s16le", "pipe:1",
        ],
    )
    .await;
    let pcm = bytes
        .chunks_exact(2)
        .map(|v| i16::from_le_bytes([v[0], v[1]]))
        .collect::<Vec<_>>();
    assert!(
        (19120..=19500).contains(&pcm.len()),
        "{} samples",
        pcm.len()
    );
    for (start, hz) in [(1600, 440.), (14400, 880.)] {
        let slice = &pcm[start..start + 3200];
        let measured = slice.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count() as f64 / 0.4;
        assert!(
            (measured - hz).abs() < 8.,
            "expected {hz}, measured {measured}"
        );
    }
    assert!(
        pcm[8000..11200].iter().all(|s| s.abs() < 50),
        "A1 gap must stay silent"
    );
}

#[tokio::test]
async fn real_independent_tracks_black_gaps_silence_and_three_audio_formats() {
    let tools = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("bin/ffmpeg");
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("原片 & color.mp4");
    make_source(&source, &tools).await;
    let original = std::fs::read(&source).unwrap();
    let peaks = audio_peaks(&source, Some(&tools)).await.unwrap();
    assert_eq!(peaks.len(), 2048);
    assert!(peaks.iter().all(|p| (0.0..=1.0).contains(p)));
    assert!(peaks.iter().any(|&p| p == 1.));
    for (format, codec, muted) in [
        (ExportFormat::Mp4, "aac", false),
        (ExportFormat::Mp4, "", true),
        (ExportFormat::M4a, "aac", true),
        (ExportFormat::Mp3, "mp3", false),
        (ExportFormat::Wav, "pcm_s16le", false),
    ] {
        let dest = temp
            .path()
            .join(format!("trim-{}.{}", Uuid::new_v4(), format.suffix()));
        let job = Job {
            source: source.clone(),
            destination: dest.clone(),
            format,
            bundled: Some(tools.clone()),
            plan: EditPlan { muted, ..plan() },
        };
        let mut updates = vec![];
        job.run(&Notify::new(), |f| updates.push(f)).await.unwrap();
        assert!(updates.last().unwrap() > &0.99);
        let meta: serde_json::Value = serde_json::from_slice(
            &run(
                "ffprobe",
                &tools,
                &["-show_streams", "-show_format", "-of", "json"],
                &dest,
                &[],
            )
            .await,
        )
        .unwrap();
        let streams = meta["streams"].as_array().unwrap();
        let has_video = format == ExportFormat::Mp4;
        assert_eq!(
            streams.len(),
            usize::from(has_video) + usize::from(!codec.is_empty())
        );
        let duration = meta["format"]["duration"]
            .as_str()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        let expected = if has_video && muted { 1.8 } else { 2.4 };
        assert!(
            (duration - expected).abs() < 0.05,
            "{format:?} expected {expected}, got {duration}"
        );
        if !codec.is_empty() {
            assert!(streams.iter().any(|s| s["codec_name"] == codec));
            verify_audio(&dest, &tools).await;
        } else {
            assert!(audio_peaks(&dest, Some(&tools)).await.unwrap().is_empty());
        }
        if has_video {
            assert_eq!(streams[0]["codec_name"], "h264");
            let pixels = run(
                "ffmpeg",
                &tools,
                &["-i"],
                &dest,
                &[
                    "-an",
                    "-vf",
                    "scale=1:1",
                    "-pix_fmt",
                    "rgb24",
                    "-f",
                    "rawvideo",
                    "pipe:1",
                ],
            )
            .await;
            let frame = |n: usize| &pixels[3 * n..3 * n + 3];
            assert_eq!(pixels.len() / 3, if muted { 45 } else { 60 });
            assert!(
                frame(5)[2] > 200 && frame(5)[0] < 40,
                "first cut must be blue"
            );
            assert!(
                frame(20).iter().all(|&p| p < 16),
                "inner V1 gap must be black"
            );
            assert!(
                frame(31)[0] > 200 && frame(31)[2] < 40,
                "second cut must be red"
            );
            if !muted {
                assert!(frame(55).iter().all(|&p| p < 16), "tail must be black");
            }
        }
        println!(
            "{format:?}, muted={muted}, duration={duration:.3}, audio={codec}, streams={}",
            streams.len()
        );
        std::fs::remove_file(dest).unwrap();
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
    }
    assert_eq!(std::fs::read(&source).unwrap(), original);
    let registry = VideoExportRegistry::default();
    registry.set_bundled_ffmpeg_dir(tools);
    let entry = registry
        .start_export(
            ExportSource {
                attachment_id: Uuid::new_v4(),
                generation: Uuid::new_v4(),
                path: &source,
                media_root: temp.path(),
                client: None,
            },
            plan(),
            ExportFormat::Wav,
        )
        .await
        .unwrap();
    let status = registry.cancel(entry.export_id).await.unwrap();
    assert_eq!(status.status, "cancelled");
    registry.cancel_all().await;
    assert_eq!(
        std::fs::read_dir(temp.path().join("tmp")).unwrap().count(),
        0
    );
}

#[tokio::test]
async fn a_cut_in_an_audio_tail_preserves_picture_and_all_timeline_slots() {
    let tools = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("bin/ffmpeg");
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("longer-audio.mp4");
    run(
        "ffmpeg",
        &tools,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=red:s=160x90:r=10:d=2",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:r=48000:d=4",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ],
        &source,
        &[],
    )
    .await;
    let info = probe_video(&source, Some(&tools)).await.unwrap();
    assert_eq!(info.picture_duration, Some(2.0));
    assert_eq!(info.duration_sec, 4.0);
    let thumbs = super::super::extract_thumbnails(&source, 12, Some(&tools))
        .await
        .unwrap();
    assert_eq!(thumbs.len(), 12);
    assert!(thumbs.iter().all(|b| b.starts_with(&[0xff, 0xd8])));
    let dest = temp.path().join("tail.mp4");
    let tail = clip(2.5, 0., 1.);
    Job {
        source,
        destination: dest.clone(),
        format: ExportFormat::Mp4,
        bundled: Some(tools.clone()),
        plan: EditPlan {
            video: vec![tail],
            audio: vec![tail],
            linked: true,
            muted: false,
        },
    }
    .run(&Notify::new(), |_| {})
    .await
    .unwrap();
    let output = probe_video(&dest, Some(&tools)).await.unwrap();
    assert_eq!(output.picture_duration, Some(1.0));
    assert!((output.duration_sec - 1.).abs() < 0.05 && output.has_audio);
    assert!(
        audio_peaks(&dest, Some(&tools))
            .await
            .unwrap()
            .iter()
            .any(|p| *p > 0.9)
    );
    let pixels = run(
        "ffmpeg",
        &tools,
        &["-i"],
        &dest,
        &[
            "-an",
            "-vf",
            "scale=1:1",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "pipe:1",
        ],
    )
    .await;
    assert_eq!(pixels.len(), 10 * 3);
    assert!(pixels.chunks_exact(3).all(|p| p[0] > 200 && p[2] < 40));
}

#[tokio::test]
async fn a_cut_after_the_audio_stream_ends_keeps_its_full_duration_as_silence() {
    let tools = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("bin/ffmpeg");
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("longer-picture.mp4");
    run(
        "ffmpeg",
        &tools,
        &[
            "-f",
            "lavfi",
            "-i",
            "color=red:s=160x90:r=25:d=4",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:r=48000:d=2",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
        ],
        &source,
        &[],
    )
    .await;
    let tail = clip(2.5, 0., 1.);
    let head = clip(0.5, 1., 0.5);
    let dest = temp.path().join("silent-start.wav");
    Job {
        source,
        destination: dest.clone(),
        format: ExportFormat::Wav,
        bundled: Some(tools.clone()),
        plan: EditPlan {
            video: vec![tail, head],
            audio: vec![tail, head],
            linked: true,
            muted: false,
        },
    }
    .run(&Notify::new(), |_| {})
    .await
    .unwrap();
    let pcm = run(
        "ffmpeg",
        &tools,
        &["-i"],
        &dest,
        &["-ac", "1", "-ar", "48000", "-f", "s16le", "pipe:1"],
    )
    .await;
    assert_eq!(pcm.len(), 72_000 * 2);
    assert!(pcm[..48_000 * 2].iter().all(|b| *b == 0));
    assert!(pcm[48_000 * 2..].iter().any(|b| *b > 0));
}

#[tokio::test]
async fn gain_envelope_is_linear_inside_its_clip_and_never_fades_an_adjacent_cut() {
    let tools = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("bin/ffmpeg");
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("source.mp4");
    make_source(&source, &tools).await;
    for format in [
        ExportFormat::Wav,
        ExportFormat::Mp3,
        ExportFormat::M4a,
        ExportFormat::Mp4,
    ] {
        let dest = temp.path().join(format!("fade.{}", format.suffix()));
        let first = clip(0., 0., 0.4);
        let last = clip(0., 0.8, 1.);
        let plan = EditPlan {
            video: vec![first, last],
            audio: vec![
                first,
                Segment {
                    fade_in: 0.25,
                    fade_out: 0.25,
                    ..last
                },
            ],
            muted: false,
            linked: true,
        };
        Job {
            source: source.clone(),
            destination: dest.clone(),
            format,
            bundled: Some(tools.clone()),
            plan,
        }
        .run(&Notify::new(), |_| {})
        .await
        .unwrap();
        let pcm = run(
            "ffmpeg",
            &tools,
            &["-i"],
            &dest,
            &[
                "-map", "0:a:0", "-vn", "-ac", "1", "-ar", "48000", "-f", "s16le", "pipe:1",
            ],
        )
        .await;
        let samples = pcm
            .chunks_exact(2)
            .map(|v| f64::from(i16::from_le_bytes([v[0], v[1]])))
            .collect::<Vec<_>>();
        let rms = |ms: usize| -> f64 {
            let interval = &samples[(ms - 10) * 48..(ms + 10) * 48];
            (interval.iter().map(|s| s * s).sum::<f64>() / interval.len() as f64).sqrt()
        };
        let reference = rms(1300);
        assert!(reference > 100.);
        for (at, expected) in [
            (35, 1.),
            (350, 1.),
            (620, 0.),
            (825, 0.1),
            (925, 0.5),
            (1050, 1.),
            (1550, 1.),
            (1675, 0.5),
            (1775, 0.1),
        ] {
            let actual = rms(at) / reference;
            assert!(
                (actual - expected).abs() < 0.10,
                "{format:?} @ {at}ms expected {expected} got {actual}"
            );
        }
        println!(
            "{format:?} decoded A1 gains in, center and out: {:.3}, {:.3}, {:.3}",
            rms(925) / reference,
            rms(1300) / reference,
            rms(1675) / reference
        );
    }
}
