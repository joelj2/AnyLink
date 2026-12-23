use crate::models::{
    DownloadRequest, HealthResponse, JobStatus, MediaInfo, MediaKind, Platform, ProgressEvent,
};
use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{broadcast, RwLock};

pub struct JobEntry {
    pub status: JobStatus,
    pub tx: broadcast::Sender<ProgressEvent>,
    pub created_at: std::time::Instant,
    pub job_dir: PathBuf,
}

pub type JobMap = Arc<RwLock<HashMap<String, JobEntry>>>;

fn progress_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\[download\]\s+(\d+(?:\.\d+)?)%(?:.*?at\s+(\S+))?(?:.*?ETA\s+(\S+))?")
            .expect("valid regex")
    })
}

fn has_cookie_entries(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .map(|s| {
            s.lines()
                .any(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        })
        .unwrap_or(false)
}

fn resolve_cookies_path() -> Option<PathBuf> {
    if let Ok(path) = std::env::var("YTDLP_COOKIES_FILE") {
        let p = PathBuf::from(path);
        if p.is_file() && has_cookie_entries(&p) {
            return Some(p);
        }
    }
    let default_path = std::env::temp_dir().join("anylink").join("cookies.txt");
    if default_path.is_file() && has_cookie_entries(&default_path) {
        return Some(default_path);
    }
    let local_path = PathBuf::from("cookies.txt");
    if local_path.is_file() && has_cookie_entries(&local_path) {
        return Some(local_path);
    }
    None
}

pub fn validate_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("Please enter a valid http:// or https:// URL.".to_string());
    }
    if trimmed.contains(char::is_whitespace) {
        return Err("URL must not contain whitespace.".to_string());
    }
    Ok(trimmed.to_string())
}

async fn command_exists(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map(|s| s.success())
        .unwrap_or(false)
}

pub async fn check_health() -> HealthResponse {
    let (yt_dlp, ffmpeg, gallery_dl) = tokio::join!(
        command_exists("yt-dlp"),
        command_exists("ffmpeg"),
        command_exists("gallery-dl"),
    );
    let cookies_loaded = resolve_cookies_path().is_some();
    HealthResponse {
        ok: yt_dlp && ffmpeg,
        yt_dlp,
        ffmpeg,
        gallery_dl,
        cookies_loaded,
    }
}

