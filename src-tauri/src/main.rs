// Prevents additional console window on Windows in release
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::path::PathBuf;
use portable_pty::{native_pty_system, CommandBuilder, PtyPair, PtySize};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct PtySessionInfo {
    pub id: String,
    pub pid: u32,
    pub title: String,
    pub agent: String,
    pub profile_id: Option<String>,
    pub profile_alias: Option<String>,
    pub cwd: String,
}

struct SessionHandle {
    writer: Box<dyn Write + Send>,
    pair: PtyPair,
    info: PtySessionInfo,
}

struct AppState {
    sessions: Arc<Mutex<HashMap<String, SessionHandle>>>,
}

#[tauri::command]
fn detect_installed_agents() -> Vec<serde_json::Value> {
    let mut agents = Vec::new();
    let agent_defs = vec![
        ("agy", "Antigravity CLI", "Google DeepMind Antigravity CLI", "#00f5d4"),
        ("claude", "Claude Code", "Anthropic Claude Code CLI", "#f59e0b"),
        ("opencode", "OpenCode", "OpenCode Assistant CLI", "#8b5cf6"),
        ("hermes", "Hermes CLI", "Hermes Agent CLI", "#10b981"),
    ];

    for (cmd, name, desc, color) in agent_defs {
        let binary_path = which::which(cmd).ok().map(|p| p.to_string_lossy().to_string());
        let detected = binary_path.is_some();
        agents.push(serde_json::json!({
            "id": cmd,
            "name": name,
            "command": cmd,
            "binaryPath": binary_path,
            "detected": detected,
            "version": if detected { Some("detected") } else { None },
            "description": desc,
            "badgeColor": color,
            "supportsProfiles": true
        }));
    }

    agents
}

#[tauri::command]
fn spawn_native_pty(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    agent: String,
    profile_id: Option<String>,
    profile_alias: Option<String>,
    cwd: Option<String>,
    args: Option<Vec<String>>,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<PtySessionInfo, String> {
    let pty_system = native_pty_system();
    let size = PtySize {
        rows: rows.unwrap_or(30),
        cols: cols.unwrap_or(100),
        pixel_width: 0,
        pixel_height: 0,
    };

    let pair = pty_system.openpty(size).map_err(|e| e.to_string())?;

    let binary = which::which(&agent)
        .ok()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| {
            if cfg!(target_os = "windows") {
                "powershell.exe".to_string()
            } else {
                "bash".to_string()
            }
        });

    let mut cmd = CommandBuilder::new(&binary);

    if let Some(passed_args) = args {
        for arg in passed_args {
            cmd.arg(arg);
        }
    }

    let resolved_cwd = cwd
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_default());
    cmd.cwd(&resolved_cwd);

    // Profile Scoping: Set isolated USERPROFILE and HOME if profile is provided
    if let Some(alias) = &profile_alias {
        if let Some(home_dir) = dirs::home_dir() {
            let profile_storage = home_dir.join(".aqro").join("profiles").join(&agent).join(alias);
            let _ = std::fs::create_dir_all(&profile_storage);
            cmd.env("USERPROFILE", &profile_storage);
            cmd.env("HOME", &profile_storage);
            cmd.env("AQRO_PROFILE", alias);
        }
    }

    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");

    let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    let pid = child.process_id().unwrap_or(0);

    let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;

    let session_id_clone = id.clone();
    let app_clone = app.clone();

    // Stream output thread
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut r = reader;
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                break;
            }
            let text = String::from_utf8_lossy(&buf[..n]).to_string();
            let _ = app_clone.emit(
                "pty-data",
                serde_json::json!({
                    "sessionId": session_id_clone,
                    "data": text
                }),
            );
        }
        let _ = app_clone.emit(
            "pty-exit",
            serde_json::json!({
                "sessionId": session_id_clone,
                "exitCode": 0
            }),
        );
    });

    let title = if let Some(alias) = &profile_alias {
        format!("{} [{}]", agent.to_uppercase(), alias)
    } else {
        agent.to_uppercase()
    };

    let info = PtySessionInfo {
        id: id.clone(),
        pid,
        title,
        agent,
        profile_id,
        profile_alias,
        cwd: resolved_cwd.to_string_lossy().to_string(),
    };

    let mut sessions = state.sessions.lock().map_err(|e| e.to_string())?;
    sessions.insert(
        id,
        SessionHandle {
            writer,
            pair,
            info: info.clone(),
        },
    );

    Ok(info)
}

#[tauri::command]
fn write_native_pty(state: State<'_, AppState>, session_id: String, data: String) -> Result<(), String> {
    let mut sessions = state.sessions.lock().map_err(|e| e.to_string())?;
    if let Some(session) = sessions.get_mut(&session_id) {
        session
            .writer
            .write_all(data.as_bytes())
            .map_err(|e| e.to_string())?;
        session.writer.flush().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn resize_native_pty(
    state: State<'_, AppState>,
    session_id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let sessions = state.sessions.lock().map_err(|e| e.to_string())?;
    if let Some(session) = sessions.get(&session_id) {
        session
            .pair
            .master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn kill_native_pty(state: State<'_, AppState>, session_id: String) -> Result<(), String> {
    let mut sessions = state.sessions.lock().map_err(|e| e.to_string())?;
    sessions.remove(&session_id);
    Ok(())
}

fn main() {
    let app_state = AppState {
        sessions: Arc::new(Mutex::new(HashMap::new())),
    };

    tauri::Builder::default()
        .manage(app_state)
        .invoke_handler(tauri::generate_handler![
            detect_installed_agents,
            spawn_native_pty,
            write_native_pty,
            resize_native_pty,
            kill_native_pty
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
