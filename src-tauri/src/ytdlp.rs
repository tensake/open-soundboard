//! Manages `yt-dlp` and `ffmpeg` binaries, URL metadata probing, and audio downloading.

use crate::config::tab::{ALLOWED_FILE_EXT, unique_dest_path};
use crate::types::{
    Alert, AlertEvent, AlertKind, UrlDownloadItem, UrlEntry, UrlProbeResult, YtdlpProgress,
    YtdlpProgressEvent,
};
use parking_lot::RwLock;
use serde_json::Value;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use tauri_specta::Event;
use yt_dlp::client::deps::LibraryInstaller;
use yt_dlp::utils::find_executable;

fn command_ok(program: &str, arg: &str) -> bool {
    new_command(Path::new(program))
        .arg(arg)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[derive(Clone, Debug)]
struct Binaries {
    ytdlp: PathBuf,
    ffmpeg: PathBuf,
    js_runtime: Option<&'static str>,
}

pub struct YtDlpManager {
    bin_dir: PathBuf,
    downloads_dir: PathBuf,
    bins: RwLock<Option<Binaries>>,
}

impl YtDlpManager {
    pub fn new(local_data_dir: &Path) -> Self {
        Self {
            bin_dir: local_data_dir.join("bin"),
            downloads_dir: local_data_dir.join("downloads"),
            bins: RwLock::new(None),
        }
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.downloads_dir.clone()
    }

    pub fn start_init(self: &Arc<Self>, app: tauri::AppHandle) {
        let manager = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let installer = LibraryInstaller::new(manager.bin_dir.clone());
            let result = async {
                let ytdlp = manager
                    .resolve_binary(&app, "yt-dlp", "--version", &installer, true)
                    .await?;
                let ffmpeg = manager
                    .resolve_binary(&app, "ffmpeg", "-version", &installer, false)
                    .await?;
                let js_runtime = ["deno", "node", "bun"]
                    .into_iter()
                    .find(|rt| command_ok(rt, "--version"));
                if let Some(rt) = js_runtime {
                    log::info!("Using JS runtime for yt-dlp: {rt}");
                }
                Ok::<_, String>(Binaries {
                    ytdlp,
                    ffmpeg,
                    js_runtime,
                })
            }
            .await;

            match result {
                Ok(bins) => {
                    *manager.bins.write() = Some(bins);
                    log::info!("yt-dlp and ffmpeg are ready");
                }
                Err(err) => {
                    log::error!("Failed to initialize yt-dlp/ffmpeg: {err}");
                    let _ = AlertEvent(Alert {
                        kind: AlertKind::Error,
                        title: "yt-dlp setup failed".into(),
                        message: err,
                    })
                    .emit(&app);
                }
            }
        });
    }

    async fn resolve_binary(
        &self,
        app: &tauri::AppHandle,
        name: &str,
        version_arg: &str,
        installer: &LibraryInstaller,
        update_managed: bool,
    ) -> Result<PathBuf, String> {
        if command_ok(name, version_arg) {
            log::info!("Using system {name} from PATH");
            return Ok(PathBuf::from(name));
        }

        let managed = self.bin_dir.join(find_executable(name));
        if managed.is_file() {
            if update_managed {
                log::info!(
                    "Checking updates for managed yt-dlp at {}",
                    managed.display()
                );
                let out = new_command(&managed)
                    .arg("--update")
                    .output()
                    .map_err(|e| format!("Failed to update yt-dlp: {e}"))?;
                if !out.status.success() {
                    let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
                    log::warn!("yt-dlp update check failed: {msg}");
                    let _ = AlertEvent(Alert {
                        kind: AlertKind::Error,
                        title: "yt-dlp update failed".into(),
                        message: msg,
                    })
                    .emit(app);
                }
            }
            return Ok(managed);
        }

        log::info!("Installing managed {name} into {}", self.bin_dir.display());
        match name {
            "yt-dlp" => installer.install_youtube(None).await,
            _ => installer.install_ffmpeg(None).await,
        }
        .map_err(|e| format!("Failed to install {name}: {e}"))
    }

    fn require_binaries(&self) -> Result<Binaries, String> {
        self.bins.read().clone().ok_or_else(|| {
            "yt-dlp is still initializing. Please try again in a moment.".to_string()
        })
    }

    pub fn probe_url(&self, raw_url: &str) -> Result<UrlProbeResult, String> {
        let url = validate_url(raw_url)?;
        let bins = self.require_binaries()?;

        let mut probe_cmd = new_command(&bins.ytdlp);
        probe_cmd.args(["--dump-single-json", "--flat-playlist", "--no-warnings"]);
        if let Some(rt) = bins.js_runtime {
            probe_cmd.args(["--js-runtimes", rt]);
        }
        let output = probe_cmd
            .arg("--")
            .arg(&url)
            .output()
            .map_err(|e| format!("Failed to run yt-dlp: {e}"))?;

        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            let msg = err.trim();
            return Err(if msg.is_empty() {
                "This URL is not supported by yt-dlp.".into()
            } else {
                msg.to_string()
            });
        }

        let info: Value = serde_json::from_slice(&output.stdout)
            .map_err(|e| format!("Failed to parse yt-dlp metadata: {e}"))?;

        let is_playlist = info.get("_type").and_then(|v| v.as_str()) == Some("playlist");
        let root_title = info
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Untitled")
            .to_string();

        if is_playlist {
            let entries = info
                .get("entries")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|e| {
                            let raw_entry_url = e
                                .get("url")
                                .or_else(|| e.get("webpage_url"))
                                .and_then(|v| v.as_str())?;
                            let entry_url = if raw_entry_url.starts_with("http://")
                                || raw_entry_url.starts_with("https://")
                            {
                                raw_entry_url.to_string()
                            } else if e.get("ie_key").and_then(|v| v.as_str()) == Some("Youtube") {
                                format!("https://www.youtube.com/watch?v={raw_entry_url}")
                            } else {
                                return None;
                            };
                            let title = e
                                .get("title")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Untitled")
                                .to_string();
                            Some(UrlEntry {
                                url: entry_url,
                                filename: sanitize_stem(&title),
                                title,
                                duration: duration_ms(e),
                                ext: None,
                                acodec: None,
                                filesize: 0,
                                will_convert: false,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();

            return Ok(UrlProbeResult {
                is_playlist: true,
                title: root_title,
                entries,
            });
        }

        let (ext, acodec, filesize) = match info.get("formats").and_then(|v| v.as_array()) {
            None => format_fields(&info),
            Some(formats) => formats
                .iter()
                .filter(|f| f.get("acodec").and_then(|v| v.as_str()).unwrap_or("none") != "none")
                .max_by_key(|f| {
                    let vcodec = f.get("vcodec").and_then(|v| v.as_str()).unwrap_or("none");
                    let ext = f.get("ext").and_then(|v| v.as_str());
                    let acodec = f.get("acodec").and_then(|v| v.as_str());
                    let abr = f
                        .get("abr")
                        .or_else(|| f.get("tbr"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0) as u64;
                    (
                        u8::from(vcodec == "none"),
                        u8::from(is_native_pair(ext, acodec)),
                        abr,
                    )
                })
                .map(format_fields)
                .unwrap_or((None, None, 0)),
        };

        let will_convert = !is_native_pair(ext.as_deref(), acodec.as_deref());
        let final_ext = if will_convert {
            "mp3"
        } else {
            ext.as_deref().unwrap_or("m4a")
        };

        let entry = UrlEntry {
            url: info
                .get("webpage_url")
                .and_then(|v| v.as_str())
                .unwrap_or(&url)
                .to_string(),
            filename: format!("{}.{}", sanitize_stem(&root_title), final_ext),
            title: root_title.clone(),
            duration: duration_ms(&info),
            ext,
            acodec,
            filesize,
            will_convert,
        };

        Ok(UrlProbeResult {
            is_playlist: false,
            title: root_title,
            entries: vec![entry],
        })
    }

    pub fn download_items(
        &self,
        app: &tauri::AppHandle,
        dest_dir: &Path,
        items: &[UrlDownloadItem],
    ) -> Result<Vec<String>, String> {
        let bins = self.require_binaries()?;
        fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;

        let total = items.len() as u32;
        let mut saved = Vec::new();
        let ffmpeg_loc = bins.ffmpeg.parent().filter(|p| !p.as_os_str().is_empty());

        for (i, item) in items.iter().enumerate() {
            let url = validate_url(&item.url)?;
            let current = (i + 1) as u32;

            if item.start_secs.is_some() || item.end_secs.is_some() {
                let start = item.start_secs.unwrap_or(0.0).max(0.0);
                if let Some(end) = item.end_secs
                    && end <= start
                {
                    return Err("Trim end time must be greater than start time.".into());
                }
            }

            // Stage each download in a hidden temp folder on the same filesystem so we never
            // skip existing files or flash partial/untrimmed files in the sounds list.
            let tmp_dir = dest_dir.join(format!(".ytdlp_{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;
            let template = tmp_dir.join("%(title).100s.%(ext)s");

            let item_result = (|| -> Result<PathBuf, String> {
                emit_progress(app, &url, current, total, &item.title, 0.0, "Downloading");

                let mut cmd = new_command(&bins.ytdlp);
                cmd.env("PYTHONUTF8", "1")
                    .args([
                        "--no-playlist",
                        "--no-simulate",
                        "--newline",
                        "--progress",
                        "-f",
                        "bestaudio[ext=m4a]/bestaudio[ext=mp3]/bestaudio[ext=flac]/bestaudio[ext=wav]/bestaudio[ext=ogg]/bestaudio",
                        "--print",
                        "after_move:%(filepath)s|%(acodec)s",
                        "-o",
                    ])
                    .arg(&template);

                if let Some(rt) = bins.js_runtime {
                    cmd.args(["--js-runtimes", rt]);
                }

                if let Some(dir) = ffmpeg_loc {
                    cmd.arg("--ffmpeg-location").arg(dir);
                }

                cmd.arg("--")
                    .arg(&url)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped());

                let mut child = cmd
                    .spawn()
                    .map_err(|e| format!("Failed to start yt-dlp: {e}"))?;

                let stdout = child.stdout.take().ok_or("Missing yt-dlp stdout")?;
                let stderr = child.stderr.take();
                let stderr_handle = std::thread::spawn(move || {
                    let mut buf = String::new();
                    if let Some(err) = stderr {
                        for line in BufReader::new(err).lines().map_while(Result::ok) {
                            buf.push_str(&line);
                            buf.push('\n');
                        }
                    }
                    buf
                });

                let mut printed: Option<(PathBuf, String)> = None;
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Some(rest) = line.strip_prefix("[download]")
                        && let Some(pct_str) = rest.split('%').next()
                        && let Ok(pct) = pct_str.trim().parse::<f32>()
                    {
                        emit_progress(
                            app,
                            &url,
                            current,
                            total,
                            &item.title,
                            pct.clamp(0.0, 100.0),
                            "Downloading",
                        );
                    } else if let Some((path, codec)) = line.rsplit_once('|') {
                        let p = PathBuf::from(path.trim());
                        if p.is_file() {
                            printed = Some((p, codec.trim().to_string()));
                        }
                    }
                }

                let status = child
                    .wait()
                    .map_err(|e| format!("Failed waiting for yt-dlp: {e}"))?;
                let stderr_text = stderr_handle.join().unwrap_or_default();

                if !status.success() {
                    return Err(format!(
                        "Failed to download '{}': {}",
                        item.title,
                        stderr_text.trim()
                    ));
                }

                let (downloaded_path, acodec) = printed.ok_or_else(|| {
                    format!("yt-dlp did not produce an output file for '{}'", item.title)
                })?;
                let ext = downloaded_path.extension().and_then(|e| e.to_str());
                let is_native = is_native_pair(ext, Some(acodec.as_str()));
                let wants_trim = item.start_secs.is_some() || item.end_secs.is_some();

                let (processed, final_name) = if is_native && !wants_trim {
                    let name = downloaded_path
                        .file_name()
                        .ok_or("Missing output filename")?
                        .to_os_string();
                    (downloaded_path, name)
                } else {
                    let status_label = if !is_native && wants_trim {
                        "Trimming & converting to MP3"
                    } else if !is_native {
                        "Converting to MP3"
                    } else {
                        "Trimming audio"
                    };
                    emit_progress(app, &url, current, total, &item.title, 100.0, status_label);

                    let (out_path, name) = if is_native {
                        let orig = downloaded_path
                            .file_name()
                            .ok_or("Missing output filename")?
                            .to_os_string();
                        (
                            tmp_dir.join(format!("trim_{}", orig.to_string_lossy())),
                            orig,
                        )
                    } else {
                        let mp3 = downloaded_path.with_extension("mp3");
                        let name = mp3
                            .file_name()
                            .ok_or("Missing output filename")?
                            .to_os_string();
                        (mp3, name)
                    };

                    let mut ff = new_command(&bins.ffmpeg);
                    ff.args(["-y", "-i"]).arg(&downloaded_path).arg("-vn");
                    if let Some(start) = item.start_secs {
                        ff.arg("-ss").arg(format!("{:.2}", start.max(0.0)));
                    }
                    if let Some(end) = item.end_secs {
                        ff.arg("-to").arg(format!("{end:.2}"));
                    }
                    if is_native {
                        ff.args(["-c:a", "copy"]);
                    } else {
                        ff.args(["-codec:a", "libmp3lame", "-q:a", "2"]);
                    }
                    let conv = ff
                        .arg(&out_path)
                        .output()
                        .map_err(|e| format!("Failed to run ffmpeg: {e}"))?;
                    if !conv.status.success() {
                        let stderr = String::from_utf8_lossy(&conv.stderr);
                        return Err(format!("ffmpeg failed: {}", stderr.trim()));
                    }
                    (out_path, name)
                };

                let final_path = unique_dest_path(dest_dir, &final_name);
                fs::rename(&processed, &final_path).map_err(|e| e.to_string())?;
                Ok(final_path)
            })();

            let _ = fs::remove_dir_all(&tmp_dir);
            saved.push(item_result?.to_string_lossy().into_owned());
        }

        Ok(saved)
    }
}

fn is_native_pair(ext: Option<&str>, acodec: Option<&str>) -> bool {
    let ext_ok = ext
        .map(|e| ALLOWED_FILE_EXT.contains(&e.to_lowercase().as_str()))
        .unwrap_or(false);

    // symphonia 0.6 has no Opus decoder
    let codec_ok = acodec
        .map(|raw| {
            let c = raw.to_lowercase();
            c.starts_with("mp4a")
                || c == "aac"
                || c.starts_with("mp3")
                || c == "flac"
                || c == "vorbis"
                || c.starts_with("pcm")
        })
        .unwrap_or(false);

    ext_ok && codec_ok
}

/// Helper to create new command that will show no terminal on windows
fn new_command(program: &Path) -> Command {
    #[cfg_attr(not(target_os = "windows"), allow(unused_mut))]
    let mut cmd = Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd
}

fn emit_progress(
    app: &tauri::AppHandle,
    url: &str,
    current: u32,
    total: u32,
    title: &str,
    percent: f32,
    status: &str,
) {
    let _ = YtdlpProgressEvent(YtdlpProgress {
        url: url.to_string(),
        current,
        total,
        title: title.to_string(),
        percent,
        status: status.to_string(),
    })
    .emit(app);
}

fn duration_ms(info: &Value) -> u64 {
    info.get("duration")
        .and_then(|v| v.as_f64())
        .map(|d| (d * 1000.0) as u64)
        .unwrap_or(0)
}

fn format_fields(info: &Value) -> (Option<String>, Option<String>, u64) {
    let ext = info.get("ext").and_then(|v| v.as_str()).map(str::to_string);
    let acodec = info
        .get("acodec")
        .and_then(|v| v.as_str())
        .map(str::to_string);
    let size = info
        .get("filesize")
        .or_else(|| info.get("filesize_approx"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    (ext, acodec, size)
}

fn sanitize_stem(title: &str) -> String {
    let out: String = title
        .chars()
        .map(|ch| {
            if matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || ch.is_control()
            {
                '_'
            } else {
                ch
            }
        })
        .collect();
    let trimmed = out.trim().trim_matches('.');
    if trimmed.is_empty() {
        "sound".to_string()
    } else {
        trimmed.chars().take(100).collect()
    }
}

fn validate_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err("URL must start with http:// or https://".into());
    }
    Ok(trimmed.to_string())
}
