import { AgentInfo, Profile, Skill, MarketplaceSkill, GitStatus, GitCommit, PtySession, AgentType, Project } from '../types';

const API_BASE = (typeof window !== 'undefined' && window.location && window.location.protocol === 'file:')
  ? 'http://127.0.0.1:45678/api'
  : '/api';


export async function fetchAgents(): Promise<AgentInfo[]> {
  const res = await fetch(`${API_BASE}/agents`);
  const data = await res.json();
  return data.agents || [];
}

export async function fetchProfiles(agent?: AgentType): Promise<Profile[]> {
  const url = agent ? `${API_BASE}/profiles?agent=${agent}` : `${API_BASE}/profiles`;
  const res = await fetch(url);
  const data = await res.json();
  return data.profiles || [];
}

export async function createProfile(payload: {
  agent: AgentType;
  alias: string;
  name: string;
  description: string;
  env?: Record<string, string>;
  defaultModel?: string;
  defaultArgs?: string[];
}): Promise<Profile> {
  const res = await fetch(`${API_BASE}/profiles`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Failed to create profile');
  return data.profile;
}

export async function updateProfile(id: string, payload: Partial<Profile>): Promise<Profile> {
  const res = await fetch(`${API_BASE}/profiles/${id}`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Failed to update profile');
  return data.profile;
}

export async function deleteProfile(id: string): Promise<boolean> {
  const res = await fetch(`${API_BASE}/profiles/${id}`, { method: 'DELETE' });
  const data = await res.json();
  return data.success;
}

export async function fetchSkills(): Promise<Skill[]> {
  const res = await fetch(`${API_BASE}/skills`);
  const data = await res.json();
  return data.skills || [];
}

export async function fetchMarketplaceSkills(params?: {
  search?: string;
  category?: string;
  source?: string;
}): Promise<MarketplaceSkill[]> {
  const query = new URLSearchParams();
  if (params?.search) query.append('search', params.search);
  if (params?.category) query.append('category', params.category);
  if (params?.source) query.append('source', params.source);

  const qs = query.toString() ? `?${query.toString()}` : '';
  const res = await fetch(`${API_BASE}/skills/marketplace${qs}`);
  const data = await res.json();
  return data.skills || [];
}

export async function installMarketplaceSkill(skillId: string): Promise<Skill> {
  const res = await fetch(`${API_BASE}/skills/install`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ skillId }),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Failed to install skill');
  return data.skill;
}

export async function importSkillFromUrl(url: string): Promise<Skill> {
  const res = await fetch(`${API_BASE}/skills/import-url`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ url }),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Failed to import skill from URL');
  return data.skill;
}

export async function saveSkill(skill: {
  name: string;
  title?: string;
  description: string;
  triggerConditions: string[];
  tags: string[];
  content: string;
}): Promise<Skill> {
  const res = await fetch(`${API_BASE}/skills`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(skill),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Failed to save skill');
  return data.skill;
}

export async function deleteSkill(name: string): Promise<boolean> {
  const res = await fetch(`${API_BASE}/skills/${name}`, { method: 'DELETE' });
  const data = await res.json();
  return data.success;
}

export async function injectSkill(params: {
  projectPath: string;
  skillName: string;
  agentType?: AgentType;
}): Promise<boolean> {
  const res = await fetch(`${API_BASE}/skills/inject`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(params),
  });
  const data = await res.json();
  return data.success;
}

export async function fetchProjects(): Promise<Project[]> {
  const res = await fetch(`${API_BASE}/projects`);
  const data = await res.json();
  return data.projects || [];
}

export async function registerProject(params: {
  name?: string;
  path: string;
  defaultAgent?: AgentType;
  activeSkills?: string[];
}): Promise<Project> {
  const res = await fetch(`${API_BASE}/projects`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(params),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Failed to register project');
  return data.project;
}

export async function deleteProject(id: string): Promise<boolean> {
  const res = await fetch(`${API_BASE}/projects/${id}`, { method: 'DELETE' });
  const data = await res.json();
  return data.success;
}

export async function revealProjectInExplorer(targetPath: string): Promise<boolean> {
  const res = await fetch(`${API_BASE}/projects/reveal`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path: targetPath }),
  });
  const data = await res.json();
  return data.success;
}

