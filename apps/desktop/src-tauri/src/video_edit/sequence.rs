//! Render one verified source as independent picture and sound tracks.
//! Only finite times and preset names cross the IPC boundary. All filter graphs,
//! scratch names and concat lists are generated here, never by the webview.
use super::{VideoProbeInfo, new_media_command, parse_progress_line, probe_video};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tempfile::TempPath;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
    sync::Notify,
    time::timeout,
};

const MAX_SEGMENTS: usize = 64;
const CLIP_MIN: f64 = 0.04;
const ROUNDING: f64 = 1e-6;
const PEAKS: usize = 2048;
const SAMPLE_RATE: usize = 48_000;
const WAVE_RATE: usize = 8000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ExportFormat {
    Mp4,
    M4a,
    Mp3,
    Wav,
}

impl ExportFormat {
    pub(crate) fn suffix(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::M4a => "m4a",
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Segment {
    pub source: f64,
    pub length: f64,
    pub at: f64,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EditPlan {
    pub video: Vec<Segment>,
    pub audio: Vec<Segment>,
    pub muted: bool,
    pub linked: bool,
}

#[derive(Debug)]
struct Sequence {
    video: Vec<Segment>,
    audio: Vec<Segment>,
    start: f64,
    end: f64,
    fps: f64,
}

impl EditPlan {
    fn validate(self, info: &VideoProbeInfo, format: ExportFormat) -> Result<Sequence> {
        let duration = info.duration_sec;
        ensure!(
            duration.is_finite() && duration > 0. && duration <= 86400. * 7.,
            "Invalid media duration"
        );
        for (audio, track) in [(false, &self.video), (true, &self.audio)] {
            ensure!(track.len() <= MAX_SEGMENTS, "Too many clips on one track");
            let mut end = 0.;
            for clip in track {
                ensure!(
                    [clip.source, clip.at, clip.length]
                        .into_iter()
                        .all(f64::is_finite)
                        && clip.source >= 0.
                        && clip.at >= 0.
                        && clip.at + ROUNDING >= end
                        && clip.length + ROUNDING >= CLIP_MIN
                        && clip.source + clip.length <= duration + ROUNDING
                        && clip.at + clip.length <= duration + ROUNDING,
                    "Invalid clip range"
                );
                ensure!(
                    clip.fade_in.is_finite()
                        && clip.fade_out.is_finite()
                        && clip.fade_in >= 0.
                        && clip.fade_out >= 0.
                        && clip.fade_in + clip.fade_out <= clip.length + ROUNDING
                        && (audio || (clip.fade_in == 0. && clip.fade_out == 0.)),
                    "Invalid audio fade"
                );
                end = clip.at + clip.length;
            }
        }
        ensure!(
            info.has_audio || self.audio.is_empty(),
            "This video has no audio track"
        );
        if self.linked {
            ensure!(
                self.video.len() == self.audio.len()
                    && self.video.iter().zip(&self.audio).all(|(a, b)| {
                        (a.at - b.at).abs() <= ROUNDING
                            && (a.source - b.source).abs() <= ROUNDING
                            && (a.length - b.length).abs() <= ROUNDING
                    }),
                "The linked tracks do not match"
            );
        }
        let (video, audio) = if format == ExportFormat::Mp4 {
            ensure!(!self.video.is_empty(), "Keep at least one video clip");
            (self.video, if self.muted { vec![] } else { self.audio })
        } else {
            ensure!(!self.audio.is_empty(), "This video has no audio track");
            (vec![], self.audio)
        };
        // No unintentional leading/trailing padding when trimming both ends.
        // Gaps *inside* these bounds remain black/silent, including L/J cuts.
        let start = video
            .iter()
            .chain(&audio)
            .map(|s| s.at)
            .fold(f64::INFINITY, f64::min);
        let end = video
            .iter()
            .chain(&audio)
            .map(|s| s.at + s.length)
            .fold(0., f64::max);
        let fps = info.fps.clamp(1., 240.);
        Ok(Sequence {
            video,
            audio,
            start,
            end,
            fps,
        })
    }
}

fn ffmpeg(bundled: Option<&Path>) -> Command {
    let mut command = new_media_command("ffmpeg", bundled);
    command.args(["-xerror", "-abort_on", "empty_output_stream"]);
    command
        .args(["-nostdin", "-v", "error", "-nostats", "-progress", "pipe:1"])
        .kill_on_drop(true)
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

async fn render(
    cmd: &mut Command,
    seconds: f64,
    cancel: &Notify,
    mut update: impl FnMut(f64),
) -> Result<()> {
    let mut child = cmd.spawn().context("Could not start media export")?;
    let mut lines = BufReader::new(
        child
            .stdout
            .take()
            .context("Could not read export progress")?,
    )
    .lines();
    // Drain the pipe while rendering. Use an explicit kill and wait so that
    // Windows can release the file handles before temporary files are dropped.
    let finished = tokio::select! {
        _ = cancel.notified() => false,
        _ = tokio::time::sleep(Duration::from_secs(120 + (seconds * 12.).ceil() as u64)) => false,
        result = async {
            while let Some(line) = lines.next_line().await? {
                if let Some(fraction) = parse_progress_line(&line, seconds) { update(fraction); }
            }
            Ok::<_, std::io::Error>(child.wait().await?.success())
        } => result?,
    };
    if !finished {
        let _ = child.kill().await;
    }
    ensure!(finished, "Could not export the edited media");
    Ok(())
}

/// Absolute boundary rounding, so 40 fractional cuts don't accumulate drift.
#[derive(Debug, PartialEq)]
struct Span {
    before: u64,
    kept: u64,
    total: u64,
}

impl Sequence {
    fn span(&self, track: &[Segment], index: usize, rate: f64) -> Span {
        let round = |time: f64| ((time - self.start) * rate).round() as u64;
        let previous = if index == 0 {
            0
        } else {
            round(track[index - 1].at + track[index - 1].length)
        };
        let start = round(track[index].at);
        let end = round(track[index].at + track[index].length);
        let finish = if index + 1 == track.len() {
            round(self.end)
        } else {
            end
        };
        Span {
            before: start.saturating_sub(previous),
            kept: end.saturating_sub(start),
            total: finish.saturating_sub(previous),
        }
    }

    fn picture_seek(&self, source: f64, picture_duration: Option<f64>) -> (f64, u64) {
        // Decode a short preroll so the final displayed frame is available even
        // when a cut is past the end of the picture but still inside the audio.
        let frame = (source * self.fps + ROUNDING).floor();
        let last = picture_duration
            .map(|t| ((t * self.fps).ceil() - 1.).max(0.))
            .unwrap_or(frame);
        let target = frame.min(last);
        let first = (target - self.fps.ceil()).max(0.);
        (first / self.fps, (target - first) as u64)
    }

    fn video_filter(&self, span: &Span, offset: u64) -> String {
        // A short/variable-rate last frame can be missing after a precise seek.
        // Extend the last decoded frame only inside the clip, then add real black gaps.
        let after = span.total - span.before - span.kept;
        let end = offset + span.kept;
        format!(
            "setpts=PTS-STARTPTS,pad=ceil(iw/2)*2:ceil(ih/2)*2,format=yuv420p,tpad=stop=1:stop_mode=clone,fps={:.8}:start_time=0,tpad=stop={end}:stop_mode=clone,trim=start_frame={offset}:end_frame={end},setpts=PTS-STARTPTS,tpad=start={}:stop={},setpts=PTS-STARTPTS",
            self.fps, span.before, after
        )
    }

    fn audio_filter(&self, span: &Span, clip: &Segment) -> String {
        // Use the same local linear gain as preview. Fade *before* inserting
        // silence, so an offset A1 clip never applies its fade to a gap.
        let samples = |duration: f64| (duration * SAMPLE_RATE as f64).round() as u64;
        let start = samples(clip.fade_in).min(span.kept);
        let end = samples(clip.fade_out).min(span.kept - start);
        let mut fades = String::new();
        if start != 0 {
            fades.push_str(&format!(",afade=t=in:ss=0:ns={start}:curve=tri"));
        }
        if end != 0 {
            fades.push_str(&format!(
                ",afade=t=out:ss={}:ns={end}:curve=tri",
                span.kept - end
            ));
        }
        format!(
            "aresample={SAMPLE_RATE}:async=1:first_pts=0,aformat=channel_layouts=stereo,apad=whole_len={},atrim=end_sample={},asetpts=N/SR/TB{fades},adelay={}S:all=1,apad=whole_len={}",
            span.kept, span.kept, span.before, span.total
        )
    }
}

/// Render clips sequentially, keeping one decoder live even for a reordered
/// 64-cut 4K timeline. Video is encoded once. Sound stays lossless until muxing.
pub(super) struct Job {
    pub source: PathBuf,
    pub destination: PathBuf,
    pub format: ExportFormat,
    pub bundled: Option<PathBuf>,
    pub plan: EditPlan,
}

fn scratch(destination: &Path, suffix: &str) -> Result<TempPath> {
    let directory = destination.parent().context("Missing export folder")?;
    let stem = destination
        .file_stem()
        .and_then(|s| s.to_str())
        .context("Missing export name")?;
    Ok(tempfile::Builder::new()
        .prefix(&format!("{stem}-"))
        .suffix(suffix)
        .tempfile_in(directory)?
        .into_temp_path())
}

impl Job {
    pub async fn run(self, cancel: &Notify, mut update: impl FnMut(f64)) -> Result<()> {
        let bundled = self.bundled.as_deref();
        let info = probe_video(&self.source, bundled).await?;
        let seq = self.plan.validate(&info, self.format)?;
        let length = seq.end - seq.start;
        let total_work = length
            * (if seq.video.is_empty() { 0. } else { 5. }
                + if seq.audio.is_empty() { 0. } else { 1. }
                + 1.);
        let mut completed = 0.;
        let mut files = Vec::new();
        let mut mux = ffmpeg(bundled);
        for (picture, track) in [(true, &seq.video), (false, &seq.audio)] {
            if track.is_empty() {
                continue;
            }
            let mut list = String::from("ffconcat version 1.0\n");
            let rate = if picture { seq.fps } else { SAMPLE_RATE as f64 };
            for (index, segment) in track.iter().enumerate() {
                let span = seq.span(track, index, rate);
                ensure!(span.kept > 0, "This clip is shorter than a frame");
                let path = scratch(&self.destination, if picture { ".mp4" } else { ".flac" })?;
                let (seek, offset) = if picture {
                    seq.picture_seek(segment.source, info.picture_duration)
                } else {
                    (segment.source, 0)
                };
                let mut cmd = ffmpeg(bundled);
                cmd.args(super::MEDIA_INPUT)
                    .args(["-y", "-ss", &format!("{seek:.9}"), "-i"])
                    .arg(&self.source)
                    .args(["-map_metadata", "-1", "-map_chapters", "-1", "-sn", "-dn"]);
                if picture {
                    cmd.args([
                        "-map",
                        "0:V:0",
                        "-an",
                        "-vf",
                        &seq.video_filter(&span, offset),
                        "-frames:v",
                        &span.total.to_string(),
                        "-c:v",
                        "libx264",
                        "-preset",
                        "veryfast",
                        "-crf",
                        "20",
                        "-bf",
                        "0",
                        "-pix_fmt",
                        "yuv420p",
                    ]);
                } else {
                    cmd.args([
                        "-map",
                        "0:a:0",
                        "-vn",
                        "-af",
                        &seq.audio_filter(&span, segment),
                        "-c:a",
                        "flac",
                        "-compression_level",
                        "0",
                        // The concat demuxer keeps the first clip's FLAC stream
                        // metadata. Varying block sizes can drop later clips.
                        "-frame_size",
                        "1152",
                    ]);
                }
                let seconds = span.total as f64 / rate;
                let weight = seconds * if picture { 5. } else { 1. };
                render(cmd.arg(&path), seconds, cancel, |f| {
                    update((completed + weight * f) / total_work)
                })
                .await?;
                ensure!(
                    tokio::fs::metadata(&path).await?.len() > 0,
                    "Empty media clip"
                );
                completed += weight;
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .context("Invalid clip name")?;
                list.push_str(&format!("file {name}\nduration {seconds:.9}\n"));
                files.push(path);
            }
            let playlist = scratch(&self.destination, ".ffconcat")?;
            tokio::fs::write(&playlist, list).await?;
            mux.args([
                "-protocol_whitelist",
                "file",
                "-f",
                "concat",
                "-safe",
                "1",
                "-i",
            ])
            .arg(&playlist);
            files.push(playlist);
        }

        mux.args(["-n", "-map_metadata", "-1", "-map_chapters", "-1"]);
        if !seq.video.is_empty() {
            mux.args(["-map", "0:v:0", "-c:v", "copy"]);
        }
        if !seq.audio.is_empty() {
            mux.args([
                "-map",
                if seq.video.is_empty() {
                    "0:a:0"
                } else {
                    "1:a:0"
                },
            ]);
            mux.args(match self.format {
                ExportFormat::Mp4 | ExportFormat::M4a => &["-c:a", "aac", "-b:a", "192k"][..],
                ExportFormat::Mp3 => &["-c:a", "libmp3lame", "-q:a", "2"],
                ExportFormat::Wav => &["-c:a", "pcm_s16le", "-rf64", "auto"],
            });
        }
        if matches!(self.format, ExportFormat::Mp4 | ExportFormat::M4a) {
            mux.args(["-movflags", "+faststart"]);
        }
        render(mux.arg(&self.destination), length, cancel, |f| {
            update((completed + length * f) / total_work)
        })
        .await?;
        ensure!(
            tokio::fs::metadata(&self.destination).await?.len() > 0,
            "Export produced an empty file"
        );
        Ok(())
    }
}

/// Reduce a streaming mono decode to a fixed-size envelope. Never ship samples,
/// native paths or an unbounded PCM buffer to the webview.
pub(crate) async fn audio_peaks(path: &Path, bundled: Option<&Path>) -> Result<Vec<f32>> {
    let info = probe_video(path, bundled).await?;
    if !info.has_audio {
        return Ok(Vec::new());
    }
    let n = (info.duration_sec * WAVE_RATE as f64).ceil() as u64;
    ensure!(
        (1..=7 * 86400 * WAVE_RATE as u64).contains(&n),
        "Invalid media duration"
    );
    let mut cmd = new_media_command("ffmpeg", bundled);
    cmd.args(super::MEDIA_INPUT)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-vn",
            "-ac",
            "1",
            "-af",
            "aresample=8000:async=1:first_pts=0",
            "-ar",
            "8000",
            "-f",
            "s16le",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd.spawn().context("Could not read the audio track")?;
    let mut pipe = child.stdout.take().context("Missing audio stream")?;
    timeout(Duration::from_secs(45), async {
        let mut samples = 0_u64;
        let mut bins = vec![0_f32; PEAKS];
        let mut leftover = 0;
        let mut buf = [0u8; 16384];
        loop {
            let len = pipe.read(&mut buf[leftover..]).await?;
            if len == 0 {
                break;
            }
            let end = leftover + len;
            for pair in buf[..end].chunks_exact(2) {
                let index = ((PEAKS as u64 * samples / n) as usize).min(PEAKS - 1);
                let amplitude = i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs() as f32;
                bins[index] = bins[index].max(amplitude);
                samples += 1;
            }
            leftover = end % 2;
            if leftover > 0 {
                buf[0] = buf[end - 1];
            }
        }
        ensure!(
            child.wait().await?.success() && samples > 0,
            "Could not read the audio track"
        );
        let peak = bins.iter().copied().fold(1.0, f32::max);
        bins.iter_mut().for_each(|b| *b /= peak);
        Ok::<_, anyhow::Error>(bins)
    })
    .await
    .context("Reading the audio track timed out")?
}

#[cfg(test)]
#[path = "sequence_tests.rs"]
mod tests;
