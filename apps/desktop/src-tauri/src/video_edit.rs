use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex as StdMutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::Notify,
    task::JoinHandle,
    time::timeout,
};
use uuid::Uuid;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

mod sequence;
pub(crate) use sequence::{EditPlan, ExportFormat, audio_peaks};
const PROBE_TIMEOUT_SECS: u64 = 15;
const THUMBNAIL_TIMEOUT_SECS: u64 = 20;
const MAX_THUMBNAIL_BYTES: usize = 512 * 1024;
const TRIM_TEMP_PREFIX: &str = "trim-";
const TRIM_SUFFIXES: [&str; 6] = [".mp4", ".m4a", ".wav", ".mp3", ".flac", ".ffconcat"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VideoProbeInfo {
    pub duration_sec: f64,
    // Track and container lengths can differ (e.g. a lingering audio tail).
    #[serde(skip)]
    pub picture_duration: Option<f64>,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_audio: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VideoExportProgress {
    pub export_id: Uuid,
    pub status: String,
    pub progress: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Deserialize)]
struct FfprobeOutput {
    format: Option<FfprobeFormat>,
    streams: Option<Vec<FfprobeStream>>,
}

#[derive(Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
}

#[derive(Deserialize)]
struct StreamDisposition {
    attached_pic: Option<u8>,
}

#[derive(Deserialize)]
struct FfprobeStream {
    disposition: Option<StreamDisposition>,
    codec_type: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    r_frame_rate: Option<String>,
    avg_frame_rate: Option<String>,
    duration: Option<String>,
}

