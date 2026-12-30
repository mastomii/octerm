//! Blocking release checks and downloads. Opening a package is a separate, user-initiated step.

use ring::digest::{Context, SHA256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

#[derive(Clone, Debug)]
#[cfg_attr(test, derive(Default))]
pub struct Release {
    pub version: String,
    name: String,
    size: u64,
    sha256: String,
}

#[derive(Clone, Debug)]
pub struct Package {
    path: PathBuf,
    release: Release,
}

fn portable() -> bool {
    cfg!(windows) && std::env::current_exe().ok().is_some_and(|exe| exe.with_file_name("data").is_dir())
}

pub fn install_label() -> &'static str {
    if cfg!(windows) && !portable() {
        "Install"
    } else if cfg!(target_os = "macos") {
        "Open installer"
    } else {
        "Open archive"
    }
}

fn asset_name(version: &str) -> Result<String, String> {
    let suffix = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") if portable() => "windows-x64-portable.zip",
        ("windows", "x86_64") => "setup.exe",
        ("macos", "aarch64" | "x86_64") => "macos-universal.dmg",
        ("linux", "x86_64") => "linux-x86_64.tar.gz",
        ("linux", "aarch64") => "linux-aarch64.tar.gz",
        _ => return Err("No Octerm package for this platform.".into()),
    };
    Ok(format!("octerm-{version}-{suffix}"))
}

fn version(s: &str) -> Option<[u64; 3]> {
    let mut parts = s.split('.');
    let mut result = [0; 3];
    for n in &mut result {
        let part = parts.next()?;
        *n = part.parse().ok()?;
        if part != n.to_string() {
            return None;
        }
    }
    parts.next().is_none().then_some(result)
}

fn parse_release(data: &serde_json::Value, current: &str) -> Result<Option<Release>, String> {
    if data["draft"] != false || data["prerelease"] != false {
        return Err("Expected a published stable release.".into());
    }
    let tag = data["tag_name"].as_str().and_then(|s| s.strip_prefix('v')).ok_or("Invalid release tag.")?;
    if version(tag).ok_or("Invalid release version.")? <= version(current).ok_or("Invalid installed version.")? {
        return Ok(None);
    }
    let name = asset_name(tag)?;
    let asset = data["assets"].as_array().and_then(|assets| assets.iter().find(|a| a["name"] == name))
        .ok_or("The release has no package for this installation.")?;
    let size = asset["size"].as_u64().filter(|n| (1..=512 * 1024 * 1024).contains(n)).ok_or("Invalid update size.")?;
    let digest = asset["digest"].as_str().and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())).ok_or("Missing or invalid update checksum.")?;
    Ok(Some(Release { version: tag.into(), name, size, sha256: digest.to_ascii_lowercase() }))
}

fn get(url: &str, seconds: u64) -> Result<ureq::Body, String> {
    let response = crate::sync::api::agent().get(url).config().https_only(true)
        .timeout_global(Some(Duration::from_secs(seconds))).build().call().map_err(|e| e.to_string())?;
    if response.status() != 200 {
        return Err(format!("GitHub returned HTTP {}.", response.status().as_u16()));
    }
    Ok(response.into_body())
}

pub fn check() -> Result<Option<Release>, String> {
    let mut body = get("https://api.github.com/repos/mastomii/octerm/releases/latest", 30)?;
    let data = body.with_config().limit(1024 * 1024).read_json().map_err(|e| e.to_string())?;
    parse_release(&data, env!("CARGO_PKG_VERSION"))
}

fn copy_verified(release: &Release, mut source: impl Read, mut dest: impl Write, progress: impl Fn(u64, u64)) -> Result<(), String> {
    let mut hash = Context::new(&SHA256);
    let mut buf = [0u8; 64 * 1024];
    let mut done = 0;
    loop {
        let n = source.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        done += n as u64;
        if done > release.size {
            return Err("Update exceeds the published size.".into());
        }
        hash.update(&buf[..n]);
        dest.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        progress(done, release.size);
    }
    let digest: String = hash.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
    if done != release.size || digest != release.sha256 {
        return Err("Update verification failed. Download the package again.".into());
    }
    Ok(())
}

impl Package {
    fn verify(&self) -> Result<(), String> {
        let file = File::open(&self.path).map_err(|e| e.to_string())?;
        copy_verified(&self.release, file, std::io::sink(), |_, _| {})
    }
}

pub fn download(release: &Release, progress: impl Fn(u64, u64)) -> Result<Package, String> {
    let dir = crate::store::data_dir().join("updates");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let package = Package { path: dir.join(&release.name), release: release.clone() };
    if package.verify().is_ok() {
        return Ok(package);
    }
    // Construct the URL from the validated tag and known artifact name, never from a supplied URL.
    let url = format!("https://github.com/mastomii/octerm/releases/download/v{}/{}", release.version, release.name);
    let body = get(&url, 900)?;
    let tmp = dir.join(format!("{:032x}.part", rand::random::<u128>()));
    let file = File::create_new(&tmp).map_err(|e| e.to_string())?;
    let result = copy_verified(release, body.into_reader(), file, progress)
        .and_then(|_| fs::rename(&tmp, &package.path).map_err(|e| e.to_string()));
    if let Err(e) = result {
        let _ = fs::remove_file(tmp);
        return Err(e);
    }
    Ok(package)
}

pub fn install(package: &Package) -> Result<(), String> {
    package.verify()?;
    let mut cmd = if cfg!(windows) && package.release.name.ends_with("-setup.exe") {
        Command::new(&package.path)
    } else {
        let mut open = Command::new(if cfg!(windows) { "explorer.exe" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
        open.arg(&package.path);
        open
    };
    cmd.spawn().map(|_| ()).map_err(|e| format!("Could not open the update: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_accepts_only_new_stable_matching_packages() {
        let asset = serde_json::json!({"name": asset_name("0.10.0").unwrap(), "size": 3,
            "digest": format!("sha256:{}", crate::sync::crypto::sha256_hex(b"abc"))});
        let mut data = serde_json::json!({"tag_name":"v0.10.0","draft":false,"prerelease":false,"assets":[asset]});
        let release = parse_release(&data, "0.9.9").unwrap().unwrap();
        assert_eq!(release.version, "0.10.0");
        assert!(parse_release(&data, "0.10.0").unwrap().is_none());
        assert!(parse_release(&data, "1.0.0").unwrap().is_none());
        for bad in [b"ab".as_slice(), b"abcd", b"xyz"] {
            assert!(copy_verified(&release, bad, std::io::sink(), |_, _| {}).is_err());
        }
        let mut result = Vec::new();
        copy_verified(&release, &b"abc"[..], &mut result, |done, total| assert_eq!((done, total), (3, 3))).unwrap();
        assert_eq!(result, b"abc");
        for tag in ["v0.10.0-beta", "v0.10", "v0.10.0/other", "v+1.0.0"] {
            assert!(version(&tag[1..]).is_none());
        }
        data["prerelease"] = true.into();
        assert!(parse_release(&data, "0.2.0").is_err());
        data["prerelease"] = false.into();
        data["assets"][0]["digest"] = "sha256:bad".into();
        assert!(parse_release(&data, "0.2.0").is_err());
        data["assets"][0]["name"] = "other.exe".into();
        assert!(parse_release(&data, "0.2.0").is_err());
    }
}