pub async fn fetch_info(url: &str) -> Result<MediaInfo, String> {
    let clean_url = validate_url(url)?;
    let platform = Platform::detect(&clean_url);

    let cookies = resolve_cookies_path();

    // Try yt-dlp first (handles YouTube, IG Reels/Videos, FB, X, TikTok, Pinterest videos, etc.)
    let mut yt_args: Vec<String> = vec![
        "--dump-single-json".into(),
        "--no-warnings".into(),
        "--no-playlist".into(),
        "--skip-download".into(),
        "--js-runtimes".into(),
        "node".into(),
    ];
    if let Some(ref c) = cookies {
        yt_args.push("--cookies".into());
        yt_args.push(c.to_string_lossy().to_string());
    }
    yt_args.push(clean_url.clone());

    let yt_output = Command::new("yt-dlp")
        .args(&yt_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await;

    let mut yt_err = String::new();
    match yt_output {
        Ok(output) if output.status.success() => {
            if let Ok(json) = serde_json::from_slice::<Value>(&output.stdout) {
                return Ok(parse_yt_dlp_info(&clean_url, platform, &json));
            }
        }
        Ok(output) => {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if let Some(last) = stderr.lines().rfind(|l| !l.trim().is_empty()) {
                yt_err = last.to_string();
            }
        }
        Err(e) => {
            yt_err = format!("Failed to run yt-dlp: {e}");
        }
    }

    // Fallback to gallery-dl for static images / carousels (Pinterest pins, IG photos, etc.)
    let mut gdl_args: Vec<String> = vec!["--dump-json".into(), "--range".into(), "1".into()];
    if let Some(ref c) = cookies {
        gdl_args.push("--cookies".into());
        gdl_args.push(c.to_string_lossy().to_string());
    }
    gdl_args.push(clean_url.clone());

    if let Ok(gdl_output) = Command::new("gallery-dl")
        .args(&gdl_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
    {
        if gdl_output.status.success() {
            let stdout_str = String::from_utf8_lossy(&gdl_output.stdout);
            if let Some(info) = parse_gallery_dl_info(&clean_url, platform, &stdout_str) {
                return Ok(info);
            }
        } else if yt_err.is_empty() {
            let err_msg = String::from_utf8_lossy(&gdl_output.stderr);
            if let Some(last) = err_msg.lines().rfind(|l| !l.trim().is_empty()) {
                yt_err = last.to_string();
            }
        }
    }

    Err(if yt_err.is_empty() {
        "Could not extract media from this link. It may be private or unsupported.".to_string()
    } else {
        yt_err
    })
}

fn parse_yt_dlp_info(url: &str, platform: Platform, json: &Value) -> MediaInfo {
    let title = json["title"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("Untitled Media")
        .to_string();
    let thumbnail = json["thumbnail"].as_str().map(|s| s.to_string());
    let duration = json["duration"].as_f64();
    let uploader = json["uploader"]
        .as_str()
        .or_else(|| json["channel"].as_str())
        .map(|s| s.to_string());

    let mut heights: Vec<u64> = Vec::new();
    if let Some(formats) = json["formats"].as_array() {
        for fmt in formats {
            if let Some(h) = fmt["height"].as_u64() {
                if h >= 360 && !heights.contains(&h) {
                    heights.push(h);
                }
            }
        }
    }
    heights.sort_unstable_by(|a, b| b.cmp(a));

    let mut qualities = vec!["best".to_string()];
    for std_h in [2160, 1440, 1080, 720, 480] {
        if heights.iter().any(|&h| h >= std_h) {
            qualities.push(format!("{std_h}p"));
        }
    }

    MediaInfo {
        title,
        thumbnail,
        duration,
        uploader,
        platform,
        url: url.to_string(),
        qualities,
        has_video: true,
        has_image: false,
    }
}

fn parse_gallery_dl_info(url: &str, platform: Platform, stdout: &str) -> Option<MediaInfo> {
    let json: Value = serde_json::from_str(stdout).ok()?;
    let entries = json.as_array()?;
    let mut title = None;
    let mut thumbnail = None;
    let mut uploader = None;

    for entry in entries {
        if let Some(arr) = entry.as_array() {
            for item in arr {
                if let Some(obj) = item.as_object() {
                    if title.is_none() {
                        title = obj
                            .get("title")
                            .or_else(|| obj.get("description"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.chars().take(80).collect());
                    }
                    if uploader.is_none() {
                        uploader = obj
                            .get("username")
                            .or_else(|| obj.get("author"))
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string());
                    }
                } else if thumbnail.is_none() {
                    if let Some(s) = item.as_str() {
                        if s.starts_with("http") {
                            thumbnail = Some(s.to_string());
                        }
                    }
                }
            }
        }
    }

    Some(MediaInfo {
        title: title.unwrap_or_else(|| "Image Post".to_string()),
        thumbnail,
        duration: None,
        uploader,
        platform,
        url: url.to_string(),
        qualities: vec!["original".to_string()],
        has_video: false,
        has_image: true,
    })
}

async fn update_job(jobs: &JobMap, job_id: &str, status: JobStatus) {
    let mut map = jobs.write().await;
    if let Some(entry) = map.get_mut(job_id) {
        let event = status.to_event();
        entry.status = status;
        let _ = entry.tx.send(event);
    }
}

pub async fn run_download(job_id: String, req: DownloadRequest, jobs: JobMap, job_dir: PathBuf) {
    if let Err(e) = tokio::fs::create_dir_all(&job_dir).await {
        update_job(
            &jobs,
            &job_id,
            JobStatus::Error {
                message: format!("Failed to create temp directory: {e}"),
            },
        )
        .await;
        return;
    }

    let result = match req.kind {
        MediaKind::Image => run_gallery_dl(&job_id, &req.url, &jobs, &job_dir).await,
        MediaKind::Audio | MediaKind::Video => {
            run_yt_dlp(&job_id, &req, &jobs, &job_dir).await
        }
    };

    match result {
        Ok(file_path) => {
            let filename = file_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("download")
                .to_string();
            update_job(
                &jobs,
                &job_id,
                JobStatus::Ready {
                    filename,
                    file_path,
                },
            )
            .await;
        }
        Err(message) => {
            update_job(&jobs, &job_id, JobStatus::Error { message }).await;
        }
    }
}

async fn run_yt_dlp(
    job_id: &str,
    req: &DownloadRequest,
    jobs: &JobMap,
    job_dir: &Path,
) -> Result<PathBuf, String> {
    let output_template = job_dir.join("%(title).80B.%(ext)s");
    let output_template_str = output_template.to_string_lossy().to_string();

    let mut args: Vec<String> = vec![
        "--no-playlist".into(),
        "--newline".into(),
        "--progress".into(),
        "--no-warnings".into(),
        "--js-runtimes".into(),
        "node".into(),
        "-o".into(),
        output_template_str,
    ];

    if req.kind == MediaKind::Audio {
        args.extend([
            "-x".into(),
            "--audio-format".into(),
            "mp3".into(),
            "--audio-quality".into(),
            "0".into(),
        ]);
    } else {
        let format_selector = match req.quality.as_deref() {
            Some("2160p") => "bestvideo[height<=2160]+bestaudio/best[height<=2160]",
            Some("1440p") => "bestvideo[height<=1440]+bestaudio/best[height<=1440]",
            Some("1080p") => "bestvideo[height<=1080]+bestaudio/best[height<=1080]",
            Some("720p") => "bestvideo[height<=720]+bestaudio/best[height<=720]",
            Some("480p") => "bestvideo[height<=480]+bestaudio/best[height<=480]",
            _ => "bestvideo+bestaudio/best",
        };
        args.extend([
            "-f".into(),
            format_selector.into(),
            "--merge-output-format".into(),
            "mp4".into(),
        ]);
    }

    if let Some(c) = resolve_cookies_path() {
        args.push("--cookies".into());
        args.push(c.to_string_lossy().to_string());
    }

    args.push(req.url.clone());

    let mut child = Command::new("yt-dlp")
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start yt-dlp: {e}"))?;

    let stdout = child.stdout.take().ok_or("Failed to capture stdout")?;
    let stderr = child.stderr.take().ok_or("Failed to capture stderr")?;

    let mut stdout_reader = BufReader::new(stdout).lines();
    let mut stderr_reader = BufReader::new(stderr).lines();
    let mut last_err = String::new();

    let re = progress_regex();

    loop {
        tokio::select! {
            line = stdout_reader.next_line() => {
                match line {
                    Ok(Some(text)) => {
                        if let Some(caps) = re.captures(&text) {
                            let progress = caps.get(1)
                                .and_then(|m| m.as_str().parse::<f32>().ok())
                                .unwrap_or(0.0);
                            let speed = caps.get(2).map(|m| m.as_str().to_string());
                            let eta = caps.get(3).map(|m| m.as_str().to_string());
                            update_job(jobs, job_id, JobStatus::Downloading { progress, speed, eta }).await;
                        } else if text.contains("[Merger]") || text.contains("[ExtractAudio]") {
                            update_job(jobs, job_id, JobStatus::Processing).await;
                        }
                    }
                    Ok(None) => break,
                    Err(_) => break,
                }
            }
            err_line = stderr_reader.next_line() => {
                if let Ok(Some(text)) = err_line {
                    if !text.trim().is_empty() {
                        last_err = text;
                    }
                }
            }
        }
    }

    let status = child
        .wait()
        .await
        .map_err(|e| format!("yt-dlp process error: {e}"))?;

    if !status.success() {
        return Err(if last_err.is_empty() {
            "Download failed.".to_string()
        } else {
            last_err
        });
    }

    find_downloaded_file(job_dir).await
}

async fn run_gallery_dl(
    job_id: &str,
    url: &str,
    jobs: &JobMap,
    job_dir: &Path,
) -> Result<PathBuf, String> {
    update_job(
        jobs,
        job_id,
        JobStatus::Downloading {
            progress: 25.0,
            speed: None,
            eta: None,
        },
    )
    .await;

    let mut gdl_args: Vec<String> = vec!["-D".into(), job_dir.to_string_lossy().to_string()];
    if let Some(c) = resolve_cookies_path() {
        gdl_args.push("--cookies".into());
        gdl_args.push(c.to_string_lossy().to_string());
    }
    gdl_args.push(url.to_string());

    let output = Command::new("gallery-dl")
        .args(&gdl_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| format!("Could not start gallery-dl: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        return Err(if err.trim().is_empty() {
            "Image download failed.".to_string()
        } else {
            err.lines().last().unwrap_or("Image download failed").to_string()
        });
    }

    find_downloaded_file(job_dir).await
}

async fn find_downloaded_file(job_dir: &Path) -> Result<PathBuf, String> {
    let mut entries = tokio::fs::read_dir(job_dir)
        .await
        .map_err(|e| format!("Failed to read output directory: {e}"))?;

    let mut files = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path.is_file() {
            files.push(path);
        }
    }

    files.into_iter().next().ok_or_else(|| {
        "Download completed, but no output file was produced.".to_string()
    })
}
