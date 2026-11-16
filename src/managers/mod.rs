pub mod agents;
pub mod git;
pub mod profiles;
pub mod projects;
pub mod prompts;
pub mod pty;
pub mod skills;
pub mod tasks;

use std::fs;
use std::net::{IpAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};

pub fn aqro_home() -> PathBuf {
    let dir = dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".aqro");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn sanitize_slug(raw: &str) -> String {
    let slug: String = raw
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = slug.trim_matches(['-', '_']).to_string();
    if trimmed.is_empty() {
        "item".to_string()
    } else {
        trimmed
    }
}

/// Atomic temp-file + rename persistence to prevent JSON corruption on crash/power loss
pub fn atomic_write(path: &Path, content: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, content).map_err(|e| format!("Failed writing temp file: {e}"))?;
    if let Err(e) = fs::rename(&tmp, path) {
        // Fallback if target is locked momentarily on Windows
        let res = fs::write(path, content).map_err(|we| format!("Rename ({e}) & write ({we}) failed"));
        let _ = fs::remove_file(&tmp);
        return res;
    }
    Ok(())
}

/// Preserves corrupted config files as `.corrupt.bak` before re-seeding defaults
pub fn backup_corrupt_file(path: &Path) {
    if path.exists() {
        let bak = path.with_extension("json.corrupt.bak");
        let _ = fs::copy(path, bak);
    }
}

/// Resolves trusted Windows System32 executables to prevent CWD/PATH binary hijacking
#[cfg(target_os = "windows")]
pub fn system32_exe(name: &str) -> String {
    let sys_root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let full = if name.eq_ignore_ascii_case("powershell.exe") {
        sys_root
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe")
    } else {
        sys_root.join("System32").join(name)
    };
    if full.is_file() {
        full.to_string_lossy().to_string()
    } else {
        name.to_string()
    }
}

#[cfg(not(target_os = "windows"))]
pub fn system32_exe(name: &str) -> String {
    name.to_string()
}

/// Strict SSRF Validator: Enforces `https://` only and blocks loopback, link-local, RFC1918 private, and metadata IPs
pub fn validate_public_https_url(raw_url: &str) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if !trimmed.starts_with("https://") {
        return Err("Security policy: Only https:// skill URLs are permitted".to_string());
    }

    let after_scheme = &trimmed["https://".len()..];
    let authority = after_scheme.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("Invalid URL host".to_string());
    }

    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        // IPv6 literal
        let (h, rest) = stripped
            .split_once(']')
            .ok_or_else(|| "Invalid IPv6 host".to_string())?;
        let p = rest
            .strip_prefix(':')
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(443);
        (h, p)
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        let p = p_str
            .parse::<u16>()
            .map_err(|_| "Invalid URL port".to_string())?;
        (h, p)
    } else {
        (authority, 443)
    };

    let lower_host = host.to_lowercase();
    if lower_host == "localhost"
        || lower_host.ends_with(".localhost")
        || lower_host.ends_with(".local")
        || lower_host.ends_with(".internal")
    {
        return Err("Blocked internal/loopback hostname (SSRF protection)".to_string());
    }

    // If host parses directly as an IP, validate immediately before any DNS lookup
    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_non_public_ip(ip) {
            return Err(format!("Blocked non-public IP {ip} (SSRF protection)"));
        }
        return Ok(trimmed.to_string());
    }

    let addrs: Vec<_> = (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS resolution failed for '{host}': {e}"))?
        .collect();

    if addrs.is_empty() {
        return Err("Host resolved to zero addresses".to_string());
    }

    for sock in addrs {
        if is_non_public_ip(sock.ip()) {
            return Err(format!(
                "Blocked host resolving to private/internal IP {} (SSRF protection)",
                sock.ip()
            ));
        }
    }

    Ok(trimmed.to_string())
}

pub fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let oct = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || oct[0] == 0
                || (oct[0] == 100 && (oct[1] & 0b1100_0000) == 0b0100_0000) // CGNAT 100.64.0.0/10
                || (oct[0] == 169 && oct[1] == 254) // Cloud metadata 169.254.169.254
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00 // Unique local fc00::/7
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // Link-local fe80::/10
                || v6.to_ipv4_mapped().map(IpAddr::V4).map(is_non_public_ip).unwrap_or(false)
        }
    }
}

#[cfg(target_os = "windows")]
pub fn apply_no_window(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(target_os = "windows"))]
pub fn apply_no_window(_cmd: &mut std::process::Command) {}
