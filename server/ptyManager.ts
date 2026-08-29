import * as pty from 'node-pty';
import path from 'path';
import fs from 'fs';
import os from 'os';
import { AgentType, PtySession } from './types';
import { detectAgents } from './agentDetector';
import { profileManager } from './profileManager';

const isWindows = process.platform === 'win32';

interface ActiveSession {
  session: PtySession;
  ptyProcess: pty.IPty;
  historyBuffer: string[];
}

type DataListener = (sessionId: string, data: string) => void;
type ExitListener = (sessionId: string, exitCode: number) => void;

export class PtyManager {
  private sessions: Map<string, ActiveSession> = new Map();
  private dataListeners: Set<DataListener> = new Set();
  private exitListeners: Set<ExitListener> = new Set();

  public onData(listener: DataListener) {
    this.dataListeners.add(listener);
    return () => this.dataListeners.delete(listener);
  }

  public onExit(listener: ExitListener) {
    this.exitListeners.add(listener);
    return () => this.exitListeners.delete(listener);
  }

  public spawnSession(params: {
    id?: string;
    agent: AgentType;
    profileId?: string;
    cwd?: string;
    args?: string[];
    title?: string;
    cols?: number;
    rows?: number;
  }): PtySession {
    const sessionId = params.id || `session-${Date.now()}-${Math.random().toString(36).substring(2, 7)}`;
    const cwd = params.cwd && fs.existsSync(params.cwd) ? params.cwd : process.cwd();
    const cols = params.cols || 100;
    const rows = params.rows || 30;

    // Detect agent path
    const agents = detectAgents();
    const agentInfo = agents.find((a) => a.id === params.agent);

    let executable: string;
    let spawnArgs: string[] = params.args || [];

    if (agentInfo && agentInfo.detected && agentInfo.binaryPath) {
      executable = agentInfo.binaryPath;
    } else if (params.agent === 'custom') {
      executable = isWindows ? 'powershell.exe' : (process.env.SHELL || 'bash');
    } else {
      // Fallback if binary is not found: launch default shell with a notice
      executable = isWindows ? 'powershell.exe' : (process.env.SHELL || 'bash');
    }

    // Prepare scoped environment
    const env = profileManager.getScopedEnvironment(params.profileId);
    env.TERM = 'xterm-256color';
    env.COLORTERM = 'truecolor';

    // Get profile alias for UI badge
    let profileAlias: string | undefined;
    if (params.profileId) {
      const p = profileManager.getProfile(params.profileId);
      if (p) {
        profileAlias = p.alias;
        if (p.defaultArgs && p.defaultArgs.length > 0 && spawnArgs.length === 0) {
          spawnArgs = [...p.defaultArgs];
        }
      }
    }

    // Spawn native PTY process
    let ptyProcess: pty.IPty;
    try {
      ptyProcess = pty.spawn(executable, spawnArgs, {
        name: 'xterm-256color',
        cols,
        rows,
        cwd,
        env,
        useConpty: isWindows, // Use Windows ConPTY
      });
    } catch (err: any) {
      console.error(`Failed to spawn ${executable} directly, falling back to shell:`, err);
      executable = isWindows ? 'powershell.exe' : (process.env.SHELL || 'bash');
      ptyProcess = pty.spawn(executable, [], {
        name: 'xterm-256color',
        cols,
        rows,
        cwd,
        env,
        useConpty: isWindows,
      });
    }

    const title = params.title || (profileAlias ? `${params.agent.toUpperCase()} [${profileAlias}]` : `${params.agent.toUpperCase()}`);

    const session: PtySession = {
      id: sessionId,
      pid: ptyProcess.pid,
      title,
      agent: params.agent,
      profileId: params.profileId,
      profileAlias,
      cwd,
      args: spawnArgs,
      createdAt: Date.now(),
    };

    const activeSession: ActiveSession = {
      session,
      ptyProcess,
      historyBuffer: [],
    };

    this.sessions.set(sessionId, activeSession);

    // Buffer output and dispatch to listeners
    ptyProcess.onData((data) => {
      // Keep last 100KB in ring buffer for state restore
      activeSession.historyBuffer.push(data);
      if (activeSession.historyBuffer.length > 500) {
        activeSession.historyBuffer.splice(0, 100);
      }

      this.dataListeners.forEach((listener) => {
        try {
          listener(sessionId, data);
        } catch (e) {
          console.error('Error in pty onData listener:', e);
        }
      });
    });

    ptyProcess.onExit(({ exitCode }) => {
      this.exitListeners.forEach((listener) => {
        try {
          listener(sessionId, exitCode);
        } catch (e) {
          console.error('Error in pty onExit listener:', e);
        }
      });
      this.sessions.delete(sessionId);
    });

    return session;
  }

  public write(sessionId: string, data: string): boolean {
    const active = this.sessions.get(sessionId);
    if (!active) return false;

    try {
      active.ptyProcess.write(data);
      return true;
    } catch (e) {
      console.error(`Failed to write to session ${sessionId}:`, e);
      return false;
    }
  }

  public resize(sessionId: string, cols: number, rows: number): boolean {
    const active = this.sessions.get(sessionId);
    if (!active) return false;

    try {
      active.ptyProcess.resize(Math.max(10, cols), Math.max(5, rows));
      return true;
    } catch (e) {
      console.error(`Failed to resize session ${sessionId}:`, e);
      return false;
    }
  }

  public kill(sessionId: string): boolean {
    const active = this.sessions.get(sessionId);
    if (!active) return false;

    try {
      active.ptyProcess.kill();
      this.sessions.delete(sessionId);
      return true;
    } catch (e) {
      console.error(`Failed to kill session ${sessionId}:`, e);
      return false;
    }
  }

  public listSessions(): PtySession[] {
    return Array.from(this.sessions.values()).map((a) => a.session);
  }

  public getSession(sessionId: string): PtySession | undefined {
    return this.sessions.get(sessionId)?.session;
  }

  public getBuffer(sessionId: string): string {
    const active = this.sessions.get(sessionId);
    return active ? active.historyBuffer.join('') : '';
  }
}

export const ptyManager = new PtyManager();
