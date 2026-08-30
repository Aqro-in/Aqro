import express from 'express';
import http from 'http';
import { WebSocketServer, WebSocket } from 'ws';
import cors from 'cors';
import path from 'path';
import fs from 'fs';
import os from 'os';
import chokidar from 'chokidar';
import { detectAgents } from './agentDetector';
import { profileManager } from './profileManager';
import { skillLibrary } from './skillLibrary';
import { gitManager } from './gitManager';
import { ptyManager } from './ptyManager';
import { projectManager } from './projectManager';

function getDistPath(): string {
  const candidatePaths = [
    path.join(process.cwd(), 'dist'),
    path.join(process.cwd(), 'resources', 'app', 'dist'),
    path.join(process.cwd(), 'resources', 'dist'),
  ];
  if ((process as any).resourcesPath) {
    candidatePaths.push(path.join((process as any).resourcesPath, 'app', 'dist'));
    candidatePaths.push(path.join((process as any).resourcesPath, 'dist'));
  }
  try {
    if (typeof __dirname !== 'undefined') {
      candidatePaths.push(path.join(__dirname, '../dist'));
      candidatePaths.push(path.join(__dirname, 'dist'));
    }
  } catch {}
  for (const p of candidatePaths) {
    if (fs.existsSync(path.join(p, 'index.html'))) {
      return p;
    }
  }
  return path.join(process.cwd(), 'dist');
}



const app = express();
const server = http.createServer(app);
const wss = new WebSocketServer({ server, path: '/ws' });

app.use(cors());
app.use(express.json());

const PORT = process.env.PORT ? parseInt(process.env.PORT, 10) : 45678;

// Healthcheck
app.get('/api/health', (req, res) => {
  res.json({ status: 'ok', port: PORT });
});