export async function scaffoldProject(params: {
  targetDir: string;
  projectName: string;
  template?: 'empty' | 'react-vite' | 'node-ts' | 'python-fastapi' | 'nextjs';
  skills: string[];
  defaultAgent: AgentType;
}): Promise<{ success: boolean; projectPath: string }> {
  const res = await fetch(`${API_BASE}/projects/scaffold`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(params),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Failed to scaffold project');
  return data;
}

export async function selectNativeDirectory(defaultPath?: string): Promise<string | null> {
  if (typeof window !== 'undefined' && (window as any).aqroDesktop?.openDirectoryDialog) {
    try {
      const selected = await (window as any).aqroDesktop.openDirectoryDialog(defaultPath);
      return selected || null;
    } catch (e) {
      console.warn('Native folder picker failed:', e);
    }
  }
  return null;
}

export async function fetchGitStatus(cwd: string): Promise<GitStatus> {
  const res = await fetch(`${API_BASE}/git/status?cwd=${encodeURIComponent(cwd)}`);
  const data = await res.json();
  return (
    data.status || {
      branch: 'none',
      ahead: 0,
      behind: 0,
      staged: [],
      unstaged: [],
      untracked: [],
      clean: true,
      repoRoot: null,
    }
  );
}

export async function fetchGitLog(cwd: string, limit = 30): Promise<GitCommit[]> {
  const res = await fetch(`${API_BASE}/git/log?cwd=${encodeURIComponent(cwd)}&limit=${limit}`);
  const data = await res.json();
  return data.commits || [];
}

export async function fetchGitDiff(cwd: string, file?: string, staged = false): Promise<string> {
  let url = `${API_BASE}/git/diff?cwd=${encodeURIComponent(cwd)}&staged=${staged}`;
  if (file) url += `&file=${encodeURIComponent(file)}`;
  const res = await fetch(url);
  const data = await res.json();
  return data.diff || '';
}

export async function gitStage(cwd: string, filePath?: string): Promise<boolean> {
  const res = await fetch(`${API_BASE}/git/stage`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ cwd, filePath }),
  });
  const data = await res.json();
  return data.success;
}

export async function gitUnstage(cwd: string, filePath?: string): Promise<boolean> {
  const res = await fetch(`${API_BASE}/git/unstage`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ cwd, filePath }),
  });
  const data = await res.json();
  return data.success;
}

export async function gitDiscard(cwd: string, filePath: string): Promise<boolean> {
  const res = await fetch(`${API_BASE}/git/discard`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ cwd, filePath }),
  });
  const data = await res.json();
  return data.success;
}

export async function gitCommit(cwd: string, message: string): Promise<string> {
  const res = await fetch(`${API_BASE}/git/commit`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ cwd, message }),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Commit failed');
  return data.output || 'Commit successful';
}

export async function fetchGitBranches(cwd: string): Promise<string[]> {
  const res = await fetch(`${API_BASE}/git/branches?cwd=${encodeURIComponent(cwd)}`);
  const data = await res.json();
  return data.branches || [];
}

export async function gitCheckout(cwd: string, branch: string): Promise<boolean> {
  const res = await fetch(`${API_BASE}/git/checkout`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ cwd, branch }),
  });
  const data = await res.json();
  return data.success;
}

export async function gitPush(cwd: string): Promise<string> {
  const res = await fetch(`${API_BASE}/git/push`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ cwd }),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Git push failed');
  return data.output || 'Push successful';
}

export async function gitPull(cwd: string): Promise<string> {
  const res = await fetch(`${API_BASE}/git/pull`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ cwd }),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Git pull failed');
  return data.output || 'Pull successful';
}

export async function gitStash(cwd: string, message?: string): Promise<string> {
  const res = await fetch(`${API_BASE}/git/stash`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ cwd, message }),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Git stash failed');
  return data.output || 'Stash successful';
}

export async function gitStashPop(cwd: string): Promise<string> {
  const res = await fetch(`${API_BASE}/git/stash-pop`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ cwd }),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Git stash pop failed');
  return data.output || 'Stash popped successfully';
}

export async function fetchGitCommitDiff(cwd: string, hash: string): Promise<string> {
  const res = await fetch(`${API_BASE}/git/commit-diff?cwd=${encodeURIComponent(cwd)}&hash=${encodeURIComponent(hash)}`);
  const data = await res.json();
  return data.diff || '';
}

export async function fetchScratchpad(): Promise<string> {
  const res = await fetch(`${API_BASE}/scratchpad`);
  const data = await res.json();
  return data.content || '';
}

export async function saveScratchpad(content: string): Promise<boolean> {
  const res = await fetch(`${API_BASE}/scratchpad`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ content }),
  });
  const data = await res.json();
  return data.success;
}

export async function spawnSession(params: {
  agent: AgentType;
  profileId?: string;
  cwd?: string;
  args?: string[];
  title?: string;
  cols?: number;
  rows?: number;
}): Promise<PtySession> {
  const res = await fetch(`${API_BASE}/sessions/spawn`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(params),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || 'Failed to spawn session');
  return data.session;
}

export async function fetchSessionBuffer(sessionId: string): Promise<string> {
  const res = await fetch(`${API_BASE}/sessions/${sessionId}/buffer`);
  const data = await res.json();
  return data.buffer || '';
}

export async function killSession(sessionId: string): Promise<boolean> {
  const res = await fetch(`${API_BASE}/sessions/${sessionId}`, { method: 'DELETE' });
  const data = await res.json();
  return data.success;
}
