pub mod agents;
pub mod audit;
pub mod git;
pub mod policy;
pub mod profiles;
pub mod projects;
pub mod prompts;
pub mod pty;
pub mod session_store;
pub mod skills;
pub mod tasks;

use std::fs;
use std::io::Write;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};

pub fn aqro_home() -> PathBuf {
    // `AQRO_HOME` lets QA / profiling runs use an isolated state dir instead of ~/.aqro.
    if let Some(custom) = std::env::var_os("AQRO_HOME").filter(|v| !v.is_empty()) {
        let dir = PathBuf::from(custom);
        let _ = fs::create_dir_all(&dir);
        return dir;
    }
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

/// Atomic temp-file + sync + rename persistence to prevent JSON corruption on crash/power loss
pub fn atomic_write(path: &Path, content: &[u8]) -> Result<(), String> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(p) = parent {
        fs::create_dir_all(p).map_err(|e| format!("Failed creating parent directory: {e}"))?;
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| "Invalid target file path".to_string())?
        .to_string_lossy();
    let tmp_name = format!(".{file_name}.tmp.{}", uuid::Uuid::new_v4().simple());
    let tmp = match parent {
        Some(p) => p.join(tmp_name),
        None => PathBuf::from(tmp_name),
    };

    {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| format!("Failed creating temp file: {e}"))?;
        if let Err(e) = f.write_all(content).and_then(|_| f.sync_all()) {
            drop(f);
            let _ = fs::remove_file(&tmp);
            return Err(format!("Failed writing temp file: {e}"));
        }
    }

    let mut last_err = None;
    for attempt in 0..5 {
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 4 {
                    std::thread::sleep(std::time::Duration::from_millis(12 * (attempt as u64 + 1)));
                }
            }
        }
    }
    let _ = fs::remove_file(&tmp);
    Err(format!(
        "Atomic rename failed: {}",
        last_err.map(|e| e.to_string()).unwrap_or_default()
    ))
}

/// Preserves corrupted config files with full filename + Unix timestamp `.corrupt.<ts>.bak`
pub fn backup_corrupt_file(path: &Path) {
    if !path.exists() {
        return;
    }
    let Some(file_name) = path.file_name() else {
        return;
    };
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    let ts = chrono::Utc::now().timestamp();
    let primary_name = format!("{}.corrupt.{ts}.bak", file_name.to_string_lossy());
    let mut bak = match parent {
        Some(p) => p.join(&primary_name),
        None => PathBuf::from(&primary_name),
    };
    if bak.exists() {
        let uid = &uuid::Uuid::new_v4().simple().to_string()[..8];
        let alt_name = format!("{}.corrupt.{ts}-{uid}.bak", file_name.to_string_lossy());
        bak = match parent {
            Some(p) => p.join(alt_name),
            None => PathBuf::from(alt_name),
        };
    }
    let _ = fs::copy(path, bak);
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

/// Validates that a resolved socket address targets a public routable IP (SSRF protection)
pub fn validate_socket_addr_public(addr: &SocketAddr) -> Result<(), String> {
    let ip = addr.ip();
    if is_non_public_ip(ip) {
        return Err(format!(
            "Blocked host resolving to private/internal IP {ip} (SSRF protection)"
        ));
    }
    Ok(())
}

/// Strict SSRF Validator: Enforces `https://` only and blocks loopback, link-local, RFC1918 private, and metadata IPs
pub fn validate_public_https_url(raw_url: &str) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if trimmed.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err("Invalid URL characters".to_string());
    }
    if !trimmed.starts_with("https://") {
        return Err("Security policy: Only https:// skill URLs are permitted".to_string());
    }

    let after_scheme = &trimmed["https://".len()..];
    let authority = after_scheme
        .split(['/', '?', '#', '\\'])
        .next()
        .unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("Invalid URL host".to_string());
    }
    if after_scheme
        .get(authority.len()..)
        .is_some_and(|rest| rest.starts_with('\\'))
    {
        return Err("Invalid URL host".to_string());
    }

    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        // IPv6 literal
        let (h, rest) = stripped
            .split_once(']')
            .ok_or_else(|| "Invalid IPv6 host".to_string())?;
        let p = if rest.is_empty() {
            443
        } else if let Some(p_str) = rest.strip_prefix(':') {
            let parsed = p_str
                .parse::<u16>()
                .map_err(|_| "Invalid URL port".to_string())?;
            if parsed == 0 {
                return Err("Invalid URL port".to_string());
            }
            parsed
        } else {
            return Err("Invalid IPv6 host".to_string());
        };
        (h, p)
    } else if authority.contains('[') || authority.contains(']') {
        return Err("Invalid URL host".to_string());
    } else if let Some((h, p_str)) = authority.rsplit_once(':') {
        let p = p_str
            .parse::<u16>()
            .map_err(|_| "Invalid URL port".to_string())?;
        if p == 0 {
            return Err("Invalid URL port".to_string());
        }
        (h, p)
    } else {
        (authority, 443)
    };

    if host.is_empty() {
        return Err("Invalid URL host".to_string());
    }

    let lower_host = host.trim_end_matches('.').to_lowercase();
    if lower_host.is_empty()
        || lower_host == "localhost"
        || lower_host.ends_with(".localhost")
        || lower_host.ends_with(".local")
        || lower_host.ends_with(".internal")
    {
        return Err("Blocked internal/loopback hostname (SSRF protection)".to_string());
    }

    // If host parses directly as an IP, validate immediately before any DNS lookup
    if let Ok(ip) = host.parse::<IpAddr>() {
        validate_socket_addr_public(&SocketAddr::new(ip, port))?;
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
        validate_socket_addr_public(&sock)?;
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
                || v4.is_multicast()
                || oct[0] == 0
                || (oct[0] == 100 && (oct[1] & 0b1100_0000) == 0b0100_0000) // CGNAT 100.64.0.0/10
                || (oct[0] == 169 && oct[1] == 254) // Cloud metadata 169.254.169.254
                || (oct[0] == 192 && oct[1] == 0 && oct[2] == 0) // 192.0.0.0/24 IETF protocol assignments
                || (oct[0] == 198 && (oct[1] == 18 || oct[1] == 19)) // 198.18.0.0/15 benchmarking
                || oct[0] >= 240 // 240.0.0.0/4 reserved
        }
        IpAddr::V6(v6) => {
            let segs = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (segs[0] & 0xfe00) == 0xfc00 // Unique local fc00::/7
                || (segs[0] & 0xffc0) == 0xfe80 // Link-local fe80::/10
                || (segs[0] & 0xffc0) == 0xfec0 // Deprecated site-local fec0::/10
                || (segs[0] == 0x2001 && segs[1] == 0x0db8) // Documentation 2001:db8::/32
                || (segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0) // Discard 100::/64
                || segs[..6] == [0, 0, 0, 0, 0, 0] // Deprecated IPv4-compatible ::/96 (e.g. ::127.0.0.1)
                || v6
                    .to_ipv4_mapped()
                    .map(IpAddr::V4)
                    .map(is_non_public_ip)
                    .unwrap_or(false)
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