// --- Agent Detection Endpoints ---
app.get('/api/agents', (req, res) => {
  try {
    const agents = detectAgents();
    res.json({ success: true, agents });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

// --- Profile Endpoints ---
app.get('/api/profiles', (req, res) => {
  try {
    const agent = req.query.agent as any;
    const profiles = profileManager.listProfiles(agent);
    res.json({ success: true, profiles });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/profiles', (req, res) => {
  try {
    const profile = profileManager.createProfile(req.body);
    res.json({ success: true, profile });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.put('/api/profiles/:id', (req, res) => {
  try {
    const profile = profileManager.updateProfile(req.params.id, req.body);
    res.json({ success: true, profile });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.delete('/api/profiles/:id', (req, res) => {
  try {
    const success = profileManager.deleteProfile(req.params.id);
    res.json({ success });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

// --- Skills Endpoints ---
app.get('/api/skills', (req, res) => {
  try {
    const skills = skillLibrary.listSkills();
    res.json({ success: true, skills });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.get('/api/skills/marketplace', (req, res) => {
  try {
    const { search, category, source } = req.query as {
      search?: string;
      category?: string;
      source?: string;
    };
    const items = skillLibrary.listMarketplace({ search, category, source });
    res.json({ success: true, skills: items });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/skills/install', (req, res) => {
  try {
    const { skillId } = req.body;
    if (!skillId) {
      return res.status(400).json({ success: false, error: 'skillId is required' });
    }
    const skill = skillLibrary.installMarketplaceSkill(skillId);
    broadcastWs({ type: 'skills:changed' });
    res.json({ success: true, skill });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.post('/api/skills/import-url', async (req, res) => {
  try {
    const { url } = req.body;
    if (!url) {
      return res.status(400).json({ success: false, error: 'url is required' });
    }
    const skill = await skillLibrary.importSkillFromUrl(url);
    broadcastWs({ type: 'skills:changed' });
    res.json({ success: true, skill });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.get('/api/skills/:name', (req, res) => {
  try {
    const skill = skillLibrary.getSkill(req.params.name);
    if (!skill) {
      return res.status(404).json({ success: false, error: 'Skill not found' });
    }
    res.json({ success: true, skill });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/skills', (req, res) => {
  try {
    const skill = skillLibrary.saveSkill(req.body);
    broadcastWs({ type: 'skills:changed' });
    res.json({ success: true, skill });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.delete('/api/skills/:name', (req, res) => {
  try {
    const success = skillLibrary.deleteSkill(req.params.name);
    broadcastWs({ type: 'skills:changed' });
    res.json({ success });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/skills/inject', (req, res) => {
  try {
    const { projectPath, skillName, agentType } = req.body;
    const success = skillLibrary.injectSkillToProject(projectPath, skillName, agentType || 'agy');
    res.json({ success });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

// --- Projects Endpoints ---
app.get('/api/projects', (req, res) => {
  try {
    const projects = projectManager.listProjects();
    res.json({ success: true, projects });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/projects', (req, res) => {
  try {
    const project = projectManager.registerProject(req.body);
    broadcastWs({ type: 'projects:changed' });
    res.json({ success: true, project });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.delete('/api/projects/:id', (req, res) => {
  try {
    const success = projectManager.removeProject(req.params.id);
    broadcastWs({ type: 'projects:changed' });
    res.json({ success });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/projects/reveal', (req, res) => {
  try {
    const { path: targetPath } = req.body;
    const success = projectManager.openInExplorer(targetPath);
    res.json({ success });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/projects/scaffold', (req, res) => {
  try {
    const { targetDir, projectName, template, skills, defaultAgent } = req.body;
    const result = skillLibrary.scaffoldProject({
      targetDir: targetDir || os.homedir(),
      projectName,
      template: template || 'empty',
      skills: skills || [],
      defaultAgent: defaultAgent || 'agy',
    });

    if (result.success && result.projectPath) {
      projectManager.registerProject({
        name: projectName,
        path: result.projectPath,
        defaultAgent: defaultAgent || 'agy',
        activeSkills: skills || [],
      });
      broadcastWs({ type: 'projects:changed' });
    }

    res.json(result);
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

// --- Git Endpoints ---
app.get('/api/git/status', async (req, res) => {
  try {
    const cwd = (req.query.cwd as string) || process.cwd();
    const status = await gitManager.getStatus(cwd);
    res.json({ success: true, status });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.get('/api/git/log', async (req, res) => {
  try {
    const cwd = (req.query.cwd as string) || process.cwd();
    const limit = req.query.limit ? parseInt(req.query.limit as string, 10) : 30;
    const commits = await gitManager.getLog(cwd, limit);
    res.json({ success: true, commits });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.get('/api/git/diff', async (req, res) => {
  try {
    const cwd = (req.query.cwd as string) || process.cwd();
    const filePath = req.query.file as string | undefined;
    const staged = req.query.staged === 'true';
    const diff = await gitManager.getDiff(cwd, filePath, staged);
    res.json({ success: true, diff });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/git/stage', async (req, res) => {
  try {
    const { cwd, filePath } = req.body;
    const success = filePath ? await gitManager.stageFile(cwd, filePath) : await gitManager.stageAll(cwd);
    broadcastWs({ type: 'git:changed', cwd });
    res.json({ success });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/git/unstage', async (req, res) => {
  try {
    const { cwd, filePath } = req.body;
    const success = filePath ? await gitManager.unstageFile(cwd, filePath) : await gitManager.unstageAll(cwd);
    broadcastWs({ type: 'git:changed', cwd });
    res.json({ success });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/git/discard', async (req, res) => {
  try {
    const { cwd, filePath } = req.body;
    const success = await gitManager.discardChanges(cwd, filePath);
    broadcastWs({ type: 'git:changed', cwd });
    res.json({ success });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/git/commit', async (req, res) => {
  try {
    const { cwd, message } = req.body;
    const output = await gitManager.commit(cwd, message);
    broadcastWs({ type: 'git:changed', cwd });
    res.json({ success: true, output });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.get('/api/git/branches', async (req, res) => {
  try {
    const cwd = (req.query.cwd as string) || process.cwd();
    const branches = await gitManager.getBranches(cwd);
    res.json({ success: true, branches });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/git/checkout', async (req, res) => {
  try {
    const { cwd, branch } = req.body;
    const success = await gitManager.checkoutBranch(cwd, branch);
    broadcastWs({ type: 'git:changed', cwd });
    res.json({ success });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.post('/api/git/push', async (req, res) => {
  try {
    const { cwd } = req.body;
    const output = await gitManager.push(cwd);
    broadcastWs({ type: 'git:changed', cwd });
    res.json({ success: true, output });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.post('/api/git/pull', async (req, res) => {
  try {
    const { cwd } = req.body;
    const output = await gitManager.pull(cwd);
    broadcastWs({ type: 'git:changed', cwd });
    res.json({ success: true, output });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.post('/api/git/stash', async (req, res) => {
  try {
    const { cwd, message } = req.body;
    const output = await gitManager.stash(cwd, message);
    broadcastWs({ type: 'git:changed', cwd });
    res.json({ success: true, output });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.post('/api/git/stash-pop', async (req, res) => {
  try {
    const { cwd } = req.body;
    const output = await gitManager.stashPop(cwd);
    broadcastWs({ type: 'git:changed', cwd });
    res.json({ success: true, output });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

app.get('/api/git/commit-diff', async (req, res) => {
  try {
    const cwd = (req.query.cwd as string) || process.cwd();
    const hash = req.query.hash as string;
    if (!hash) {
      return res.status(400).json({ success: false, error: 'Commit hash is required' });
    }
    const diff = await gitManager.getCommitDiff(cwd, hash);
    res.json({ success: true, diff });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

// --- Inter-Agent Scratchpad Endpoints ---
const SCRATCHPAD_FILE = path.join(os.homedir(), '.aqro', 'scratchpad.md');

app.get('/api/scratchpad', (req, res) => {
  try {
    if (!fs.existsSync(path.dirname(SCRATCHPAD_FILE))) {
      fs.mkdirSync(path.dirname(SCRATCHPAD_FILE), { recursive: true });
    }
    let content = '';
    if (fs.existsSync(SCRATCHPAD_FILE)) {
      content = fs.readFileSync(SCRATCHPAD_FILE, 'utf-8');
    }
    res.json({ success: true, content });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/scratchpad', (req, res) => {
  try {
    const { content } = req.body;
    if (!fs.existsSync(path.dirname(SCRATCHPAD_FILE))) {
      fs.mkdirSync(path.dirname(SCRATCHPAD_FILE), { recursive: true });
    }
    fs.writeFileSync(SCRATCHPAD_FILE, typeof content === 'string' ? content : '', 'utf-8');
    broadcastWs({ type: 'scratchpad:changed', content });
    res.json({ success: true });
  } catch (err: any) {
    res.status(400).json({ success: false, error: err.message });
  }
});

// --- PTY Session Endpoints ---
app.get('/api/sessions', (req, res) => {
  try {
    const sessions = ptyManager.listSessions();
    res.json({ success: true, sessions });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.post('/api/sessions/spawn', (req, res) => {
  try {
    const session = ptyManager.spawnSession(req.body);
    res.json({ success: true, session });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.get('/api/sessions/:id/buffer', (req, res) => {
  try {
    const buffer = ptyManager.getBuffer(req.params.id);
    res.json({ success: true, buffer });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

app.delete('/api/sessions/:id', (req, res) => {
  try {
    const success = ptyManager.kill(req.params.id);
    res.json({ success });
  } catch (err: any) {
    res.status(500).json({ success: false, error: err.message });
  }
});

// --- WebSocket Handling ---
const clients: Set<WebSocket> = new Set();
const watchedCwds: Map<string, ReturnType<typeof chokidar.watch>> = new Map();

function broadcastWs(message: any) {
  const json = JSON.stringify(message);
  for (const client of clients) {
    if (client.readyState === WebSocket.OPEN) {
      client.send(json);
    }
  }
}

// Subscribe PTY Manager output to WebSocket clients
ptyManager.onData((sessionId, data) => {
  broadcastWs({
    type: 'pty:data',
    sessionId,
    data,
  });
});

ptyManager.onExit((sessionId, exitCode) => {
  broadcastWs({
    type: 'pty:exit',
    sessionId,
    exitCode,
  });
});

// Watch ~/.aqro/skills directory for external updates
const skillsDir = path.join(os.homedir(), '.aqro', 'skills');
if (fs.existsSync(skillsDir)) {
  const skillsWatcher = chokidar.watch(skillsDir, {
    ignoreInitial: true,
    depth: 2,
    ignored: /(^|[\/\\])\../,
  });
  skillsWatcher.on('all', () => {
    broadcastWs({ type: 'skills:changed' });
  });
}

function watchDirectory(cwd: string) {
  if (watchedCwds.has(cwd) || !fs.existsSync(cwd)) return;

  try {
    const watcher = chokidar.watch(cwd, {
      ignored: [/(^|[\/\\])\.git($|[\/\\])/, /node_modules/, /\.aqro/],
      persistent: true,
      ignoreInitial: true,
      depth: 3,
    });

    let debounceTimer: NodeJS.Timeout | null = null;
    watcher.on('all', () => {
      if (debounceTimer) clearTimeout(debounceTimer);
      debounceTimer = setTimeout(() => {
        broadcastWs({ type: 'git:changed', cwd });
      }, 300);
    });

    watchedCwds.set(cwd, watcher);
  } catch (e) {
    console.warn(`Failed to watch directory ${cwd}:`, e);
  }
}

wss.on('connection', (ws) => {
  clients.add(ws);

  ws.on('message', (messageRaw) => {
    try {
      const msg = JSON.parse(messageRaw.toString());
      switch (msg.type) {
        case 'pty:input':
          if (msg.sessionId && msg.data !== undefined) {
            ptyManager.write(msg.sessionId, msg.data);
          }
          break;

        case 'pty:resize':
          if (msg.sessionId && msg.cols && msg.rows) {
            ptyManager.resize(msg.sessionId, msg.cols, msg.rows);
          }
          break;

        case 'pty:spawn': {
          const session = ptyManager.spawnSession(msg);
          ws.send(
            JSON.stringify({
              type: 'pty:spawned',
              session,
            })
          );
          if (session.cwd) {
            watchDirectory(session.cwd);
          }
          break;
        }

        case 'pty:kill':
          if (msg.sessionId) {
            ptyManager.kill(msg.sessionId);
          }
          break;

        case 'watch:cwd':
          if (msg.cwd) {
            watchDirectory(msg.cwd);
          }
          break;

        case 'ping':
          ws.send(JSON.stringify({ type: 'pong' }));
          break;
      }
    } catch (e) {
      console.error('Error handling WS message:', e);
    }
  });

  ws.on('close', () => {
    clients.delete(ws);
  });
});

// Static frontend file serving for desktop / production mode
const distPath = getDistPath();
if (fs.existsSync(distPath)) {
  app.use(express.static(distPath));
  app.use((req, res, next) => {
    if (req.path.startsWith('/api') || req.path.startsWith('/ws')) {
      return next();
    }
    res.sendFile(path.join(distPath, 'index.html'));
  });
}

server.listen(PORT, '127.0.0.1', () => {
  console.log(`[Aqro Server] Backend running at http://127.0.0.1:${PORT}`);
  console.log(`[Aqro Server] WebSocket PTY server ready on ws://127.0.0.1:${PORT}/ws`);
});

