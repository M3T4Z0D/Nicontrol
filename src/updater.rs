use crate::hardware::notify;
use crate::i18n::{load_lang, strings};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_PAGE_URL: &str = "https://github.com/M3T4Z0D/Nicontrol/releases/latest";
const LATEST_API_URL: &str = "https://api.github.com/repos/M3T4Z0D/Nicontrol/releases/latest";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub latest_version: String,
    pub release_url: String,
}

pub fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let clean = s.trim().trim_start_matches(['v', 'V']);
    let core = clean.split('-').next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

pub fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let pattern = format!("\"{key}\"");
    let pos = json.find(&pattern)?;
    let rest = &json[pos + pattern.len()..];
    let colon = rest.find(':')?;
    let after_colon = rest[colon + 1..].trim_start();
    let after_quote = after_colon.strip_prefix('"')?;
    let end = after_quote.find('"')?;
    Some(after_quote[..end].to_string())
}

pub fn check_for_update() -> Option<UpdateInfo> {
    let output = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "5",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: Nicontrol",
            LATEST_API_URL,
        ])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let body = String::from_utf8_lossy(&output.stdout);
    let tag = extract_json_string(&body, "tag_name")?;
    if !is_newer(&tag, CURRENT_VERSION) {
        return None;
    }

    let url = extract_json_string(&body, "html_url")
        .unwrap_or_else(|| RELEASES_PAGE_URL.to_string());

    Some(UpdateInfo {
        latest_version: tag,
        release_url: url,
    })
}

pub fn open_url(url: &str) {
    #[cfg(target_os = "linux")]
    let _ = Command::new("xdg-open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let _ = Command::new("cmd").args(["/C", "start", url]).spawn();
}

#[cfg(target_os = "linux")]
fn ask_update_permission(prompt: &str) -> Option<bool> {
    if let Ok(status) = Command::new("kdialog")
        .args(["--title", "Nicontrol", "--yesno", prompt])
        .status()
    {
        return Some(status.success());
    }
    if let Ok(status) = Command::new("zenity")
        .args(["--question", "--title=Nicontrol", &format!("--text={prompt}")])
        .status()
    {
        return Some(status.success());
    }
    None
}

#[cfg(target_os = "linux")]
fn find_extracted_binary(dir: &Path) -> Option<PathBuf> {
    let direct = dir.join("nicontrol");
    if direct.is_file() {
        return Some(direct);
    }
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let candidate = p.join("nicontrol");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn download_and_replace_binary(tag: &str, exe_path: &Path) -> Result<(), String> {
    let tmp_dir = std::env::temp_dir().join(format!("nicontrol-upd-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;

    let zip_path = tmp_dir.join("nicontrol.zip");
    let url = format!(
        "https://github.com/M3T4Z0D/Nicontrol/releases/download/{tag}/nicontrol-{tag}-linux-x86_64.zip"
    );

    let dl = Command::new("curl")
        .args(["-fsSL", "--max-time", "30", "-o"])
        .arg(&zip_path)
        .arg(&url)
        .status()
        .map_err(|e| e.to_string())?;
    if !dl.success() {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err("curl download failed".to_string());
    }

    let extracted = Command::new("unzip")
        .arg("-o")
        .arg(&zip_path)
        .arg("-d")
        .arg(&tmp_dir)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
        || Command::new("python3")
            .args(["-m", "zipfile", "-e"])
            .arg(&zip_path)
            .arg(&tmp_dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

    if !extracted {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err("zip extraction failed".to_string());
    }

    let Some(new_bin) = find_extracted_binary(&tmp_dir) else {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err("nicontrol binary not found in archive".to_string());
    };

    if exe_path.starts_with("/usr") {
        let st = Command::new("pkexec")
            .args(["install", "-m", "755"])
            .arg(&new_bin)
            .arg(exe_path)
            .status()
            .map_err(|e| e.to_string())?;
        let _ = fs::remove_dir_all(&tmp_dir);
        if !st.success() {
            return Err("pkexec install failed or cancelled".to_string());
        }
    } else {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::remove_file(exe_path);
        fs::copy(&new_bin, exe_path).map_err(|e| e.to_string())?;
        let _ = fs::set_permissions(exe_path, fs::Permissions::from_mode(0o755));
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    Ok(())
}

pub fn prompt_and_install_update(upd: UpdateInfo, exe_path: PathBuf, tray_pid_file: PathBuf) {
    #[cfg(target_os = "linux")]
    {
        let s = strings(load_lang());
        let prompt = format!(
            "{} {}? (v{} -> {})",
            s.update_confirm_body, upd.latest_version, CURRENT_VERSION, upd.latest_version
        );
        match ask_update_permission(&prompt) {
            Some(true) => {
                if let Err(e) = download_and_replace_binary(&upd.latest_version, &exe_path) {
                    eprintln!("Nicontrol update error: {e}");
                    notify("Nicontrol", s.update_failed);
                    open_url(&upd.release_url);
                    return;
                }
                notify("Nicontrol", s.update_success);
                let _ = fs::remove_file(&tray_pid_file);
                let _ = Command::new(&exe_path).arg("--tray").spawn();
                std::process::exit(0);
            }
            Some(false) => {}
            None => open_url(&upd.release_url),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (exe_path, tray_pid_file);
        open_url(&upd.release_url);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison() {
        assert!(is_newer("v0.3.0", "0.2.0"));
        assert!(is_newer("0.2.1", "0.2.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("v0.2.0", "0.2.0"));
        assert!(!is_newer("v0.1.9", "0.2.0"));
    }

    #[test]
    fn json_field_extraction() {
        let sample = r#"{"url":"https://api.github.com","tag_name":"v0.3.0","html_url":"https://github.com/M3T4Z0D/Nicontrol/releases/tag/v0.3.0"}"#;
        assert_eq!(
            extract_json_string(sample, "tag_name").as_deref(),
            Some("v0.3.0")
        );
        assert_eq!(
            extract_json_string(sample, "html_url").as_deref(),
            Some("https://github.com/M3T4Z0D/Nicontrol/releases/tag/v0.3.0")
        );
    }
}