pub fn resolve_media_binary(program: &str, bundled_dir: Option<&Path>) -> PathBuf {
    let exe_name = if cfg!(windows) {
        format!("{program}.exe")
    } else {
        program.to_owned()
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = bundled_dir {
        candidates.push(dir.join(&exe_name));
        candidates.push(dir.join("ffmpeg").join(&exe_name));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.join("ffmpeg").join(&exe_name));
        candidates.push(exe_dir.join("bin").join("ffmpeg").join(&exe_name));
        candidates.push(exe_dir.join(&exe_name));
    }
    if let Some(env_dir) = std::env::var_os("ZIBBLU_FFMPEG_DIR") {
        let dir = PathBuf::from(env_dir);
        candidates.push(dir.join(&exe_name));
        candidates.push(dir.join("ffmpeg").join(&exe_name));
    }
    #[cfg(debug_assertions)]
    {
        candidates.push(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("bin")
                .join("ffmpeg")
                .join(&exe_name),
        );
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
        .unwrap_or_else(|| PathBuf::from(program))
}

fn new_media_command(program: &str, bundled_dir: Option<&Path>) -> Command {
    let resolved = resolve_media_binary(program, bundled_dir);
    let mut cmd = Command::new(resolved);
    cmd.stdin(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd
}

fn map_spawn_error(program: &str, err: std::io::Error) -> anyhow::Error {
    if err.kind() == ErrorKind::NotFound {
        anyhow!("`{program}` runtime was not found in the bundled ffmpeg directory or on PATH.")
    } else {
        anyhow!("Failed to launch `{program}`: {err}")
    }
}

fn parse_frame_rate(raw: Option<&str>) -> Option<f64> {
    let value = raw?.trim();
    if value.is_empty() {
        return None;
    }
    let fps = if let Some((num, den)) = value.split_once('/') {
        let n: f64 = num.trim().parse().ok()?;
        let d: f64 = den.trim().parse().ok()?;
        if !n.is_finite() || !d.is_finite() || d <= 0.0 || n <= 0.0 {
            return None;
        }
        n / d
    } else {
        value.parse::<f64>().ok()?
    };
    (fps.is_finite() && fps > 0.0 && fps <= 1000.0).then_some(fps)
}

fn parse_positive_f64(raw: Option<&str>) -> Option<f64> {
    let parsed = raw?.trim().parse::<f64>().ok()?;
    (parsed.is_finite() && parsed > 0.0).then_some(parsed)
}

pub fn parse_ffprobe_json(raw: &str) -> Result<VideoProbeInfo> {
    let parsed: FfprobeOutput = serde_json::from_str(raw).context("Invalid ffprobe JSON output")?;
    let streams = parsed.streams.unwrap_or_default();
    let video = streams
        .iter()
        .find(|s| s.codec_type.as_deref() == Some("video")
            && !s.disposition.as_ref().is_some_and(|d| d.attached_pic == Some(1)))
        .context("No video stream found")?;

    let width = video.width.filter(|&w| w > 0).context("Invalid video width")?;
    let height = video.height.filter(|&h| h > 0).context("Invalid video height")?;

    let duration_sec = parse_positive_f64(parsed.format.as_ref().and_then(|f| f.duration.as_deref()))
        .or_else(|| parse_positive_f64(video.duration.as_deref()))
        .context("Could not determine video duration")?;

    let fps = parse_frame_rate(video.avg_frame_rate.as_deref())
        .or_else(|| parse_frame_rate(video.r_frame_rate.as_deref()))
        .unwrap_or(30.0);

    let has_audio = streams
        .iter()
        .any(|s| s.codec_type.as_deref() == Some("audio"));

    Ok(VideoProbeInfo {
        duration_sec,
        picture_duration: parse_positive_f64(video.duration.as_deref()),
        width,
        height,
        fps,
        has_audio,
    })
}

// Apply the same single-file boundary to metadata, stills, waveforms and
// rendering. Only the native muxer may read generated concat manifests.
const MEDIA_INPUT: &[&str] = &[
    "-protocol_whitelist", "file", "-format_whitelist", "mov,matroska,webm,avi",
    "-max_streams", "32", "-probesize", "8388608", "-analyzeduration", "5000000",
];

pub async fn probe_video(path: &Path, bundled_dir: Option<&Path>) -> Result<VideoProbeInfo> {
    ensure!(path.is_file(), "Video file does not exist");
    let mut cmd = new_media_command("ffprobe", bundled_dir);
    cmd.args(MEDIA_INPUT)
        .args(["-v", "error", "-print_format", "json", "-show_entries",
            "format=duration:stream=codec_type,width,height,r_frame_rate,avg_frame_rate,duration:stream_disposition=attached_pic"])
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    let child = cmd.spawn().map_err(|err| map_spawn_error("ffprobe", err))?;
    let output = timeout(Duration::from_secs(PROBE_TIMEOUT_SECS), child.wait_with_output())
        .await
        .map_err(|_| anyhow!("Timed out probing video metadata with ffprobe"))?
        .context("Failed to read ffprobe output")?;

    ensure!(output.status.success(), "Could not read this video");
    let stdout = String::from_utf8(output.stdout).context("ffprobe output was not valid UTF-8")?;
    parse_ffprobe_json(&stdout)
}

async fn extract_single_thumbnail(
    path: &Path,
    timestamp_sec: f64,
    bundled_dir: Option<&Path>,
) -> Result<Vec<u8>> {
    let mut cmd = new_media_command("ffmpeg", bundled_dir);
    cmd.args(MEDIA_INPUT)
        .args(["-nostdin", "-v", "error", "-ss", &format!("{timestamp_sec:.6}"), "-i"])
        .arg(path)
        .args([
            "-map", "0:V:0", "-sn", "-dn", "-an",
            "-frames:v",
            "1",
            "-vf",
            "scale=-2:72",
            "-q:v",
            "6",
            "-f",
            "image2pipe",
            "-vcodec",
            "mjpeg",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);

    let mut child = cmd.spawn().map_err(|err| map_spawn_error("ffmpeg", err))?;
    let stdout = child.stdout.take().context("Missing ffmpeg stdout")?;

    let mut bytes = Vec::with_capacity(8192);
    let mut limited = stdout.take((MAX_THUMBNAIL_BYTES + 1) as u64);
    limited
        .read_to_end(&mut bytes)
        .await
        .context("Failed to read thumbnail bytes from ffmpeg")?;
    if bytes.len() > MAX_THUMBNAIL_BYTES {
        let _ = child.kill().await;
        let _ = child.wait().await;
        bail!("Thumbnail frame exceeded {} bytes", MAX_THUMBNAIL_BYTES);
    }

    let status = child.wait().await.context("Failed waiting for ffmpeg thumbnail")?;
    ensure!(status.success(), "Could not load video thumbnails");
    Ok(bytes)
}

#[cfg(desktop)]
pub async fn extract_video_cover(path: &Path, bundled_dir: Option<&Path>) -> Result<Vec<u8>> {
    const SCALE: &str = "scale=w='min(iw,640)':h='min(ih,640)':force_original_aspect_ratio=decrease:force_divisible_by=2";
    let filtered = format!("blackframe=amount=0:threshold=24,metadata=mode=select:key=lavfi.blackframe.pblack:function=less:value=98,{SCALE}");
    if let Ok(bytes) = render_video_cover(path, bundled_dir, &filtered).await
        && !bytes.is_empty()
    {
        return Ok(bytes);
    }
    render_video_cover(path, bundled_dir, SCALE).await
}

#[cfg(desktop)]
async fn render_video_cover(path: &Path, bundled_dir: Option<&Path>, filter: &str) -> Result<Vec<u8>> {
    let mut cmd = new_media_command("ffmpeg", bundled_dir);
    cmd.args(MEDIA_INPUT).args([
        "-nostdin", "-v", "error", "-max_alloc", "134217728",
        "-threads", "2", "-max_pixels", "8294400", "-i",
    ])
    .arg(path)
    .args([
        "-map", "0:V:0", "-an", "-sn", "-dn", "-map_metadata", "-1", "-filter_threads", "1",
        "-vf", filter,
        "-frames:v", "1", "-pix_fmt", "yuvj420p", "-q:v", "4", "-threads", "2",
        "-f", "image2pipe", "-vcodec", "mjpeg", "pipe:1",
    ])
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .kill_on_drop(true);
    timeout(Duration::from_secs(THUMBNAIL_TIMEOUT_SECS), async {
        let mut child = cmd.spawn().map_err(|err| map_spawn_error("ffmpeg", err))?;
        let stdout = child.stdout.take().context("Missing ffmpeg stdout")?;
        let mut bytes = Vec::new();
        stdout.take((MAX_THUMBNAIL_BYTES + 1) as u64).read_to_end(&mut bytes).await?;
        ensure!(bytes.len() <= MAX_THUMBNAIL_BYTES, "Video cover exceeded the size limit");
        ensure!(child.wait().await?.success(), "Video cover generation failed");
        Ok(bytes)
    })
    .await
    .context("Timed out generating video cover")?
}

pub async fn extract_thumbnails(
    path: &Path,
    count: usize,
    bundled_dir: Option<&Path>,
) -> Result<Vec<Vec<u8>>> {
    let info = probe_video(path, bundled_dir).await?;
    let target_count = count.clamp(8, 12);

    timeout(Duration::from_secs(THUMBNAIL_TIMEOUT_SECS), async {
        let mut frames: Vec<Vec<u8>> = Vec::with_capacity(target_count);
        let last_frame = (info.picture_duration.unwrap_or(info.duration_sec) - 1.0 / info.fps).max(0.);
        let mut last_time = None;
        for index in 0..target_count {
            let timestamp = (info.duration_sec * (index as f64 + 0.5) / (target_count as f64)).min(last_frame);
            let mut frame = if last_time == Some(timestamp) {
                Vec::new()
            } else {
                extract_single_thumbnail(path, timestamp, bundled_dir).await?
            };
            // Keep each slot aligned to the ruler, even on an audio tail.
            if frame.is_empty() {
                frame = match frames.last() {
                    Some(previous) => previous.clone(),
                    None => extract_single_thumbnail(path, 0.0, bundled_dir).await?,
                };
            }
            ensure!(!frame.is_empty(), "No video thumbnails could be extracted");
            last_time = Some(timestamp);
            frames.push(frame);
        }
        Ok(frames)
    })
    .await
    .map_err(|_| anyhow!("Timed out extracting video thumbnails"))?
}

pub fn parse_progress_line(line: &str, trim_duration_sec: f64) -> Option<f64> {
    if !trim_duration_sec.is_finite() || trim_duration_sec <= 0.0 {
        return None;
    }
    let trimmed = line.trim();
    if trimmed == "progress=end" {
        return Some(1.0);
    }
    // FFmpeg `-progress pipe:1` emits microseconds for both `out_time_us` and `out_time_ms`.
    if let Some(raw) = trimmed
        .strip_prefix("out_time_us=")
        .or_else(|| trimmed.strip_prefix("out_time_ms="))
    {
        let micros: i64 = raw.trim().parse().ok()?;
        if micros < 0 {
            return Some(0.0);
        }
        let elapsed_sec = (micros as f64) / 1_000_000.0;
        return Some((elapsed_sec / trim_duration_sec).clamp(0.0, 1.0));
    }
    None
}

pub fn cleanup_stale_trim_files(media_root: &Path) {
    let tmp_dir = media_root.join("tmp");
    let Ok(entries) = std::fs::read_dir(&tmp_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if !name_str.starts_with(TRIM_TEMP_PREFIX) || !TRIM_SUFFIXES.iter().any(|suffix| name_str.ends_with(suffix)) {
            continue;
        }
        let path = entry.path();
        if let Ok(meta) = std::fs::symlink_metadata(&path)
            && meta.is_file()
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub(crate) struct ExportSource<'a> {
    pub attachment_id: Uuid,
    pub generation: Uuid,
    pub path: &'a Path,
    pub media_root: &'a Path,
    pub client: Option<&'a zibblu_core::Client>,
}

struct ExportEntry {
    attachment_id: Uuid,
    generation: Uuid,
    format: ExportFormat,
    progress: VideoExportProgress,
    output_path: Option<PathBuf>,
    _temp_guard: Option<zibblu_core::TempFileGuard>,
    cancelled: Arc<AtomicBool>,
    cancel_notify: Arc<Notify>,
    task: Option<JoinHandle<()>>,
}

#[derive(Default)]
pub struct VideoExportRegistry {
    entries: Arc<StdMutex<HashMap<Uuid, ExportEntry>>>,
    bundled_dir: StdMutex<Option<PathBuf>>,
}

impl VideoExportRegistry {
    #[cfg(any(windows, test))]
    pub fn set_bundled_ffmpeg_dir(&self, dir: PathBuf) {
        *self.bundled_dir.lock().expect("bundled ffmpeg dir") = Some(dir);
    }

    pub fn bundled_ffmpeg_dir(&self) -> Option<PathBuf> {
        self.bundled_dir.lock().expect("bundled ffmpeg dir").clone()
    }

    pub(crate) async fn start_export(
        &self,
        source: ExportSource<'_>,
        plan: EditPlan,
        format: ExportFormat,
    ) -> Result<VideoExportProgress> {
        ensure!(source.path.is_file(), "Source video file does not exist");
        let tmp_dir = source.media_root.join("tmp");
        tokio::fs::create_dir_all(&tmp_dir).await.context("Could not prepare temporary export directory")?;
        let export_id = Uuid::new_v4();
        let prefix = format!("{TRIM_TEMP_PREFIX}{export_id}");
        let guard = source.client.map(|c| c.track_temp_prefix(prefix.clone()));
        let output = tmp_dir.join(format!("{prefix}.{}", format.suffix()));
        let job = sequence::Job {
            source: source.path.to_owned(), destination: output.clone(), plan, format,
            bundled: self.bundled_ffmpeg_dir(),
        };
        let initial = VideoExportProgress {
            export_id, status: "running".into(), progress: 0., output_size: None, error: None,
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        let notify = Arc::new(Notify::new());
        let entries = Arc::clone(&self.entries);
        let mut registry = self.entries.lock().expect("video export registry");
        ensure!(!registry.values().any(|e| e.generation == source.generation
            && e.progress.status == "running"), "Another export is in progress");
        let entry = ExportEntry {
            attachment_id: source.attachment_id, generation: source.generation, format,
            progress: initial.clone(), output_path: Some(output.clone()), _temp_guard: guard,
            cancelled: Arc::clone(&cancelled), cancel_notify: Arc::clone(&notify), task: None,
        };
        let task = tokio::spawn(async move {
            let result = job.run(&notify, |fraction| {
                if let Some(e) = entries.lock().expect("video export registry").get_mut(&export_id) {
                    e.progress.progress = e.progress.progress.max(fraction.clamp(0.,0.999));
                }
            }).await;
            let size = tokio::fs::metadata(&output).await.ok().map(|meta| meta.len());
            {
                let mut map = entries.lock().expect("video export registry");
                if let Some(entry) = map.get_mut(&export_id) {
                    if cancelled.load(Ordering::Relaxed) {
                        entry.progress.status = "cancelled".into();
                    } else if result.is_ok() && size.is_some_and(|n|n>0) {
                        entry.progress.status = "complete".into();
                        entry.progress.progress = 1.;
                        entry.progress.output_size = size;
                        return;
                    } else {
                        entry.progress.status = "failed".into();
                        // Keep paths, ffmpeg diagnostics and file metadata out of UI errors.
                        entry.progress.error = Some("Could not export the edited media".into());
                    }
                    entry.output_path = None;
                    entry._temp_guard = None;
                }
            }
            let _ = tokio::fs::remove_file(output).await;
        });
        registry.insert(export_id, ExportEntry { task:Some(task), ..entry });
        Ok(initial)
    }

    pub fn status(&self, export_id: Uuid) -> Option<VideoExportProgress> {
        let map = self.entries.lock().expect("video export registry");
        map.get(&export_id).map(|entry| entry.progress.clone())
    }

    pub async fn cancel(&self, export_id: Uuid) -> Option<VideoExportProgress> {
        let (task, notify) = {
            let mut map = self.entries.lock().expect("video export registry");
            let entry = map.get_mut(&export_id)?;
            if entry.progress.status != "running" {
                return Some(entry.progress.clone());
            }
            entry.cancelled.store(true, Ordering::Relaxed);
            (entry.task.take(), Arc::clone(&entry.cancel_notify))
        };
        notify.notify_one();
        if let Some(task) = task {
            let _ = task.await;
        }
        self.status(export_id)
    }

    pub fn viewer_status(&self, export_id: Uuid, id: Uuid, generation: Uuid) -> Option<VideoExportProgress> {
        let map = self.entries.lock().expect("video export registry");
        map.get(&export_id)
            .filter(|entry| entry.attachment_id == id && entry.generation == generation)
            .map(|entry| entry.progress.clone())
    }

    pub async fn cancel_for_generation(&self, generation: Uuid) {
        let ids: Vec<Uuid> = {
            let map = self.entries.lock().expect("video export registry");
            map.iter()
                .filter(|(_, entry)| entry.generation == generation)
                .map(|(id, _)| *id)
                .collect()
        };
        for id in ids {
            self.cleanup_entry(id).await;
        }
    }

    pub async fn cancel_all(&self) {
        let ids: Vec<Uuid> = {
            let map = self.entries.lock().expect("video export registry");
            // A completed export waiting for Send still belongs to the outgoing account.
            map.keys().copied().collect()
        };
        for id in ids {
            self.cleanup_entry(id).await;
        }
    }

    pub(crate) fn completed_format(&self, export_id: Uuid, id: Uuid, generation: Uuid) -> Option<ExportFormat> {
        let map = self.entries.lock().expect("video export registry");
        let entry = map.get(&export_id)?;
        (entry.attachment_id == id && entry.generation == generation && entry.progress.status == "complete"
            && entry.output_path.is_some()).then_some(entry.format)
    }

    pub(crate) fn take_completed_path(&self, export_id: Uuid, id: Uuid, generation: Uuid, format: ExportFormat) -> Option<PathBuf> {
        let mut map = self.entries.lock().expect("video export registry");
        let entry = map.get_mut(&export_id)?;
        if entry.attachment_id == id && entry.generation == generation && entry.format == format && entry.progress.status == "complete" {
            entry.output_path.take()
        } else {
            None
        }
    }

    pub async fn cleanup_entry(&self, export_id: Uuid) {
        let _ = self.cancel(export_id).await;
        let path = {
            let mut map = self.entries.lock().expect("video export registry");
            map.remove(&export_id).and_then(|entry| entry.output_path)
        };
        if let Some(path) = path {
            let _ = tokio::fs::remove_file(path).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        cleanup_stale_trim_files, parse_ffprobe_json, parse_progress_line,
    };
    use uuid::Uuid;

    #[test]
    fn parses_ffmpeg_progress_lines() {
        assert_eq!(parse_progress_line("out_time_us=5000000", 10.0), Some(0.5));
        assert_eq!(parse_progress_line("out_time_ms=2500000", 10.0), Some(0.25));
        assert_eq!(parse_progress_line("out_time_us=12000000", 10.0), Some(1.0));
        assert_eq!(parse_progress_line("out_time_us=N/A", 10.0), None);
        assert_eq!(parse_progress_line("progress=end", 10.0), Some(1.0));
        assert_eq!(parse_progress_line("frame=42", 10.0), None);
    }

    #[test]
    fn parses_ffprobe_json_streams_and_format() {
        let json = r#"{
            "streams": [
                {
                    "codec_type": "video",
                    "width": 1920,
                    "height": 1080,
                    "r_frame_rate": "30000/1001",
                    "avg_frame_rate": "30000/1001"
                },
                {
                    "codec_type": "audio"
                }
            ],
            "format": {
                "duration": "12.500000"
            }
        }"#;
        let info = parse_ffprobe_json(json).unwrap();
        assert_eq!(info.width, 1920);
        assert_eq!(info.height, 1080);
        assert!((info.duration_sec - 12.5).abs() < 1e-6);
        assert!((info.fps - (30000.0 / 1001.0)).abs() < 1e-4);
        assert!(info.has_audio);

        let no_audio_fallback = r#"{
            "streams": [
                {
                    "codec_type": "video",
                    "width": 640,
                    "height": 360,
                    "r_frame_rate": "24/1",
                    "avg_frame_rate": "0/0",
                    "duration": "4.25"
                }
            ]
        }"#;
        let info2 = parse_ffprobe_json(no_audio_fallback).unwrap();
        assert!(!info2.has_audio);
        assert_eq!(info2.fps, 24.0);
        assert!((info2.duration_sec - 4.25).abs() < 1e-6);

        assert!(parse_ffprobe_json(r#"{"streams": []}"#).is_err());
    }

    #[test]
    fn cleans_only_stale_trim_files() {
        let root = std::env::temp_dir().join(format!("zibblu-trim-test-{}", Uuid::new_v4()));
        let tmp = root.join("tmp");
        std::fs::create_dir_all(&tmp).unwrap();

        let trim_a = tmp.join(format!("trim-{}.mp4", Uuid::new_v4()));
        let trim_b = tmp.join("trim-stale.mp4");
        let keep_transfer = tmp.join("vorig-123.part");

        std::fs::write(&trim_a, b"partial").unwrap();
        std::fs::write(&trim_b, b"partial").unwrap();
        std::fs::write(&keep_transfer, b"active-download").unwrap();

        cleanup_stale_trim_files(&root);

        assert!(!trim_a.exists());
        assert!(!trim_b.exists());
        assert!(keep_transfer.is_file());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn bundled_ffmpeg_probes_extracts_thumbnails_and_exports_trimmed_mp4_without_path() {
        use super::{
            VideoExportRegistry, extract_thumbnails, probe_video, resolve_media_binary,
        };
        use sha2::{Digest, Sha256};

        let staged_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("bin")
            .join("ffmpeg");
        let ffmpeg_bin = resolve_media_binary("ffmpeg", Some(&staged_dir));
        let ffprobe_bin = resolve_media_binary("ffprobe", Some(&staged_dir));
        if cfg!(windows) {
            assert_eq!(ffmpeg_bin, staged_dir.join("ffmpeg.exe"));
            assert_eq!(ffprobe_bin, staged_dir.join("ffprobe.exe"));
        }
        assert!(ffmpeg_bin.is_absolute() && ffmpeg_bin.is_file());
        assert!(ffprobe_bin.is_absolute() && ffprobe_bin.is_file());

        let root = std::env::temp_dir().join(format!("zibblu-trim-e2e-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let fixture = root.join("source.mp4");

        let status = super::new_media_command("ffmpeg", Some(&staged_dir))
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x240:rate=25",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000",
                "-t",
                "3",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ])
            .arg(&fixture)
            .status()
            .await
            .unwrap();
        assert!(status.success(), "failed to generate test mp4 fixture");

        let orig_bytes = std::fs::read(&fixture).unwrap();
        let orig_sha = Sha256::digest(&orig_bytes);

        let info = probe_video(&fixture, Some(&staged_dir)).await.unwrap();
        assert_eq!((info.width, info.height), (320, 240));
        assert!(info.has_audio);
        assert!((2.7..=3.3).contains(&info.duration_sec));

        let thumbs = extract_thumbnails(&fixture, 8, Some(&staged_dir))
            .await
            .unwrap();
        assert_eq!(thumbs.len(), 8);
        assert!(thumbs.iter().all(|f| !f.is_empty()));

        let registry = VideoExportRegistry::default();
        registry.set_bundled_ffmpeg_dir(staged_dir.clone());
        let id = Uuid::new_v4();
        let generation = Uuid::new_v4();
        let clip = super::sequence::Segment { source: 0.5, at: 0.5, length: 1.5, fade_in: 0., fade_out: 0. };
        let initial = registry.start_export(
            super::ExportSource { attachment_id: id, generation, path: &fixture, media_root: &root, client: None },
            super::EditPlan { video: vec![clip], audio:vec![clip], muted:false, linked:true },
            super::ExportFormat::Mp4
        ).await.unwrap();
        assert!(registry.viewer_status(initial.export_id, Uuid::new_v4(), generation).is_none());
        assert!(registry.viewer_status(initial.export_id, id, Uuid::new_v4()).is_none());
        registry.cancel_for_generation(Uuid::new_v4()).await;
        assert!(registry.viewer_status(initial.export_id, id, generation).is_some());
        let mut final_progress = initial.clone();
        for _ in 0..80 {
            if let Some(p) = registry.status(initial.export_id) {
                final_progress = p;
                if final_progress.status != "running" {
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert_eq!(
            final_progress.status,
            "complete",
            "export failed: {:?}",
            final_progress.error
        );
        use super::ExportFormat;
        assert!(registry.take_completed_path(initial.export_id, Uuid::new_v4(), generation, ExportFormat::Mp4).is_none());
        assert!(registry.take_completed_path(initial.export_id, id, Uuid::new_v4(), ExportFormat::Mp4).is_none());
        assert!(registry.take_completed_path(initial.export_id, id, generation, ExportFormat::Wav).is_none());
        let exported = registry.take_completed_path(initial.export_id, id, generation, ExportFormat::Mp4).unwrap();
        let exported_info = probe_video(&exported, Some(&staged_dir)).await.unwrap();
        assert!(exported_info.has_audio);
        assert!((1.2..=1.8).contains(&exported_info.duration_sec));
        assert_eq!(
            Sha256::digest(std::fs::read(&fixture).unwrap()),
            orig_sha,
            "original video fixture must remain unchanged"
        );
        registry.cleanup_entry(initial.export_id).await;
        let _ = std::fs::remove_dir_all(&root);
    }
}
