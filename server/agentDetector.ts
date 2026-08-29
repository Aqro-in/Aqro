import fs from 'fs';
import path from 'path';
import { execSync } from 'child_process';
import { AgentInfo, AgentType } from './types';

const isWindows = process.platform === 'win32';

interface AgentDef {
  id: AgentType;
  name: string;
  command: string;
  description: string;
  defaultArgs: string[];
  supportsProfiles: boolean;
  badgeColor: string;
  probeArgs: string[];
}

const AGENT_DEFINITIONS: AgentDef[] = [
  {
    id: 'agy',
    name: 'Antigravity CLI',
    command: 'agy',
    description: 'Google DeepMind Antigravity Pair-Programming CLI',
    defaultArgs: [],
    supportsProfiles: true,
    badgeColor: '#00f5d4', // Neon Cyan
    probeArgs: ['--help'],
  },
  {
    id: 'claude',
    name: 'Claude Code',
    command: 'claude',
    description: 'Anthropic Claude Code CLI Agent',
    defaultArgs: [],
    supportsProfiles: true,
    badgeColor: '#f59e0b', // Amber
    probeArgs: ['--version'],
  },
  {
    id: 'opencode',
    name: 'OpenCode',
    command: 'opencode',
    description: 'Open-Source AI Coding Assistant CLI',
    defaultArgs: [],
    supportsProfiles: true,
    badgeColor: '#8b5cf6', // Electric Violet
    probeArgs: ['--version'],
  },
  {
    id: 'hermes',
    name: 'Hermes CLI',
    command: 'hermes',
    description: 'Autonomous Hermes Agent CLI',
    defaultArgs: [],
    supportsProfiles: true,
    badgeColor: '#10b981', // Emerald Green
    probeArgs: ['--version'],
  },
];

function resolveBinaryPath(commandName: string): string | null {
  const pathEnv = process.env.PATH || '';
  const pathDirs = pathEnv.split(path.delimiter).filter(Boolean);

  const extensions = isWindows ? ['.exe', '.cmd', '.bat', '.ps1', ''] : [''];

  // Check known fallback directories on Windows / macOS / Linux
  const extraDirs: string[] = [];
  if (isWindows) {
    const userProfile = process.env.USERPROFILE || '';
    const localAppData = process.env.LOCALAPPDATA || path.join(userProfile, 'AppData', 'Local');
    const appData = process.env.APPDATA || path.join(userProfile, 'AppData', 'Roaming');

    extraDirs.push(
      path.join(localAppData, 'agy', 'bin'),
      path.join(userProfile, '.gemini', 'antigravity-cli', 'bin'),
      path.join(localAppData, 'hermes', 'hermes-agent', 'bin'),
      path.join(localAppData, 'hermes', 'bin'),
      path.join(appData, 'npm'),
      path.join(userProfile, '.cargo', 'bin')
    );
  } else {
    const home = process.env.HOME || '';
    extraDirs.push(
      path.join(home, '.local', 'bin'),
      path.join(home, '.cargo', 'bin'),
      '/usr/local/bin',
      '/opt/homebrew/bin'
    );
  }

  const allDirs = Array.from(new Set([...pathDirs, ...extraDirs]));

  for (const dir of allDirs) {
    for (const ext of extensions) {
      const candidate = path.join(dir, commandName + ext);
      if (fs.existsSync(candidate)) {
        try {
          const stats = fs.statSync(candidate);
          if (stats.isFile()) {
            return candidate;
          }
        } catch {
          // ignore stat errors
        }
      }
    }
  }

  return null;
}

function probeAgentVersion(binaryPath: string, probeArgs: string[]): string | null {
  try {
    const output = execSync(`"${binaryPath}" ${probeArgs.join(' ')}`, {
      encoding: 'utf-8',
      timeout: 3000,
      stdio: ['ignore', 'pipe', 'pipe'],
    });

    const firstLine = output.split('\n')[0].trim();
    if (firstLine && firstLine.length < 80) {
      return firstLine;
    }
    const versionMatch = output.match(/version\s*([\d\w.-]+)/i) || output.match(/([\d]+\.[\d]+\.[\d]+)/);
    if (versionMatch) {
      return versionMatch[1];
    }
    return 'detected';
  } catch (err: any) {
    if (err.stdout) {
      const match = err.stdout.toString().match(/([\d]+\.[\d]+\.[\d]+)/);
      if (match) return match[1];
    }
    return 'installed';
  }
}

export function detectAgents(): AgentInfo[] {
  return AGENT_DEFINITIONS.map((def) => {
    const binaryPath = resolveBinaryPath(def.command);
    const detected = binaryPath !== null;
    let version: string | null = null;

    if (detected && binaryPath) {
      version = probeAgentVersion(binaryPath, def.probeArgs);
    }

    return {
      id: def.id,
      name: def.name,
      command: def.command,
      binaryPath,
      detected,
      version,
      description: def.description,
      defaultArgs: def.defaultArgs,
      supportsProfiles: def.supportsProfiles,
      badgeColor: def.badgeColor,
    };
  });
}
